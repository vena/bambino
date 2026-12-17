*[bambino](../../index.md) / [ftps](../index.md) / [project](index.md)*

---

# Module `project`

# Reading plate images from the front of a job's `.3mf`

A sliced `.3mf` is a ZIP archive. Bambu Studio and OrcaSlicer both write it in a fixed order
(`_BBS_3MF_Exporter::_save_model_to_file` in each): `[Content_Types].xml`, then every plate's
thumbnails (`Metadata/plate_N.png`, `plate_N_small.png`, `plate_no_light_N.png`, `top_N.png`,
`pick_N.png`), stored uncompressed, then `Metadata/plate_N.json`, and only then the model,
G-code and configs. So the plate and pick images sit in the first few tens of KB of a file
that can be tens of MB, and [`front_members`](#front-members) reads them from a prefix of the file
([`Ftps::read_front_members`](../index.md) fetches one).

Every entry these slicers write sets general-purpose flag bit 3 (sizes in a data descriptor
after the data, not in the local header), so the walk can't skip an entry by its header. It
finds a stored PNG's end after its `IEND` chunk, and a deflated entry's end by the data
descriptor that follows it (its compressed size equals the distance walked, and a ZIP header
follows). The front walk never inflates. See `reference/02_ftps.md` [REF-FTPS-3MF-FRONT].

What does inflate is the read of members near the end of the file, such as
`Metadata/slice_info.config`: deflated, so it is found through the ZIP's central directory (see
the `slice_info` module) from a file the caller holds, not from the front prefix.
[`ProjectReadOptions`](#projectreadoptions) and [`ProjectRead`](#projectread) describe one read of a `.3mf` that returns the
G-code plates, `slice_info.config`, the bed types, the filament sequence and plate images
together: from a file on a printer
([`PrinterClient::read_project`](../../client/index.md#printerclient)), and from a
`.3mf` the caller holds ([`read_project`](#read-project), over any
[`UploadSource`](../../upload/index.md#uploadsource)).

## Quick Reference

| Item | Kind | Description |
|------|------|-------------|
| [`JobPrefix`](#jobprefix) | struct | The start of a job's `.3mf` and the plates it holds G-code for, from [`Ftps::read_job_prefix`](../index.md). |
| [`front_members`](#front-members) | fn | Finds the members named in `names` in `prefix`, the first bytes of a `.3mf`, returning each one's bytes or `None`. |
| [`gcode_plates`](#gcode-plates) | fn | Returns the plates whose G-code a `.3mf` holds, read from the start of the file, in archive order. |
| [`pick_identify_id`](#pick-identify-id) | fn | Decodes one pick-image pixel, given as `[r, g, b, a]`, into the `identify_id` of the object it belongs to. |
| [`pick_image_member`](#pick-image-member) | fn | Name of plate `plate`'s pick image: `Metadata/pick_<plate>.png`. |
| [`plate_image_member`](#plate-image-member) | fn | Name of plate `plate`'s image inside the `.3mf`: `Metadata/plate_<plate>.png`. |
| [`plate_small_image_member`](#plate-small-image-member) | fn | Name of plate `plate`'s 128×128 thumbnail: `Metadata/plate_<plate>_small.png`. |

## Types

### `ImageKinds`

```rust
struct ImageKinds();
```

A set of [`ImageKind`](#imagekind)s, combined with `|`.

#### Implementations

- <span id="imagekinds-const-none"></span>`const NONE: Self`

- <span id="imagekinds-const-plate"></span>`const PLATE: Self`

- <span id="imagekinds-const-small"></span>`const SMALL: Self`

- <span id="imagekinds-const-no-light"></span>`const NO_LIGHT: Self`

- <span id="imagekinds-const-top"></span>`const TOP: Self`

- <span id="imagekinds-const-pick"></span>`const PICK: Self`

- <span id="imagekinds-const-all"></span>`const ALL: Self`

- <span id="imagekinds-contains"></span>`const fn contains(self, kind: ImageKind) -> bool` — [`ImageKind`](#imagekind)

  Whether `kind` is in the set.

- <span id="imagekinds-union"></span>`const fn union(self, other: Self) -> Self`

  The kinds in either set, usable in a `const`; `a | b` is the same.

- <span id="imagekinds-iter"></span>`fn iter(self) -> impl Iterator<Item = ImageKind>` — [`ImageKind`](#imagekind)

  The kinds in the set, in [`ImageKind::ALL`](read/index.md#imagekind) order.

#### Trait Implementations

##### `impl BitOr for ImageKinds`

- <span id="imagekinds-bitor-type-output"></span>`type Output = ImageKinds`

- <span id="imagekinds-bitor"></span>`fn bitor(self, rhs: Self) -> Self`

##### `impl Clone for ImageKinds`

- <span id="imagekinds-clone"></span>`fn clone(&self) -> ImageKinds` — [`ImageKinds`](#imagekinds)

##### `impl Copy for ImageKinds`

##### `impl Debug for ImageKinds`

- <span id="imagekinds-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for ImageKinds`

- <span id="imagekinds-default"></span>`fn default() -> ImageKinds` — [`ImageKinds`](#imagekinds)

##### `impl Eq for ImageKinds`

##### `impl Hash for ImageKinds`

- <span id="imagekinds-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for ImageKinds`

- <span id="imagekinds-partialeq-eq"></span>`fn eq(&self, other: &ImageKinds) -> bool` — [`ImageKinds`](#imagekinds)

### `ProjectRead<'b>`

```rust
struct ProjectRead<'b> {
    pub gcode_plates: Option<Vec<u32>>,
    // [REDACTED: Private Fields]
}
```

What one read of a `.3mf` returned: the parts [`ProjectReadOptions`](#projectreadoptions) asked for.

Borrows the buffer the read was given, which holds every member the read kept
(`slice_info.config`, `model_settings.config` and the images, one after another); a part that
wasn't asked for is simply absent (`None`, or an error from the method that needs it).
[`into_owned`](read/index.md#projectread) copies what is kept out of the buffer so the result outlives it.

#### Fields

- **`gcode_plates`**: `Option<Vec<u32>>`

  The plates the file holds G-code for, in archive order.
  
  `Some` when [`gcode_plates`](read/index.md#projectreadoptions) was asked for, or the read
  needed it to judge the front ([`plate_filaments`](read/index.md#projectreadoptions),
  [`bed_types`](read/index.md#projectreadoptions)), and then possibly empty.
  
  Exactly one plate is the plate a print of this file runs; with several the file can't say
  which (`.claude/rules/job-plate-resolution.md`).

#### Implementations

- <span id="projectread-into-owned"></span>`fn into_owned(self) -> ProjectRead<'static>` — [`ProjectRead`](#projectread)

  The same result with what it kept copied out of the buffer, for a caller that keeps it past the buffer's life.

  Copies every member the read kept, `model_settings.config` included.

- <span id="projectread-slice-info-text"></span>`fn slice_info_text(&self) -> Option<&str>`

  The text of `Metadata/slice_info.config`, or `None` when the read didn't reach it.

  Always there when [`slice_info`](read/index.md#projectreadoptions) was asked for; a read that
  asked only for what the front can answer has it only when the front couldn't. What
  [`parse_slice_info`](#parse-slice-info) and [`parse_sliced_for`](#parse-sliced-for) take.

- <span id="projectread-plate-filaments"></span>`fn plate_filaments(&self, plate: u32) -> Result<PlateFilaments, Error>` — [`PlateFilaments`](#platefilaments), [`Error`](../../error/index.md#error)

  Plate `plate`'s filaments: from `slice_info.config` ([`parse_slice_info`](#parse-slice-info)) when the read reached it, else from the front.

  The front gives them for a file with one plate of G-code
  ([`plate_filaments`](read/index.md#projectreadoptions)). They then carry no nozzle
  groups, `filament_maps` or `<nozzle>` elements, and `tray_info_idx` is the project's preset
  id: BambuStudio writes the same value to `slice_info.config`, while OrcaSlicer writes its
  own preset ids to the project and a `GF…` id to `slice_info.config`, so for an OrcaSlicer
  file the AMS match falls back from preset class to colour within the material.

  # Errors

  [`Error::InvalidArgument`](../../error/index.md#error) when neither source is in this read (nothing asked for the
  filaments, or `plate` isn't the single plate the front answered for), or the file lists
  plates but not `plate`; [`Error::NotSliced`](../../error/index.md#error) when it lists no plate;
  [`Error::ProtocolViolation`](../../error/index.md#error) for markup [`parse_slice_info`](#parse-slice-info) can't read.

- <span id="projectread-sliced-for"></span>`fn sliced_for(&self) -> Result<Option<String>, Error>` — [`Error`](../../error/index.md#error)

  The printer type id the file was sliced for: from `slice_info.config` ([`parse_sliced_for`](#parse-sliced-for)) when the read reached it, else from the front's `printer_model`.

  Pass it to [`PrintJobConfig::sliced_for`](../../mqtt/index.md).

  # Errors

  [`Error::InvalidArgument`](../../error/index.md#error) when neither [`sliced_for`](read/index.md#projectreadoptions)
  nor [`slice_info`](read/index.md#projectreadoptions) was asked for;
  [`Error::NotSliced`](../../error/index.md#error) when the file lists no sliced plate;
  [`Error::ProtocolViolation`](../../error/index.md#error) when two plates name different ids.

- <span id="projectread-filament-sequence"></span>`fn filament_sequence(&self, plate: u32) -> Result<Vec<u32>, Error>` — [`Error`](../../error/index.md#error)

  Plate `plate`'s filament change order: the filament ids in the order the slice changes to them, **1-based as the file writes them**.

  This is what
  [`PrinterClient::get_auto_nozzle_mapping`](../../client/index.md#printerclient)
  takes. The member is `Metadata/filament_sequence.json`, `{"plate_N": {"filament_sequence":
  [1, 2, ...]}}`, and BambuStudio falls back to the key `"sequence"` when a plate has no
  `"filament_sequence"` (`_BBS_3MF_Importer`, `bbs_3mf.cpp`; [`parse_filament_sequence`](#parse-filament-sequence)).
  A file with no such member, or none for `plate`, gives an empty list: BambuStudio then
  sends the printer an empty filament sequence.

  # Errors

  [`Error::InvalidArgument`](../../error/index.md#error) when [`filament_sequence`](read/index.md#projectreadoptions)
  wasn't asked for; [`Error::ProtocolViolation`](../../error/index.md#error) when the member isn't JSON this reader
  follows.

- <span id="projectread-bed-type"></span>`fn bed_type(&self, plate: u32) -> Option<BedType>` — [`BedType`](../../mqtt/commands/print_job/index.md#bedtype)

  The bed type the file records for `plate`, or `None`.

  `None` when [`bed_types`](read/index.md#projectreadoptions) wasn't asked for, and when the
  file says nothing known about the plate: neither a plate override nor a project value
  that [`BedType::from_slicer_name`](../../mqtt/commands/print_job/index.md#bedtype) knows. A plate's own override
  (`Metadata/model_settings.config`) wins, unless it is `"Default Plate"`, which follows
  the project's (`Metadata/project_settings.config`, `curr_bed_type`). An override this
  crate doesn't know is `None`, not the project's. **What the firmware does with each
  value is not verified on hardware**; see [`PrintJobConfig::bed_type`](../../mqtt/index.md).

- <span id="projectread-image"></span>`fn image(&self, plate: u32, kind: ImageKind) -> Option<&[u8]>` — [`ImageKind`](#imagekind)

  The image of `kind` for `plate`, or `None` when it wasn't asked for or the file has none.

- <span id="projectread-images"></span>`fn images(&self) -> impl Iterator<Item = (u32, ImageKind, &[u8])>` — [`ImageKind`](#imagekind)

  Every image kept, as `(plate, kind, bytes)`, in the order the file holds them.

#### Trait Implementations

##### `impl Clone for ProjectRead<'b>`

- <span id="projectread-clone"></span>`fn clone(&self) -> ProjectRead<'b>` — [`ProjectRead`](#projectread)

##### `impl Debug for ProjectRead<'b>`

- <span id="projectread-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for ProjectRead<'b>`

- <span id="projectread-default"></span>`fn default() -> ProjectRead<'b>` — [`ProjectRead`](#projectread)

##### `impl PartialEq for ProjectRead<'b>`

- <span id="projectread-partialeq-eq"></span>`fn eq(&self, other: &ProjectRead<'b>) -> bool` — [`ProjectRead`](#projectread)

### `ProjectReadOptions`

```rust
struct ProjectReadOptions {
    // [REDACTED: Private Fields]
}
```

What [`PrinterClient::read_project`](../../client/index.md#printerclient) and [`read_project`](members/index.md#read-project) read of a `.3mf`; the default asks for nothing.

Built by chaining: `ProjectReadOptions::default().gcode_plates().slice_info()`.
[`print_dialog`](read/index.md#projectreadoptions) is what a print dialog needs.

#### Implementations

- <span id="projectreadoptions-gcode-plates"></span>`fn gcode_plates(self) -> Self`

  Wants the plates the file holds G-code for ([`gcode_plates`](#gcode-plates)).

- <span id="projectreadoptions-slice-info"></span>`fn slice_info(self) -> Self`

  Wants `Metadata/slice_info.config` itself ([`ProjectRead::slice_info_text`](read/index.md#projectread)), which is after the G-code.

  A file without it is [`Error::NotSliced`](../../error/index.md#error). For the model or a plate's filaments alone,
  [`sliced_for`](read/index.md#projectreadoptions) and [`plate_filaments`](read/index.md#projectreadoptions) can stop at
  the front of the file instead.

- <span id="projectreadoptions-sliced-for"></span>`fn sliced_for(self) -> Self`

  Wants the printer type id the file was sliced for ([`ProjectRead::sliced_for`](read/index.md#projectread)).

  Taken from `project_settings.config`'s `printer_model` when a supported model carries that
  name, which needs only the front of the file; otherwise from `slice_info.config`, after the
  G-code. A file with neither is [`Error::NotSliced`](../../error/index.md#error).

- <span id="projectreadoptions-plate-filaments"></span>`fn plate_filaments(self) -> Self`

  Wants each plate's filaments ([`ProjectRead::plate_filaments`](read/index.md#projectread)).

  For a file with one plate of G-code they come from the front: that plate's
  `plate_<N>.json` and `project_settings.config`. A file with several plates, or a front that
  doesn't list them, is read on to `slice_info.config`. A file with neither is
  [`Error::NotSliced`](../../error/index.md#error).

- <span id="projectreadoptions-bed-types"></span>`fn bed_types(self) -> Self`

  Wants what the file records of each plate's bed type ([`ProjectRead::bed_type`](read/index.md#projectread)).

  For a file with one plate of G-code, that plate's `Metadata/plate_<N>.json` gives it, at the
  front of the file. Otherwise the read goes on to `Metadata/model_settings.config` and uses
  `Metadata/project_settings.config` with it. A file lacking them is not an error: the plates
  it can't say anything about have no bed type.

  **Memory:** `model_settings.config` (about 16 KB), when read, is kept whole in the buffer.
  `project_settings.config` (about 64 KB inflated) and `plate_<N>.json` are never kept: the
  keys wanted are scanned out as they inflate, in a 32 KiB window borrowed from the end of the
  buffer (the caller's slice, or a `Vec` grown for the read) and released when the member
  ends. So the bed types cost a transient 32 KiB, plus 16 KB kept for a multi-plate file.

- <span id="projectreadoptions-filament-sequence"></span>`fn filament_sequence(self) -> Self`

  Wants each plate's filament change order ([`ProjectRead::filament_sequence`](read/index.md#projectread)), from `Metadata/filament_sequence.json`.

  The ids are the order the slice changes to filaments, **1-based as the file writes them**,
  which is what
  [`PrinterClient::get_auto_nozzle_mapping`](../../client/index.md#printerclient)
  takes. BambuStudio reads a plate's list from the key `filament_sequence` and falls back to
  `sequence`. A file with no such member is not an error: the plate's sequence is empty,
  which is what BambuStudio then sends the printer.

  The member sits after the G-code, so over FTPS this alone reads about a whole download, and
  it is known absent only at the central directory. Over the file tunnel it is one `SUB_FILE`
  request, and from a local file one central directory lookup. A kept member is held whole in
  the buffer (a few KB).

- <span id="projectreadoptions-images"></span>`fn images(self, plates: PlateSelection, kinds: ImageKinds) -> Self` — [`PlateSelection`](#plateselection), [`ImageKinds`](#imagekinds)

  Wants the front-section images of `kinds` for the selected plates, replacing an earlier call.

- <span id="projectreadoptions-print-dialog"></span>`fn print_dialog() -> Self`

  What a print dialog needs: the G-code plates, the model the file was sliced for, each plate's filaments, the bed types, and every plate's `plate_<N>_small.png`.

  For a file with one plate of G-code whose model a supported row names, all of it comes from
  the front of the file, a few hundred KB however long the G-code is. A file with several
  plates is read on to `slice_info.config` and `model_settings.config`, after the G-code.
  [`ProjectRead::slice_info_text`](read/index.md#projectread) is `None` unless that happened; chain
  [`slice_info`](read/index.md#projectreadoptions) to always have it.

  The images default to the 128×128 thumbnail ([`ImageKinds::SMALL`](read/index.md#imagekinds)), about 3 KB a plate
  against about 15 KB for the 512×512 `plate_<N>.png`: a C6 with MQTT and FTPS open had
  about 85 KB to spare for a 3-plate file's whole read, which the larger kind doesn't fit
  (sizes from the offsets in `reference/02_ftps.md` [REF-FTPS-3MF-FRONT]: `plate_1.png` at
  286, `plate_1_small.png` at 14924, `plate_no_light_1.png` at 17986).

  To ask for other kinds, chain [`images`](read/index.md#projectreadoptions) onto it, which replaces this
  call's choice: `ProjectReadOptions::print_dialog().images(PlateSelection::All,
  ImageKinds::PLATE)`. `ImageKinds::NONE` asks for no images.

- <span id="projectreadoptions-is-empty"></span>`fn is_empty(&self) -> bool`

  Whether the options ask for nothing, so a read has nothing to do.

#### Trait Implementations

##### `impl Clone for ProjectReadOptions`

- <span id="projectreadoptions-clone"></span>`fn clone(&self) -> ProjectReadOptions` — [`ProjectReadOptions`](#projectreadoptions)

##### `impl Debug for ProjectReadOptions`

- <span id="projectreadoptions-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for ProjectReadOptions`

- <span id="projectreadoptions-default"></span>`fn default() -> ProjectReadOptions` — [`ProjectReadOptions`](#projectreadoptions)

##### `impl Eq for ProjectReadOptions`

##### `impl PartialEq for ProjectReadOptions`

- <span id="projectreadoptions-partialeq-eq"></span>`fn eq(&self, other: &ProjectReadOptions) -> bool` — [`ProjectReadOptions`](#projectreadoptions)

### `PlateFilament`

```rust
struct PlateFilament {
    pub id: u32,
    pub filament_type: String,
    pub color: String,
    pub tray_info_idx: String,
    pub nozzle_diameter: Option<f32>,
    pub nozzle_volume_type: Option<String>,
    pub nozzle_groups: Vec<u32>,
}
```

One filament a plate uses, as `slice_info.config` lists it.

#### Fields

- **`id`**: `u32`

  The project filament index, **1-based**, as the file writes it.
  
  This is the `filament_id` `build_ams_mapping2` takes, and
  the position (minus one) of this filament's entry in an `ams_mapping2` array. BambuStudio
  holds it 0-based internally and writes `id + 1`.

- **`filament_type`**: `String`

  The material, such as `"PLA"` or `"PETG"`.

- **`color`**: `String`

  The colour as the file writes it, `"#RRGGBB"` (or `"#RRGGBBAA"`).

- **`tray_info_idx`**: `String`

  The filament preset's id, such as `"GFA00"`; empty for a custom preset.
  
  BambuStudio's `filament_id`, which it matches against a tray's `tray_info_idx`. The file
  has no `setting_id`, so BambuStudio's finer preset match never fires for a file's filament.

- **`nozzle_diameter`**: `Option<f32>`

  The nozzle diameter in mm the slicer printed this filament with, `None` when the file
  records none (absent, unparseable or not above zero).
  
  Resolved as BambuStudio's `fill_slicing_nozzle_info` does for a file
  (`SelectMachine.cpp`): the filament's `group_id` list selects the plate's `<nozzle>`
  elements and the smallest of their `nozzle_diameter` values wins; with no `<nozzle>`
  matched, the filament's own `nozzle_diameter` attribute is used. BambuStudio's last
  fallback, the machine's nozzle-mapping result and the preset bundle, has no counterpart
  here. A hotend rack's automatic mapping reads it; `None` skips the nozzle check.

- **`nozzle_volume_type`**: `Option<String>`

  The flow the slicer printed this filament with, as the file spells it (`"Standard"`,
  `"High Flow"`, `"TPU High Flow"`, `"TPU285"`, `"E3D High Flow"`), or
  [`NozzleFlow::HYBRID_VOLUME_TYPE`](../../types/telemetry/device/index.md#nozzleflow) when the filament's nozzles differ in flow; `None`
  when the file records none.
  
  Resolved like [`nozzle_diameter`](slice_info/index.md#platefilament). A `<nozzle>` element's unknown
  `volume_type` reads as `"Standard"`, as in BambuStudio's `_handle_start_config_nozzle`; the
  filament's own attribute is kept as written.

- **`nozzle_groups`**: `Vec<u32>`

  The `group_id` list of this filament's `<filament>` element, the ids of the plate's
  [`<nozzle>`](SlicedNozzle) elements it prints with, in the order the file lists them.
  
  Empty when the attribute is absent or empty. A value that isn't an unsigned integer is
  dropped, as BambuStudio's `parse_int_list` (`bbs_3mf.cpp`) drops what it can't read.

#### Trait Implementations

##### `impl Clone for PlateFilament`

- <span id="platefilament-clone"></span>`fn clone(&self) -> PlateFilament` — [`PlateFilament`](#platefilament)

##### `impl Debug for PlateFilament`

- <span id="platefilament-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl PartialEq for PlateFilament`

- <span id="platefilament-partialeq-eq"></span>`fn eq(&self, other: &PlateFilament) -> bool` — [`PlateFilament`](#platefilament)

### `PlateFilaments`

```rust
struct PlateFilaments {
    pub plate: u32,
    pub filaments: Vec<PlateFilament>,
    pub filament_maps: Option<Vec<u8>>,
    pub printer_model_id: Option<String>,
    pub dynamic_nozzle_map: bool,
    pub nozzles: Vec<SlicedNozzle>,
}
```

The filaments one plate uses, and the extruder each project filament was assigned to.

#### Fields

- **`plate`**: `u32`

  The plate, 1-based, as telemetry's `plate_idx` reports it.

- **`filaments`**: `Vec<PlateFilament>`

  The filaments the plate prints with, in file order. A project filament the plate doesn't
  use isn't listed.

- **`filament_maps`**: `Option<Vec<u8>>`

  The extruder of every **project** filament, indexed by `id - 1`: `1` is the left (deputy)
  extruder and `2` the right (main) one. `None` when the file records none.
  
  Only a dual-nozzle project sets it to anything but a single extruder.

- **`printer_model_id`**: `Option<String>`

  The printer type id the plate was sliced for, such as `"C12"` for a P1S or `"N2S"` for an
  A1; `None` when the file records none or an empty one.
  
  BambuStudio's `printer_model_id` plate metadata (`PRINTER_MODEL_ID_ATTR`, `bbs_3mf.cpp`).
  Whether a printer accepts it is
  [`ModelQuirks::accepts_sliced_for`](../../quirks/index.md#modelquirks).

- **`dynamic_nozzle_map`**: `bool`

  Whether the slicer assigned filaments to nozzles dynamically.
  
  The plate's `<metadata key="enable_filament_dynamic_map" value="true"/>`
  (`ENABLE_FILAMENT_DYNAMIC_MAP_ATTR`, `bbs_3mf.cpp`); absent or any other value is `false`.
  It selects version 1 of the `get_auto_nozzle_mapping` request
  ([`PrinterClient::get_auto_nozzle_mapping`](../../client/index.md#printerclient)).

- **`nozzles`**: `Vec<SlicedNozzle>`

  The plate's `<nozzle>` elements, in file order. A malformed one is skipped.

#### Implementations

- <span id="platefilaments-extruder-of"></span>`fn extruder_of(&self, id: u32) -> Option<u8>`

  The extruder value of filament `id` (1-based), or `None` when the file records none for it.

- <span id="platefilaments-is-deputy"></span>`fn is_deputy(&self, id: u32) -> bool`

  Whether filament `id` (1-based) is assigned to the left (deputy) extruder.

#### Trait Implementations

##### `impl Clone for PlateFilaments`

- <span id="platefilaments-clone"></span>`fn clone(&self) -> PlateFilaments` — [`PlateFilaments`](#platefilaments)

##### `impl Debug for PlateFilaments`

- <span id="platefilaments-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl PartialEq for PlateFilaments`

- <span id="platefilaments-partialeq-eq"></span>`fn eq(&self, other: &PlateFilaments) -> bool` — [`PlateFilaments`](#platefilaments)

### `SlicedNozzle`

```rust
struct SlicedNozzle {
    pub group_id: u32,
    pub extruder_id: u32,
    pub diameter: String,
    pub volume_type: String,
}
```

One `<nozzle>` element of a plate in `slice_info.config`: a logical nozzle the slice used.

BambuStudio's `_handle_start_config_nozzle` (`bbs_3mf.cpp`) reads `id`, `extruder_id`,
`nozzle_diameter` and `volume_type` from it. The text fields are as the file wrote them.

#### Fields

- **`group_id`**: `u32`

  The `id`, which a filament's [`nozzle_groups`](slice_info/index.md#platefilament) names; `0`
  when it doesn't parse, as BambuStudio's `atoi` gives.

- **`extruder_id`**: `u32`

  The `extruder_id` as the file writes it, **1-based**: `1` is the left (deputy) extruder
  and `2` the right (main) one. `0` when it doesn't parse.

- **`diameter`**: `String`

  The `nozzle_diameter` text, such as `"0.4"`; empty when absent.

- **`volume_type`**: `String`

  The `volume_type` text, such as `"Standard"` or `"High Flow"`; empty when absent.
  
  BambuStudio reads an unknown one as `Standard`.

#### Trait Implementations

##### `impl Clone for SlicedNozzle`

- <span id="slicednozzle-clone"></span>`fn clone(&self) -> SlicedNozzle` — [`SlicedNozzle`](#slicednozzle)

##### `impl Debug for SlicedNozzle`

- <span id="slicednozzle-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for SlicedNozzle`

##### `impl PartialEq for SlicedNozzle`

- <span id="slicednozzle-partialeq-eq"></span>`fn eq(&self, other: &SlicedNozzle) -> bool` — [`SlicedNozzle`](#slicednozzle)

### `JobPrefix<'a>`

```rust
struct JobPrefix<'a> {
    pub bytes: &'a [u8],
    pub gcode_plates: Vec<u32>,
}
```

The start of a job's `.3mf` and the plates it holds G-code for, from [`Ftps::read_job_prefix`](../index.md).

#### Fields

- **`bytes`**: `&'a [u8]`

  The bytes read, from offset 0. Pass them to [`front_members`](#front-members) for plate images.

- **`gcode_plates`**: `Vec<u32>`

  What [`gcode_plates`](#gcode-plates) returns for these bytes.

#### Trait Implementations

##### `impl Debug for JobPrefix<'a>`

- <span id="jobprefix-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

### `ImageKind`

```rust
enum ImageKind {
    Plate,
    Small,
    NoLight,
    Top,
    Pick,
}
```

One of the images a sliced `.3mf` stores at its front for each plate.

All five are written stored (uncompressed) before the G-code
(`reference/02_ftps.md` [REF-FTPS-3MF-FRONT]).

#### Variants

- **`Plate`**

  `Metadata/plate_<N>.png`.

- **`Small`**

  `Metadata/plate_<N>_small.png`, the 128×128 thumbnail.

- **`NoLight`**

  `Metadata/plate_no_light_<N>.png`.

- **`Top`**

  `Metadata/top_<N>.png`.

- **`Pick`**

  `Metadata/pick_<N>.png`; decode its pixels with [`pick_identify_id`](#pick-identify-id).

#### Implementations

- <span id="imagekind-const-all"></span>`const ALL: [Self; 5]`

- <span id="imagekind-member"></span>`fn member(self, plate: u32) -> String`

  The archive member holding this kind of image for `plate`.

#### Trait Implementations

##### `impl Clone for ImageKind`

- <span id="imagekind-clone"></span>`fn clone(&self) -> ImageKind` — [`ImageKind`](#imagekind)

##### `impl Copy for ImageKind`

##### `impl Debug for ImageKind`

- <span id="imagekind-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for ImageKind`

##### `impl Hash for ImageKind`

- <span id="imagekind-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for ImageKind`

- <span id="imagekind-partialeq-eq"></span>`fn eq(&self, other: &ImageKind) -> bool` — [`ImageKind`](#imagekind)

### `PlateSelection`

```rust
enum PlateSelection {
    All,
    Only(Vec<u32>),
}
```

Which plates' images a read keeps.

#### Variants

- **`All`**

  Every plate the file has images for.

- **`Only`**

  Only these plates, 1-based.

#### Trait Implementations

##### `impl Clone for PlateSelection`

- <span id="plateselection-clone"></span>`fn clone(&self) -> PlateSelection` — [`PlateSelection`](#plateselection)

##### `impl Debug for PlateSelection`

- <span id="plateselection-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for PlateSelection`

##### `impl PartialEq for PlateSelection`

- <span id="plateselection-partialeq-eq"></span>`fn eq(&self, other: &PlateSelection) -> bool` — [`PlateSelection`](#plateselection)


---

## Functions

### `read_project`

```rust
async fn read_project<'b>(source: impl UploadSource, options: &super::read::ProjectReadOptions, buf: &'b mut [u8]) -> Result<super::read::ProjectRead<'b>, crate::error::Error>
```

**Types:** [`UploadSource`](../../upload/index.md#uploadsource), [`ProjectReadOptions`](#projectreadoptions), [`ProjectRead`](#projectread), [`Error`](../../error/index.md#error)

Reads the parts `options` asks for of the `.3mf` in `source`, keeping them in `buf`.

This is [`PrinterClient::read_project`](../../client/index.md#printerclient) for a file
the caller holds itself (a card, a desktop file, a buffer), with the same
[`ProjectReadOptions`](#projectreadoptions), the same [`ProjectRead`](#projectread) and the error kinds of its file tunnel route:
a member over its read cap is [`Error::ProtocolViolation`](../../error/index.md#error), where an FTPS read reports
[`Error::InvalidArgument`](../../error/index.md#error). Size `buf` as that method documents. Options that ask for nothing return an empty result without a read.

**What it costs.** A read that wants the G-code plates, or the images of every plate
([`PlateSelection::All`](read/index.md#plateselection)), first streams the front of the file, which stops at the first plate
G-code (a few hundred KB however long the G-code is), or at the first member the slicers write
after it. Then each member that is read by name costs one central directory lookup: the
file's last 4 KiB (64 KiB only for an archive with a long comment), the central directory in
4 KiB pieces, and the member's own bytes. `slice_info.config` is always read by name, for
`sliced_for` and `plate_filaments` alike (so no printer's nozzle count is needed), and
`project_settings.config` is scanned for its keys and not kept.

# Errors

- [`Error::InvalidArgument`](../../error/index.md#error) for a member over its cap or what is left of `buf` (the message
  names it and its size), a plate's filaments the file doesn't list, and a `source` that ends
  before its own length.
- [`Error::NotSliced`](../../error/index.md#error) for an archive with no `slice_info.config` when it was asked for.
- [`Error::ProtocolViolation`](../../error/index.md#error) for bytes that aren't a `.3mf` this reader follows (no end of
  central directory, a Zip64 or multi-disk archive, an encrypted member, a method other than
  stored or deflate, a failed inflate or CRC-32), a member over its read cap, or a
  `slice_info.config` or `filament_sequence.json` that isn't UTF-8.

Whatever `source`'s own read fails with.

### `read_project_with_progress`

```rust
async fn read_project_with_progress<'b>(source: impl UploadSource, options: &super::read::ProjectReadOptions, buf: &'b mut [u8], progress: impl FnMut(u64) -> core::ops::ControlFlow<()>) -> Result<super::read::ProjectRead<'b>, crate::error::Error>
```

**Types:** [`UploadSource`](../../upload/index.md#uploadsource), [`ProjectReadOptions`](#projectreadoptions), [`ProjectRead`](#projectread), [`Error`](../../error/index.md#error)

[`read_project`](#read-project) that reports how far the front phase has got, and that its caller can stop.

`progress` is called with the bytes of the file the front phase has read so far, after each
chunk. It runs on the reading task between chunks, so a caller updates a progress bar or
checks a Cancel flag there. Return `ControlFlow::Break` to stop: the read returns
[`Error::Cancelled`](../../error/index.md#error) and keeps nothing. The members read by name are quick and are not
reported, and a read with no front phase never calls `progress`. The cost is that of
[`read_project`](#read-project).

# Errors

As [`read_project`](#read-project), and [`Error::Cancelled`](../../error/index.md#error) when `progress` stopped it.

### `parse_filament_sequence`

```rust
fn parse_filament_sequence(text: &str, plate: u32) -> Result<Vec<u32>, crate::error::Error>
```

**Types:** [`Error`](../../error/index.md#error)

Parses plate `plate`'s filament change order out of an already inflated `filament_sequence.json`.

The file is `{"plate_N": {"filament_sequence": [1, 2, ...]}}`, and BambuStudio falls back to
the key `"sequence"` when a plate has no `"filament_sequence"` (`_BBS_3MF_Importer`,
`bbs_3mf.cpp`). The ids are returned as written, 1-based. A missing plate, or a plate with
neither key, gives an empty list.

# Errors

[`Error::ProtocolViolation`](../../error/index.md#error) when the text isn't JSON, or a sequence holds anything but an
unsigned integer.

### `parse_slice_info`

```rust
fn parse_slice_info(text: &str, plate: u32) -> Result<PlateFilaments, crate::error::Error>
```

**Types:** [`PlateFilaments`](#platefilaments), [`Error`](../../error/index.md#error)

Parses plate `plate`'s filaments out of an already inflated `slice_info.config`.

Reads the `<plate>` blocks BambuStudio's exporter writes: `<metadata key="index" value="N"/>`
names the plate, `<metadata key="filament_maps" value="1 2 ..."/>` gives the extruder of each
project filament, and each `<filament id=".." tray_info_idx=".." type=".." color=".."/>` is a
filament the plate uses. `<mixed_filament>` elements are not filaments here. The XML entities
`&amp; &lt; &gt; &quot; &apos;` are unescaped in attribute values; any other `&` is kept.

# Errors

- [`Error::NotSliced`](../../error/index.md#error) when the file lists no plate at all: an unsliced project.
- [`Error::InvalidArgument`](../../error/index.md#error) when it lists plates but none has index `plate`.
- [`Error::ProtocolViolation`](../../error/index.md#error) for markup it can't scan, a `<filament>` with no valid positive
  `id`, or a `filament_maps` with a value that isn't a number.

### `parse_sliced_for`

```rust
fn parse_sliced_for(text: &str) -> Result<Option<String>, crate::error::Error>
```

**Types:** [`Error`](../../error/index.md#error)

Parses the printer type id the sliced file's plates were sliced for, out of an already inflated `slice_info.config`.

Reads every `<plate>`'s `<metadata key="printer_model_id" value="C12"/>`. `None` when the
plates carry no id or an empty one.

# Errors

- [`Error::NotSliced`](../../error/index.md#error) when the file lists no sliced plate: an unsliced project.
- [`Error::ProtocolViolation`](../../error/index.md#error) when two plates name different ids (or one has none), or for
  markup [`parse_slice_info`](#parse-slice-info) can't scan.

### `front_members`

```rust
fn front_members<'a, const N: usize>(prefix: &'a [u8], names: [&str; N]) -> Result<[Option<&'a [u8]>; N], crate::error::Error>
```

**Types:** [`Error`](../../error/index.md#error)

Finds the members named in `names` in `prefix`, the first bytes of a `.3mf`, returning each one's bytes or `None`.

`None` means the member isn't in the front section (`[Content_Types].xml` and the
`Metadata/` entries that follow it): a plate number the job doesn't have, or a slicer that
wrote no pick image. Members are returned only when stored uncompressed, as the slicers write
PNGs; a requested member that is compressed is an error rather than bytes the caller can't
use. Stored members are checked against their data descriptor's CRC-32 and sizes.

The walk stops once every requested member is found, so `prefix` needs to reach only the end
of the last of them.

# Errors

- [`Error::InvalidArgument`](../../error/index.md#error) when `prefix` ends before the walk could settle every name:
  read a longer prefix.
- [`Error::ProtocolViolation`](../../error/index.md#error) when the bytes aren't the layout described in the module
  doc: not a ZIP, an encrypted entry, an entry whose end can't be found without inflating
  it, a descriptor that disagrees with the data, or a requested member that is compressed.

### `gcode_plates`

```rust
fn gcode_plates(prefix: &[u8]) -> Result<Vec<u32>, crate::error::Error>
```

**Types:** [`Error`](../../error/index.md#error)

Returns the plates whose G-code a `.3mf` holds, read from the start of the file, in archive order.

Both slicers' exporters (`_BBS_3MF_Exporter::_save_model_to_file`) write one
`Metadata/plate_<N>.gcode.md5` for every plate with G-code, all in one loop and before the
first `Metadata/plate_<N>.gcode`. A file sent to a printer stores no meshes
(`SaveStrategy::SkipModel`), so that list sits just past the front section: within the first
30–55 KB on the files measured (`reference/02_ftps.md` [REF-FTPS-3MF-FRONT]). The printer can
only print G-code the file holds, so when this returns exactly one plate, that is the plate
being printed. Several mean the file alone can't say which.

The walk ends at the first plate's G-code member, at the first member the slicers write only
after the G-code (`Metadata/model_settings.config` in every file: a file with no G-code is
still read past its meshes, which come first), or at the central directory. Those early ends
rely on the slicers' member order, so they apply only while every non-empty entry carries the
slicers' data-descriptor flag. A file another tool rewrote is walked to its central directory, its
plates taken from every checksum and G-code name.

# Errors

As [`front_members`](#front-members): [`Error::InvalidArgument`](../../error/index.md#error) when `prefix` ends before the list does,
[`Error::ProtocolViolation`](../../error/index.md#error) for a file the walk can't follow, such as one that stores its
meshes uncompressed before the list.

### `pick_identify_id`

```rust
const fn pick_identify_id(rgba: [u8; 4]) -> Option<u32>
```

Decodes one pick-image pixel, given as `[r, g, b, a]`, into the `identify_id` of the object it belongs to.

The id is `(b << 16) | (g << 8) | r`, as BambuStudio's `SkipPartCanvas::LoadPickImage` and
`GetIdAtImagePt` (via `SkipIdHelper::reverse`) and ha-bambulab's
`_identify_objects_in_pick_image` decode it. Returns `None` for background: a transparent
pixel (ha-bambulab skips alpha 0) or black (BambuStudio drops alpha and treats id 0 as none).

Anti-aliased edges hold blended colours that decode to ids no object has. BambuStudio takes
each object's majority colour; count pixels per id and keep the dominant ones, or check the
ids against telemetry, rather than trusting every decoded pixel. A plate whose pick image
holds one id has one object, and skipping objects on it is pointless.

### `pick_image_member`

```rust
fn pick_image_member(plate: u32) -> String
```

Name of plate `plate`'s pick image: `Metadata/pick_<plate>.png`.

Each object on the plate is filled with one flat colour encoding its `identify_id`, the id
[`PrinterClient::skip_objects`](../../client/index.md#printerclient) takes; decode a
pixel with [`pick_identify_id`](#pick-identify-id).

### `plate_image_member`

```rust
fn plate_image_member(plate: u32) -> String
```

Name of plate `plate`'s image inside the `.3mf`: `Metadata/plate_<plate>.png`.

`plate` is 1-based, as telemetry's `plate_idx` reports it; `plate_idx` is authoritative over
the archive's own plate data (`reference/03_mqtt_telemetry.md`, "`plate_idx`"). P1 and A1
printers don't send `plate_idx`; see that section for what BambuStudio falls back to.

### `plate_small_image_member`

```rust
fn plate_small_image_member(plate: u32) -> String
```

Name of plate `plate`'s 128×128 thumbnail: `Metadata/plate_<plate>_small.png`.

