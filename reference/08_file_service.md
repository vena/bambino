# Chapter 8: Port-6000 File Service

---

### 8.1 Network Boundary & Sources [REF-FILESVC]

Port 6000 on newer printers carries a TLS file service besides (or instead of) the chamber-image JPEG stream [REF-CAM-BINARY]. It lists, reads, deletes and uploads files on the printer's storage, reads individual members of a stored `.3mf` without downloading it, and serves in-memory files such as the running job's pick images and a camera preview. It reaches internal/eMMC storage, which FTPS on port 990 does not show. Newer firmware (H2D `01.03`, H2S `01.02`, P2S, X2D) can keep the print file there, announced by a `brtc://emmc/<name>` URL in the print command, and then FTPS may have no copy. How often that happens varies: bambuddy found the P2S and H2C with nothing on FTPS, but an H2D on `01.03.00.00` with a card inserted still had each such file under `/cache` (`print_storage.py`, bambuddy #2780 and #2856).

bambino's client is `src/file_tunnel/` (`FileTunnelClient`, `PrinterClient::file_tunnel`). It implements every request below; notifies are read and skipped. `SUB_FILE` reads one member per request, without `zip`, and `FILE_DEL` deletes one file per request. `PrinterClient::read_running_job_images` routes the running job's images through the `mem:/16` read before FTPS. Nothing has been run against a printer that serves the tunnel; the upload's pipelining is the least certain part (§8.4).

Bambu Studio reaches this service as `bambu:///local/<ip>?port=6000&user=bblp&passwd=<access code>` through the closed `libBambuSource` (`Bambu_Create`/`Bambu_Open`/`Bambu_StartStreamEx(tunnel, 0x3001)`/`Bambu_SendMessage`/`Bambu_ReadSample`). Off-LAN, the same JSON bodies travel over a cloud-minted TUTK session with different framing; bambino is LAN-only and ignores that path.

**Sources and what each one establishes:**

| Source | Layer | Notes |
|---|---|---|
| BambuStudio `src/slic3r/GUI/Printer/PrinterFileSystem.{h,cpp}` | JSON request/reply bodies, command and result codes, client flow | Authoritative for the JSON layer. The framing lives in the closed plugin, so Studio cannot speak to it. |
| ha-bambulab `custom_components/bambu_lab/pybambu/media_sources.py`, `Tcp6000MediaSource` | Framing, handshake, LIST_INFO / FILE_DOWNLOAD / REQUEST_MEDIA_ABILITY | Working client, used where FTPS hides the file. |
| open-bamboo-networking (ClusterM, commit `fbf8ff2`): `src/tunnel_local.cpp`, `src/tunnel_upload.cpp`, `research/06.04-port-6000.md`, `research/09.06-commands.md` | Framing, handshake acks, reject frame, upload pipelining, `mem:/` reply stream, ability reply | A drop-in replacement for Bambu's network plugin, reverse-engineered from MITM and Frida captures of the stock plugin against a **P2S** and an **X2D**. |
| OpenBambuAPI `lan-file-tunnel.md` | — | **Contradicted on framing** by both working clients above (it describes a 64-byte auth packet and `cmdtype` in the header). Don't use it for the wire format. It also calls `SUB_FILE` a change subscription, which Studio's use contradicts (see 8.4). It credits the command names to a `LocalControlTunnel.cpp` in "bambu_net_oss"; no such file exists in grumpydevelop/bambu_network_oss (commit `6d43a3e`), which implements MQTT, SSDP and FTPS only and has no port-6000 code. |
| bambuddy | — | Has no port-6000 file client. |

**Confidence.** The JSON layer comes from BambuStudio. The framing and handshake come from two independent working clients, ha-bambulab and open-bamboo-networking, which agree byte for byte. bambuddy has nothing to compare against. BambuStudio's framing is in its closed-source network plugin, so under the `backlog` skill's `evidence.md` a real-printer capture confirms what it shows ("Where the vendor's code is closed…"). Details that only open-bamboo-networking reports are marked **(OBN only)**. That marks where the detail comes from, not doubt about it: each one is a capture from a real printer (P2S, X2D, and H2C community reports), and it confirms exactly what it captured. What no capture shows is said so where it matters. The open behaviours are in #637.

---

### 8.2 Transport, Framing & Handshake

**Transport.** TCP 6000, implicit TLS from the first byte. The leaf certificate is `CN=<serial>`, under the same trust and SNI rules as the other LAN TLS ports [REF-NET-SECURE].

**Frame header**, 16 bytes, little-endian, before every payload in both directions:

| Offset | Size | Field |
|---|---|---|
| 0 | 4 | `payload_len`: bytes after this header (may be 0) |
| 4 | 4 | `magic` (table below) |
| 8 | 4 | `seq`: per-frame counter. Both clients seed it randomly and increment it per frame sent. It is not the JSON `sequence`. |
| 12 | 4 | zero |

**Magic values.** Byte 6 is the subchannel (`01` login, `02` control). Byte 7 is the direction (`01` client to printer, `00` printer to client).

| Magic (LE u32) | Direction | Purpose |
|---|---|---|
| `0x0101013F` | client to printer | Login |
| `0x0001013F` | printer to client | Login ack, typically 4 zero bytes **(OBN only)**. ha-bambulab reads one frame and ignores its contents. |
| `0x0102013F` | client to printer | Setup and every request |
| `0x0002013F` | printer to client | Setup reply, replies, streamed data **(OBN only)**. ha-bambulab doesn't check reply magics. |
| `0x0003013F` | printer to client | Reject: `payload_len` 8, payload `FF FF FF FF 00 00 00 00`, then the printer closes **(OBN only)**. Seen when a client sends the chamber-image 80-byte `0x3000` auth to a file-service session. |

**Handshake:**

1. **Login.** One frame with magic `0x0101013F` and a 16-byte payload: the username (`bblp`) then the LAN access code, each ASCII, truncated or NUL-padded to exactly 8 bytes. This is not the chamber-image 80-byte auth [REF-CAM-BINARY].
2. **Setup.** One control frame carrying this compact JSON:

   ```json
   {"sequence":0,"mtype":12291,"req":{"t_av":1,"mtype":12289,"peer_t":3,"pid":"<8 hex>","ver":"02.03.00.00"}}
   ```

   `12291` is `0x3003` (setup). `12289` is `0x3001`, Studio's `CTRL_TYPE`. Both clients send exactly these keys. ha-bambulab sends `pid` as 8 hex digits of its frame counter and `ver` as `02.03.00.00`. **(OBN only)**: stock Studio fills `pid`/`ver` from the URL's `cli_id`/`cli_ver`, the stock upload path sends `t_av` 0 with empty `pid`/`ver`, and the printer answers both forms the same way.
3. **Setup reply.** `{"mtype":12291,"sequence":0,"result":0,"reply":{}}`. `result == 0` means ready. Both clients treat anything else as failure.

---

### 8.3 Request & Reply Envelope

**Request** (control frame payload):

```json
{"mtype":12289,"cmdtype":<int>,"sequence":<int>,"req":{...}}
```

Studio builds `{"cmdtype","sequence","req"}`, and the plugin prepends `"mtype":12289` on the wire. Both working clients do the same. A request that carries binary (upload chunks, `mem:/` parameters) appends `\n\n` and then the binary **inside the same payload**.

**Reply:**

```json
{"cmdtype":<int>,"mtype":12289,"sequence":<int>,"result":<int>,"reply":{...}}
```

The reply may be followed by `\n\n` and binary in the same payload. Studio's `PrinterFileSystem::HandleResponse` treats everything up to the first `\n\n` as JSON and passes the rest on as data. ha-bambulab finds the end of the JSON by brace matching, then skips `\n\n` (or `\r\n\r\n`).

**Notify** (printer-initiated). There is no `result` key. `cmdtype` ≥ `0x100` and the body is in `notify`. Studio routes these by `cmdtype - 0x100`.

**Matching.** Studio matches replies on `sequence` alone. It runs one request at a time and keeps its own callback queue. The ha-bambulab and open-bamboo-networking clients match on `sequence` **and** `cmdtype` and discard anything else. That is the safer rule, because a reused session can carry a stale reply to an earlier command **(OBN only, observed on the upload path)**.

**Multi-frame replies.** A streamed reply sends several frames under one `sequence`: `result` 1 (`CONTINUE`) on each frame but the last, then `0` on the final frame or an error code. If the client abandons a stream before it finishes, Studio sends `TASK_CANCEL` for that `sequence`.

**Result codes** (`PrinterFileSystem.h`):

| Code | Name | Code | Name |
|---|---|---|---|
| 0 | `SUCCESS` | 14 | `FILE_READ_WRITE_ERR` |
| 1 | `CONTINUE` | 15 | `FILE_CHECK_ERR` |
| 2 | `ERROR_JSON` | 16 | `FILE_TYPE_ERR` |
| 3 | `ERROR_PIPE` | 17 | `STORAGE_UNAVAILABLE` |
| 4 | `ERROR_CANCEL` | 18 | `API_VERSION_UNSUPPORT` |
| 5 | `ERROR_RES_BUSY` | 19 | `FILE_EXIST` |
| 6 | `ERROR_TIME_OUT` | 20 | `STORAGE_SPACE_NOT_ENOUGH` |
| 10 | `FILE_NO_EXIST` | 21 | `FILE_CREATE_ERR` |
| 11 | `FILE_NAME_INVALID` | 22 | `FILE_WRITE_ERR` |
| 12 | `FILE_SIZE_ERR` | 23 | `MD5_COMPARE_ERR` |
| 13 | `FILE_OPEN_ERR` | 24 / 25 | `FILE_RENAME_ERR` / `SEND_ERR` |

Studio also uses some of these for its own client-side failures (`ERROR_PIPE`, `ERROR_CANCEL`, `ERROR_TIME_OUT`), so the enum alone doesn't say which ones the printer sends. Two values outside the enum have been reported. `-9203` came from a P2S when a client broke the upload pipelining rule in 8.4 **(OBN only)**. `result: 2` with `cmdtype: 0xFFFFFFFF` came back for `LIST_INFO` on H2S `01.02.00.00` (OpenBambuAPI). That second report used OpenBambuAPI's contradicted framing, so `ERROR_JSON` there more likely reflects a malformed request than a retired command (inferred).

---

### 8.4 Commands

`cmdtype` values from `PrinterFileSystem.h`: `LIST_INFO 1`, `SUB_FILE 2`, `FILE_DEL 3`, `FILE_DOWNLOAD 4`, `FILE_UPLOAD 5`, `REQUEST_MEDIA_ABILITY 7`, `LIST_CHANGE_NOTIFY 0x100`, `LIST_RESYNC_NOTIFY 0x101`, `TASK_CANCEL 0x1000`. Request shapes below are Studio's unless marked otherwise.

#### `REQUEST_MEDIA_ABILITY` (7): which storages exist

```json
{"peer":"studio","api_version":2}
```

Studio reads `reply.storage`, an array of storage labels. **(OBN only)**: a P2S answered `["emmc","udisk"]`. The stock upload path sends `{"api_version":3,"peer":"studio","peer_t":3}`, and an X2D answered `{"allow_internal_model_download":true,"api_version":3,"storage":["emmc","udisk"],"upload_storage":["emmc","udisk"]}`. ha-bambulab also accepts a bare array and the keys `upload_storage`/`storage_list`/`storages`, defensively. Probe this rather than guessing storages. **(OBN only)**: an H2C on `01.02.00.00` answers both the `api_version` 2 and 3 requests with the same reply, which has **no** `allow_internal_model_download` key. The key follows `fun2` bit 17 (see "Reading internal models" below). An H3C on `01.01.03.00` gives the same reply as the X2D, and a P3C's also has `allow_internal_model_download: true` (owners' reports, bambuddy #3555).

**Storage labels** seen in `storage` fields: `emmc`, `internal`, `udisk`, `sdcard`, `usb`, `external`, and an absent or empty value. Studio's file browser sends `storage` only when its panel has one selected (`m_file_storage`). **(OBN only)**: none for the External tab, `"internal"` for the Internal tab.

**The labels don't select the storage their names suggest.** **(OBN only)**: on an X2D, `LIST_INFO` `type:model` lists the USB stick only for an absent, `""` or `"external"` label; `"internal"`, `"emmc"`, **`"udisk"`** and **`"sdcard"`** all list internal storage (`/userdata/model/history/…`, `/userdata/model/bbl/<model>/…`). With the stick removed, the external labels answer `17` (`STORAGE_UNAVAILABLE`) while the internal ones keep listing. An H2C on `01.02.00.00` also lists internal storage for `"udisk"`, but without a stick it answers `17` for every label, internal ones included. An H2D on `01.04.20.00` answers `17` for every label (`emmc`, `internal`, `udisk`, `sdcard`, `usb`) even with a stick inserted; only a request with no `storage` lists, and it lists the stick alone. Jobs sent from Studio stay on its internal storage, so no listing shows them (ha-bambulab #2417, field report). For `type:timelapse` the X2D differs again: `""` lists `/media/usb0/timelapse/…`, `"internal"` returns an empty list, and `"emmc"`/`"udisk"` answer `17`. An earlier version of this section classed `udisk` and `sdcard` as external. bambino sends no label for the card and `"emmc"` for internal storage, which these results support.

**Naming storages to a user.** No upstream tells a user whether external storage is a microSD card or a USB stick, and none exposes it to a client: there is no per-model field and no field in the reply above that reliably says so. Checked 2026-12-08:

- **BambuStudio** (authoritative):
  - `SendToPrinterDialog::update_storage_list` builds the send targets from this reply's `storage` list. It shows `emmc` as "Cache" and every other label as "External", and greys out "External" when `DevStorage::get_sdcard_state()` is `NO_SDCARD`.
  - `SendToPrinterDialog::CreateMediaAbilityJob` reports "no SD card" instead when that list has one entry and no card is present.
  - `MediaFilePanel` shows "External" and "Internal" tabs. `CameraPopup` shows "External Storage".
  - `DevStorage::ParseV1_0` reads only the `sdcard` boolean, plus the `tl_{internal,external}_{free,total}_kb` counters under `device.cam`.
  - The machine profiles (`resources/printers/*.json`) carry only the booleans `support_send_to_sd`, `support_print_without_sd` and `support_save_remote_print_file_to_storage`, which don't name a medium.
- **bambuddy**: offers no storage choice. It uploads over FTPS only and words its storage errors as "SD card or USB drive" (`describe_upload_failure`, `services/bambu_ftp.py`).
- **ha-bambulab** (supporting only): `HomeFlag.usb_connected` (`pybambu/models.py`) reads a `device.storage` list whose entries carry `name` (`"usb"`), `total` and `used`. Its H3C and P3C mocks carry it. Neither BambuStudio nor bambuddy reads that list, and no capture in this repo has it, so bambino doesn't decode it. `media_sources.py` groups `udisk`, `sdcard` and `usb` as external labels.

Whether a printer *has* internal storage is answerable live: this reply's list holds `emmc`. Studio's print path separately gates printing from eMMC on `fun2` bit 0 (`is_support_print_with_emmc`). External presence is the `sdcard` state (`03_mqtt_telemetry.md`), with the H2S caveat there. bambino reads both in `PrinterClient::upload_storages`, whose `UploadStorages::accepts` applies Studio's send-job test: external storage must be `HAS_SDCARD_NORMAL`.

**How often the upstreams re-read the list** (checked 2026-12-12). None re-reads it on a timer during a connection:

- **BambuStudio** reads it once per tunnel connection of the send dialog: `SendToPrinterDialog::OnConnection` calls `CreateMediaAbilityJob` when the tunnel connects. `SendToPrinterDialog::Reset` clears the list and drops the tunnel; `Show`, `on_selection_changed` and `on_cancel` call it, so each opening of the dialog and each change of printer reads it again. `PrinterFileSystem::RequestMediaAbility` has no caller. External presence is not re-read here: it is the `sdcard` state from every report (`MachineObject::parse_home_flag`, `parse_new_info`), which `update_show_status` samples when the dialog picks a printer.
- **ha-bambulab** reads it at connect (`BambuClient.connect` runs `probe_remote_media_sources`), then caches the result, a failure included, for `TCP6000_PROBE_TTL_SECONDS` (300 s, `pybambu/media_sources.py`). `_remote_media_sources` (`pybambu/models.py`) re-probes only when a media operation runs after that has passed, so an idle connection never re-reads it.
- **bambuddy** doesn't use this service. It takes external presence from the report's `sdcard` (`_update_state`, `services/bambu_mqtt.py`) and has no internal-storage list.

**Per model, without a session** (checked 2026-12-11). No upstream records a model's storages directly. `ModelQuirks::internal_storage_support` and `external_storage_support` give the nearest answers, with their provenance:

- **Internal:** `fun2` bit 0 when reported. Otherwise BambuStudio's per-model `support_print_without_sd` (`resources/printers/*.json`), which Studio's print dialogs use to let a job start with no card. It is true for X1, X1C, X1E, X2D, P2S, P3C, H2S, H2D, H2D Pro, H2C and H3C, and false for P1P, P1S, A1, A1 mini and A2L. bambuddy agrees for the H2 series, P2S and X2D (`services/print_storage.py`: their firmware keeps sent files on eMMC) and says nothing of the X1 series, P3C or H3C. An unrecognized model is `Assumed(false)`. The false models also don't serve this service, the only way to reach internal storage. ha-bambulab has no per-model storage data.
- **External:** assumed on every model. No upstream records it per model, but both treat every model as having it: bambuddy says port 990 "on every Bambu model" serves external storage (`services/print_storage.py`), and Studio's FTPS `SendJob`, the send path on every model without this service, targets it. Over this service, Studio's `SendToPrinterDialog::update_storage_list` shows each non-`emmc` label as "External", greyed out for `NO_SDCARD`.
- The profiles' other storage booleans don't answer it: `support_send_to_sd` is a firmware-version feature gate (false at `00.00.00.00` and true from `01.01.01.00` in the X1 profiles), and `support_save_remote_print_file_to_storage` is the "store sent files" setting (`ModelQuirks::supports_store_sent_files`). `fun2` bit 17 (`is_support_model_internal_storage`) is about reading internal models, not about having internal storage (see "Reading internal models" below).

#### `LIST_INFO` (1): list files

```json
{"type":"timelapse"|"video"|"model","storage":"<label, optional>","api_version":2,"notify":"DETAIL"}
```

The reply is `reply.file_lists[]` with `name`, `path`, `time` (Unix seconds), `size`. ha-bambulab also reads an optional per-entry `storage`. Studio rejects a `video`/`model` listing that comes back without `path`, as `FILE_TYPE_ERR` ("old printer that always return timelapses"). `path` is what every later command addresses a file by. **(OBN only)**: `type:model` lists `.3mf` files only.

**The list is flat.** `LIST_INFO` has no path field and no folder concept: one request returns every file of one storage and type, each with its own `path`. bambino hands that list on as the printer sent it (`PrinterClient::tunnel_list_files`) and never rebuilds folders from the entries' `path`s. A storage the printer answers `17` for isn't there; `tunnel_list_files` returns that as an `Error::TunnelReply` with `result` 17, not as an empty list.

#### `SUB_FILE` (2): read members of a stored file without downloading it

This is not a subscription. It reads named members out of a file that `LIST_INFO` listed:

```json
{"paths":["<file.path>#Metadata/plate_1.png", "<file.path>#Metadata/slice_info.config"],"zip":true,"storage":"<label, optional>"}
```

- A member is addressed as `<path from LIST_INFO>#<member path inside the zip>`. The member `#thumbnail` is a video's thumbnail.
- Studio's `FetchModel` asks for `_rels/.rels`, `3D/3dmodel.model`, `Metadata/model_settings.config`, `Metadata/slice_info.config`, `Metadata/project_settings.config`, `Metadata/filament_sequence.json` (since commit `2d28bb4e0`, commented "Optional part: only written by newer Studio versions") and each `plate_thumbnail_*` member, with `"zip": true`. The reply is then a zip archive containing those members. Studio's `UpdateFocusThumbnail2` requests one image member at a time without `zip`.
- An older form, `{"files":[<name>, ...]}`, asks for thumbnails by bare name (Studio's `OldThumbnail` path).
- **(OBN only)**: its client asks for `#Metadata/plate_<n>.png`, then `#Metadata/plate_no_light_<n>.png`, to get a plate image. It used to fall back to `#thumbnail` as well, but OBN's own X2D probe found that `#thumbnail` is a **video's** thumbnail only: `<file>.gcode.3mf#thumbnail` answers `result 14`. The X2D returns the same bytes with or without `api_version`/`peer`, and Studio never sends them in `SUB_FILE`.

Each reply frame's `reply` carries `path`, `size`, an optional `mimetype` and `thumbnail`, and `continue: true` when more fragments of the **same** member follow. The member's bytes follow `\n\n`. `size == 0` means the member is missing. `result` stays `CONTINUE` until the last member.

**Reply details (OBN only, X2D probe with a direct client):**

- **Raw mode (no `zip`)**: one frame per requested member, in request order, `result 1` on every frame but the last and `0` on the last. `reply.path` echoes the request entry exactly and is the only way to tell which member a frame holds. `mimetype` is `""` for `.3mf` members.
- **Zip mode**: the members are packed into one zip, streamed in 20 480-byte fragments. `reply.path` is the bare `<file>`, without `#`, and `reply.offset` is the fragment's offset in the zip.
- **A missing member or file answers `result 14` (`FILE_READ_WRITE_ERR`) with `reply` `{"path":"<entry>","size":0,"thumbnail":"<entry>"}`**, not a `result 0` frame with `size 0`. The same applies to `#thumbnail` on a `.3mf`, a path without `#`, and any `/media/usb0/…` path with the stick removed (`14`, not `17`). Studio's `UpdateFocusThumbnail2` keys "missing" on `size == 0`, which this reply also satisfies. A relative path or one outside the printer's file area (`/etc/passwd#x`) answers `2` with no `reply`.
- **The first failing entry ends the request.** In raw mode, entries before it have already arrived with `result 1`, the failure ends the sequence, and later entries are never sent. In zip mode one missing member fails the whole request with `14` and no data. Probe alternative member names in separate requests. (Studio's own `FetchModel` now names an optional member in a zip request, which by this rule would fail for an older file without it; nothing upstream records whether it does.)
- **Raw frames are capped at 262 144 bytes** (reply JSON + `\n\n` + member). Above that, a member up to 1 MiB gets **no reply at all** and the session stalls for about 12–13 s before it answers the next request; above 1 MiB the answer is an immediate `14`. Zip mode has no such cap. Studio only fetches small thumbnails raw.
- **`storage` has no effect with an absolute path**: a `/media/usb0/…` path with `storage:"emmc"` and a `/userdata/…` path with no `storage` both succeed.

**Reading internal models depends on `fun2` bit 17.** **(OBN only, for the refusal)**: every printer OBN has seen lists `/userdata/model/…` through `LIST_INFO`, but only one that sets `fun2` bit 17 (`is_support_model_internal_storage`) lets a client read those files:

| Printer, firmware | `fun2` | Bit 17 | `allow_internal_model_download` | Reads of `/userdata/model/…` |
|---|---|---|---|---|
| X2D `01.02.00.00` | `B7B77` | set | `true` | served (`SUB_FILE`, `FILE_DOWNLOAD`) |
| X2D `01.03.00.00` | `10000B7B77` | set | `true` | `SUB_FILE` of `history/…#Metadata/plate_1.png` served, raw and zipped |
| P2S `01.02.00.00` | `3973` | clear | not recorded | `FILE_DOWNLOAD` and `FILE_DEL` answer `2` |
| H2C `01.02.00.00` | `2011FF` | clear | key absent | `SUB_FILE` and `FILE_DOWNLOAD` answer `2`, with or without Developer Mode |
| H2D `01.03.00.00` | — | clear | — | `SUB_FILE` and `FILE_DOWNLOAD` answer `2` (third-party report OBN cites) |
| H3C `01.01.03.00` | `19F833B7F` (ha-bambulab mock, same firmware) | set | `true` | `FILE_DOWNLOAD` served (bambuddy #3555) |
| P3C, firmware not stated | `19F833B7F` (ha-bambulab mock, `01.01.03.00`) | set | `true` | `SUB_FILE` of `Metadata/plate_N.png` served; `FILE_DOWNLOAD` untested (bambuddy #3555) |

The `2` comes back whether or not the file exists, so the firmware rejects the path itself. Internal *timelapses* (`/userdata/media/timelapse/…`) are still served on the P2S, so the refusal covers the model tree, not all of `/userdata`. BambuStudio shows its Internal tab for models only when bit 17 is set (`MediaFilePanel.cpp`), so stock Studio never reads internal models on these printers. ha-bambulab's mocks agree on which models set the bit (X2D, H3C and P3C set; H2C and P2S clear); its commit `28bec1f` independently reports an H2C refusing a download of an internal copy with `2`.

This needs the file's `path`, so reaching the running job means first finding its file in `LIST_INFO`.

#### `FILE_DOWNLOAD` (4): download a whole file

```json
{"path":"<path>","offset":0}
```

or `{"file":"<name>","offset":0}` when `LIST_INFO` gave no `path`. Each reply frame carries `reply.offset` (where this fragment starts), `reply.total`, `reply.size` (fragment length) and the fragment after `\n\n`. The last frame adds `reply.file_md5`, the hex MD5 of the whole file, compared case-insensitively. Studio checks both `total` and the MD5. An H3C on `01.01.03.00` sends 20 KiB fragments with `result` 1 and the last with `result` 0 and a `file_md5` that matches the file (bambuddy #3555).

**A missing file answers `15` (`FILE_CHECK_ERR`)**, not `10` (`FILE_NO_EXIST`): seen on the H3C (`01.01.03.00`, bambuddy #3555) and for a file on the X2D's stick, where the reply carries `reply.file` **(OBN only)**. `SUB_FILE` answers `14` for the same case (above).

**The running job's `/data/Metadata/` isn't served**, although telemetry's `gcode_file` can name a path in it (`/data/Metadata/plate_1.gcode`). Every probe answered `2`:

| Printer, state | Paths | Source |
|---|---|---|
| X2D `01.03.00.00`, LAN, `FINISH` | `/data/Metadata/{plate_1.png, slice_info.config, plate_1.gcode}`, a non-existent file there, `/data` (no `reply` on any) | **(OBN only)**, `research/06.04-port-6000.md` |
| H2C, cloud mode, printing | `/data/Metadata/{slice_info.config, plate_4.png, plate_4.gcode.md5, project_settings.config}`, `/mnt/data/Metadata/slice_info.config`, relative `Metadata/slice_info.config`, and `mem:` followed by such a path | ha-bambulab #1520 |
| H2D `01.04.20.00`, at print start | `/data/Metadata/plate_1.png` | ha-bambulab #2417 |

A missing file answers `15` instead (above), so `2` rejects the path itself. No X2D probe ran during a print. To read the running job's members, use `mem:/16` with `get_project_file` (next).

**`mem:/<index>`: in-memory files.** The same command with `path: "mem:/<index>"` reads a file the printer holds in memory, parameterised by a JSON blob after `\n\n`:

```text
{"mtype":12289,"cmdtype":4,"sequence":N,"req":{"path":"mem:/16","offset":0,"mem_dl_param_size":<len(blob)>}}
\n\n{"sequence_id":1,"version":1,"peer_host":"studio","command":"get_project_file","file_rel_path":"Metadata/pick_1.png"}
```

- **`mem:/16` with `get_project_file`** reads a member of **the running job's** `.3mf` by relative name, with no path. Studio's skip-objects dialog (`PartSkipDialog::DownloadPartsFile`, then `PrinterFileSystem::GetPickImages`/`GetPickImage`/`DownloadRamFile`) uses it for three members: `Metadata/pick_<plate>.png`, `Metadata/model_settings.config` and `Metadata/slice_info.config`. `<plate>` is the plate index the printer reports (`plate_idx`). Where the service exists, this is a path-free alternative to bambino's FTPS route (`PrinterClient::job_file` and `read_plate_images`' front-of-file read, #630, #632 and #639). bambino also asks it for `Metadata/plate_<plate>.png` and `Metadata/plate_<plate>_small.png`; that those are served the same way is inferred, not sourced. It still needs the plate number, which P1/A1 telemetry doesn't send (see `Telemetry::job_plate`).
- **`mem:/26`** is the printer preview image. Studio's `MediaPlayCtrl::start_device_image_flow` fetches it through `FileTransferObject::DownloadMemFile`. **(OBN only)**: the stock plugin sends the same `get_project_file` blob with an empty `file_rel_path` and `sequence_id` equal to the request's `sequence`, and the X2D returned a 1920×1080 JPEG.

The first reply frame carries `reply.mem_dl_param_size` and the printer's own JSON blob of that length after `\n\n`, for example `{"result":0}`. That blob is not file data. Studio treats a missing `result`, `result == 1`, or `size == 0` in it as failure. The data frames and the final `file_md5` follow as for a normal download. **(OBN only)**: on a P2S, a 73 KiB JPEG arrived as 20 KiB fragments carrying `frag_id`, with the final frame at `result` 0.

#### `FILE_UPLOAD` (5): chunked upload

1. Init (JSON only): `{"type":"model","storage":"<label>","path":"<name>","total":<bytes>}`. Read the reply before sending any data. `result` 1 (`CONTINUE`) or 19 (`FILE_EXIST`; continue, it overwrites) carries `reply.chunk_size` in **KiB** and `reply.offset` (resume point).
2. Chunks, all on the init's `sequence`: `{"frag_id":<n>,"offset":<bytes>,"size":<bytes>}` + `\n\n` + bytes. The last chunk adds `"file_md5"`, the lowercase hex MD5 of the whole file.
3. One final reply, `result` 0. How long a printer takes to send it after a large file is unmeasured (OBN's P2S capture of 2.6 MiB took about 0.75 s in all). BambuStudio's `SendToPrinterDialog::UploadFileProgressCallback` restarts a 200 s timer (`timeout_period`) at a progress of exactly 99 and stops it at any other, and the timer only shows an error; the closed plugin's own limit is unknown. OBN's `run_chunked_upload` sets 120 s per socket operation, not for the whole upload. bambino waits 300 s in all, as it does for FTPS's `226`.

**(OBN only), P2S**: send every chunk back to back without reading between them. Waiting for a per-chunk reply, or polling the socket mid-pipeline, gets `-9203` for files over 255 KiB. The printer sends no per-chunk replies, so read exactly one final reply. A P2S reported `chunk_size` 255, and an X2D 255 over LAN. `storage: "emmc"` uploads land in `/userdata/model/history/<path>` on the X2D, where a `FILE_DOWNLOAD` of that path returns the uploaded bytes. Don't send `FILE_DEL` before an upload: `FILE_EXIST` already overwrites.

**(OBN only), H2C `01.02.00.00`** (community report): the same pipeline shape (init `result 1` with `chunk_size` 255, no per-chunk replies, one final `result 0`), with three differences:

- **`history/` is an 8-entry ring.** An upload into a full ring silently evicts the oldest entry, which then disappears from `LIST_INFO`. The same cap is reported for the H2D. `/userdata/model/bbl` is untouched.
- **Every path is cut to its basename.** `nest1/<name>`, `../<name>` and `/data/<name>` were all accepted and landed as `/userdata/model/history/<name>`.
- **The file can't be read back.** `FILE_DOWNLOAD` of the uploaded file answers `2` (the bit-17 refusal above), so the X2D read-back does not hold here.

Not exercised on the H2C: `result 19` on re-upload, uploads over 255 KiB, the `-9203` rule, and non-`.3mf` names.

**Failed or cancelled uploads** (checked 2026-12-08, GitHub issue #766; FTPS side in [REF-FTPS-PARTIAL-UPLOAD]):

- **No rename request.** The `cmdtype` set in `PrinterFileSystem.h` has none. `FILE_RENAME_ERR` (24) and `MD5_COMPARE_ERR` (23) appear only as result codes, in `PrinterFileSystem` and `SendToPrinterDialog`'s shared result enum. That fits a printer that writes an upload aside, checks the MD5 and renames it into place, but no source shows it: inferred, unverified.
- **Cancel and failure: nobody cleans up.** OBN (`09e98c8`) stops sending chunks and returns: `run_chunked_upload` (`src/tunnel_upload.cpp`) answers `cancelled` between chunks, and `run_upload_job` (`src/abi_ft.cpp`) reports `FT_ECANCELLED`, or `FT_EIO` with the printer's result for any other failure. Nothing in its `src/` sends `TASK_CANCEL`, and its `FILE_DEL` builder (`build_file_delete_abi`, `src/tunnel_local.cpp`) has no caller; only its `tools/` proxies delete, on an FTP client's request. BambuStudio's own layer (`SendToPrinterDialog` in `src/slic3r/GUI/SendToPrinter.cpp`, `23a33758`) cancels the job on its timeout and when the dialog closes, and `UploadFileRessultCallback` only shows the error and drops the job: no delete, no listing. What the closed plugin does under `ft_job_cancel` (`FileTransferJob::cancel`) is unknown.
- **Resume.** OBN honours a non-zero init `reply.offset`: it hashes the file's first `offset` bytes and sends from there. Every observed init answered `offset` 0, and no source records what the printer keeps from an interrupted upload, whether a later init for the same name resumes it, or whether a partial upload is visible in `LIST_INFO`.
- **Which bytes a resumed upload's `file_md5` covers is unverified** (#852). OBN (`run_chunked_upload`) hashes the whole file, the skipped bytes included, and bambino does the same. BambuStudio's `PrinterFileSystem::UploadFileTask` hashes only from the offset on, but nothing calls its entry point, `RequestUploadFile` (OrcaSlicer's copy is the same): Studio's real uploads go through `SendToPrinterDialog::CreateUploadFileJob` into the closed plugin. At offset 0 the two forms agree. Only a capture of an upload whose init answered a non-zero `offset`, with its `file_md5` and the final `result`, settles it. `bambino-cli files <IP> <SERIAL> tunnel-upload` makes and prints one, if the printer resumes: interrupt an upload with `--stop-after`, then run it again; `--md5 from-offset` sends the other form.
- **Delete.** `FILE_DEL` above is the only removal request. OBN advises against sending it before an upload.

bambino follows them: `upload_file` never deletes, and reports a failure after the printer accepted the upload as `Error::UploadIncomplete` (§8.6).

#### `FILE_DEL` (3)

`{"paths":[<path>, ...]}`, or `{"delete":[<name>, ...]}` when there's no `path`. Studio sends at most 64 per request. **(OBN only)**: its client adds `storage`, and a P2S's `FILE_DEL` with `storage:"emmc"` sometimes reports paths under `/media/usb0/timelapse/`.

#### `TASK_CANCEL` (0x1000)

`{"tasks":[<sequence>, ...]}`. The reply's `reply.tasks` lists the sequences actually cancelled.

#### Notifies

`LIST_CHANGE_NOTIFY` (0x100) means the file list changed. `LIST_RESYNC_NOTIFY` (0x101) means the printer reset its index. Both are printer-initiated, with no request.

---

### 8.5 Which Printers Serve It

**Serves it:** P2S, X2D and H2C (open-bamboo-networking captures, X2D `01.02.00.00`; an H2C community report on `01.02.00.00` exercised ability, listing, upload and `SUB_FILE`). H2D and H2S are the printers ha-bambulab's client exists for, to reach internal storage FTPS doesn't show. The H3C and P3C serve it too, by owners' reports on real printers (bambuddy #3555), which cover internal storage only, not uploads or files on a USB drive:

- **H3C** `01.01.03.00`, LAN-only with Developer Mode, no card: `REQUEST_MEDIA_ABILITY`, `LIST_INFO` (`type:model`, `storage:emmc`, listing `/userdata/model/history/<name>` and `/userdata/model/bbl/`) and `FILE_DOWNLOAD` of internal models.
- **P3C**, firmware not stated: `REQUEST_MEDIA_ABILITY`, `LIST_INFO` (`storage:internal`) and `SUB_FILE` of `Metadata/plate_N.png`. `FILE_DOWNLOAD` is untested there.

The X1C and H2D Pro advertise it with `fun` bit 31 (below), but no source shows it exercised on them. On the H2C the service is reachable but refuses reads of internal model files (see `fun2` bit 17 in §8.4). **Unknown:** X1, X1E.

**Doesn't serve it: every chamber-image printer (A1, A1 Mini, A2L, P1P, P1S).** On a P1S running `01.10.00.00` (2026-10-15), with no camera client attached:

| Sent after TLS | Printer's response |
|---|---|
| The 8.2 login frame alone | Nothing within 5 s |
| Login and setup back to back (155 bytes) | Nothing within 10 s, connection held open |
| Login and setup back to back, long wait | Closed 60 s after the TLS handshake, having sent nothing |
| The 80-byte `0x3000` chamber auth, before and after the runs above | A JPEG frame within about 1 s |

The P1S's port 6000 is the chamber-image server only. It doesn't recognise the file-service login, and it doesn't send the `0x0003013F` reject the P2S file service uses. It just holds the connection until its 60 s idle close. The other chamber-image models are recorded as not serving it without a probe of their own. They share the P1S's port-6000 server: the same `0x3000` auth, the same one-connection limit and redial stall (bambuddy `fix(camera) #2521`, recorded in `src/camera/binary.rs`), and the same `ipcam` key set in every capture (below). The P2S file service, by contrast, accepts several simultaneous sessions **(OBN only)**.

**Telemetry can't detect it, and Studio's gate doesn't match the wire.** The file browser opens a LAN session only when the MQTT report has `print.ipcam.file.local == "local"` (`MachineObject::parse_json`, `MediaFilePanel::fetchUrl`). Its siblings are `file.remote` (`none`/`tutk`/`agora`/`tutk_agaro`) and `file.model_download`. Without them, Studio shows "Browsing file in storage is not supported in current firmware" and never dials. **No LAN capture of any model carries `ipcam.file`.** That covers ha-bambulab's mocks for A1, A2L, P1P, P2S, X1C, X2D, H2C, H2D, H2D Pro, H2S, H3C and P3C, printer reports pasted into ha-bambulab issues (X1C `01.12.00.00` #2122, H2D `01.04.20.00` #2254, H2C `01.01.05.00` #1894, X2D `01.01.00.80` #2425, P3C `01.01.00.00` #2450), bambino's P1S captures, OpenBambuAPI's `mqtt.md` example, and bambuddy's virtual-printer report. The P2S and X2D omit it and serve the service anyway, which is why open-bamboo-networking injects the block (`try_inject_ipcam_file_local` in `src/agent.cpp`). The `ipcam` key that does split the two groups in those captures is `rtsp_url`. It is present (a URL or `"disable"`) on every RTSPS model and absent on every chamber-image model. That is the camera split bambino's quirks already carry as `camera_protocol()`.

**`fun` bit 31 is the capability flag: `is_support_brtc`.** Studio declares it `bool is_support_brtc{false}; // fun[31], support tcp and upload protocol` (`DeviceManager.hpp`). It reads it in `MachineObject::parse_new_info`, numbering bits from the least-significant end of the hex string as `DevUtil::get_flag_bits` does. Studio gates two uses of this service on it:

- **Send to Printer** (`SendToPrinterDialog`). With the bit set, `update_show_status` opens an `ft_*` tunnel to `bambu:///local/<ip>?port=6000…` (`GetConnection`) and `on_ok` uploads through `CreateUploadFileJob`, the chunked `FILE_UPLOAD`. Without it, or once the tunnel fails, Studio uploads over FTPS (`SendJob`). The fallback works like this: `GetConnection` arms an 8 s timer that marks the connection failed, and on a LAN printer `ChangeConnectMethod` then switches straight to FTP.
- **The skip-objects button.** `PrintingTaskPanel::enable_partskip_button` enables it only when `is_support_brtc` is set. The dialog then reads the pick image through `mem:/16`.

With the bit absent, Studio never uses the service. P1 and A1 firmware send no `fun` at all (03 §3.2.1, "Capability Bitfields Are Absent on P1 and A1"), so the bit is false there, which matches the P1S probe. In the captures above, bit 31 is set on every RTSPS model with a `fun` field: X1C (`01.09.00.01`, `01.12.00.00`), H2C, H2D, H2D Pro, H2S, H3C, P2S, P3C and X2D. It is clear on the A2L, the one chamber-image capture that has `fun`. So the X1C, H2C, H2D Pro, H3C and P3C advertise the service too. The H2C, H3C and P3C have since been exercised (above); the X1C and H2D Pro have not. The bit's meaning rests on BambuStudio alone. bambuddy doesn't parse it, though it independently records that H2-series, P2S and X2D firmware receive Studio's uploads over port 6000 (`print_storage.py`, `brtc://emmc/<name>` dispatch URLs).

**`ipcam.brtc_service` is not the gate.** ha-bambulab's X1C, H2 and P2S mocks report `"brtc_service": "enable"`, but no source says what it gates. open-bamboo-networking (`research/12.01.05-fields-camera-ai.md`) records two unranked readings. One is an off-LAN "Bambu WebRTC" camera transport, from third-party X1C telemetry seen alongside `DevSignal.bambu.com` signalling. The other is this port-6000 storage service. What "brtc" stands for is unknown. Whatever it means, the port-6000 service is plain TLS over TCP with JSON frames: it has no SDP, ICE, STUN or DTLS-SRTP, so it isn't WebRTC.

The other file-adjacent bits Studio decodes describe features, not the service: `fun` bit 28 (internal timelapse), `fun2` bit 0 (print with eMMC), `fun2` bit 17 (internal model storage) and `cfg` bit 42 (preview image, `mem:/26`). In ha-bambulab's mocks all four are set on the X2D, H3C and P3C, and only `fun2` bit 0 on the P2S. The P2S and H2C serve the service with `fun2` bit 17 clear, but then refuse reads of internal model files (§8.4).

**Skip objects** doesn't consult `ipcam.file`. Once the button is enabled (above), `PartSkipDialog::fetchUrl` dials port 6000 in LAN mode and falls back to TUTK on failure. Studio also parses `fun` bit 49 as `is_support_partskip`.

---

### 8.6 How bambino Uses It

- **Transport.** `RawStreamFactory` dials port 6000, `TlsConnector` wraps it with the serial as SNI, and the protocol runs over `AsyncIo`. `PrinterClient` uses the camera's connector slot (`with_file_tunnel()`), since no printer serves both on port 6000.
- **Allocation.** Each frame is read whole before parsing, so a payload over `DEFAULT_MAX_FRAME_PAYLOAD` (4 MiB) is refused. Lower the cap on an embedded heap (`with_file_tunnel_max_frame_size`). Downloads stream to a caller sink, and a fragment that would run past the reply's `total` is refused.
- **Integrity.** Every download checks `total` and `file_md5`, using the `md5` crate.
- **Sequencing.** One request in flight per session, matched on `sequence` and `cmdtype`. A failure `result` read in full (`Error::TunnelReply`) leaves the session usable. When the client stops a stream itself (a sink error, a caller's size limit, a refused `mem:/` read), it sends `TASK_CANCEL` and does not wait for the reply, as Studio does (`PrinterFileSystem::CancelRequests` returns at once; `HandleResponse` drops any frame whose `sequence` has no callback). The cancelled stream's late frames and the cancel's reply are discarded by `sequence` during later reads, within a bounded skip budget. Anything else that ends an operation before its request's final reply poisons the session: a transport failure (including a failed send of the cancel), a corrupt frame, a budget overrun, or a future the caller dropped. The next `PrinterClient` tunnel call then reconnects. No capture shows the cancel's reply, or whether the cancelled stream's frames keep arriving after it.
- **Uploads** are an opt-in call (`upload(storage, name, data)`); the existing FTPS print path is unchanged. The caller names the storage, and a job uploaded to `emmc` is started with `PrintJobConfig::from_internal_storage()`, which sends `url: "brtc://emmc/<name>"`. A file the tunnel *listed* is started with `PrintJobConfig::for_file`, which sends `url: "file://<listed path>"` instead (`reference/03_mqtt_telemetry.md`, "Network Path Rule"; unverified on hardware), and whose `start_print` model lookup matches the listed file's `path`, not its name. The MD5 is of the whole file, per open-bamboo-networking.
- **The two listings in `PrinterClient`** (`list_folder`/`list_folder_each` over FTPS, `tunnel_list_files`/`tunnel_list_files_each` over the tunnel; the flat routed `list_files` was removed in #788). A `PrinterFile` carries its service's address, so `download_file`, `delete_file`, `read_thumbnail`, `read_plate_images` and `read_gcode_plates` on it stay on that service, with no capability routing. The tunnel listing lists one storage per call and never falls back to FTPS; it sends no `storage` for the card and `emmc` (models) or `internal` (timelapses, videos) for internal storage, and a `17` is `Err(Error::TunnelReply { result: 17, .. })` for that storage, never an empty list. A tunnel listing reads no clock, so it never runs the FTPS clock probe. `read_thumbnail` reads the `thumbnail` member by `SUB_FILE`; `read_project` (which `read_print_dialog`, `read_slice_info`, `read_gcode_plates` and `read_plate_images` wrap, #724) copies each member into the caller's buffer and makes one `SUB_FILE` request per member: each named image, `slice_info.config`, and for bed types `model_settings.config` and `project_settings.config`, never batched, since a failing entry ends a multi-entry request; a member the file lacks is absent, except `slice_info.config`, which is an error ("not a sliced file") when asked for. The G-code plate list and images of every plate have no `SUB_FILE` source, so the download is fed chunk by chunk into the same streaming parser an FTPS read uses and cancelled (`TASK_CANCEL`) once they are settled, with no fixed limit on the front's length. `job_file` routes by the echoed start `url` (#785), not by capability. A card url is confirmed over FTPS with no tunnel request. An internal url (`brtc://emmc/<name>`, `file:///userdata/...`) lists internal storage only and takes the unique name match. Only with no start seen, or any other url, does it list both storages and take the unique name match. `upload_file(Internal)` goes over the tunnel to `emmc` (FTPS can't reach it), then lists `emmc` to find the stored file. Routed calls leave a working session open (`disconnect_file_tunnel()` closes it) and close one an error may have poisoned. **Not yet run against a printer.**
- **Opt-in tunnel reads of an FTPS-listed card file** (`with_tunnel_reads_of_card_files`, off by default; #787). For `read_project` and its wrappers and for `read_thumbnail`, a file addressed over FTPS is tried through the tunnel at `card_mount_path` + its FTPS path (`/media/usb0/cache/x.3mf`), on a model with a mount, when the tunnel connects. The mount rule was measured on an H2D by bambuddy (`services/print_storage.py`, `_LOCAL_FILE_SCHEME`) and on an H2C, where the same file was listed over both services (ha-bambulab PR 2152); it is unverified elsewhere (#637). Because a missing file and a missing member both answer `14` (`SUB_FILE` reply details), a project read first reads `[Content_Types].xml`, which every 3MF package holds, and falls back to FTPS unless it comes back; a thumbnail read falls back on `14` or any error. `download_file` is excluded: a fallback after bytes reached the sink would repeat them.
- **Capability detection.** `Capabilities::file_tunnel_support()` reads `fun` bit 31. A reported bit decides. Without one, a chamber-image model is refused without dialing, since a dial would hold its single port-6000 connection for 60 s. Any other model is tried, which differs from Studio's default of false: every captured RTSPS model that sends `fun` sets the bit. A failed handshake (a `0x0003013F` reject, a close, or the 8 s timeout per handshake reply, Studio's own budget) is the caller's signal to use FTPS. `ipcam.file` is never sent, so it can't be used.
