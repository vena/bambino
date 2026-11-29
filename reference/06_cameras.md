# Chapter 6: Video Streaming & Chamber Image Handshakes

---

### 6.1 Network Boundary & Interface Parameters [REF-CAM-RTSPS]

Bambu Lab printers support video streaming via two different protocol interfaces, divided cleanly by the processing capabilities of the model's core network processor:

1.  **RTSPS Interface (Port 322)**: Supported on high-capability models (`X1`, `X1C`, `X1E`, `X2D`, `P2S`, and `H2` series). These printers host a local RTSP server wrapped in TLS (RTSPS) with digest authentication.
2.  **Chamber Image Interface (Port 6000)**: Supported on constrained models (`P1P`, `P1S`, `A1`, `A1 Mini`, and `A2L`). These printers utilize a proprietary, low-overhead binary TCP socket protocol that delivers discrete JPEG frames [REF-CAM-BINARY].

---

### 6.2 Over-the-Wire Telemetry Payload Schema (The Read Stream)

The state of the camera is reported on the report topic under the `"print"` or `"ipcam"` structure:
*   `ipcam_dev`: State of the camera module, a string. BambuStudio `DevCamera::ParseIpcam` (`DeviceCore/DevCamera.cpp`) maps `"1"` to ready, `"2"` to released (the printer freed the camera for lack of resources; Studio shows "Camera preparing, please try again later"), and anything else to not present. BambuStudio alone.
*   `ipcam_record`: Indicates whether the local user stream or camera live feed is active (`"enable"` or `"disable"`).
*   `timelapse`: Indicates whether frame-by-layer timelapse recording is active (`"enable"` or `"disable"`).
*   `rtsp_url`: The RTSPS streaming URL (e.g. `"rtsps://192.168.1.64/streaming/live/1"`) or `"disable"` when RTSP streaming is turned off. On the H2 series and the X2D, Port 322 is closed by default in factory firmware and this field reports `"disable"` until "LAN Only LiveView" is enabled manually via the physical touchscreen interface. Clients should check this field before attempting an RTSPS connection.

**Source note:** the model list here is **setup documentation, not protocol-confirmed.** It tracks ha-bambulab's own setup guide, which lists "H2D / H2S / X2D" (`docs/setup.mdx`, commit `fea1425`). Neither reference client encodes this requirement in code and neither could — it is a statement about a printer's factory default, not a wire shape, so the usual BambuStudio/bambuddy cross-check cannot reach it. Enabling LiveView does not require enabling LAN mode generally.

---

### 6.3 Over-the-Wire Control Command Schema (The Write Stream)

#### Chamber Image Protocol Handshake (Port 6000) [REF-CAM-BINARY]
To establish a connection and begin streaming frames from a P1/A1 printer, the client must initiate a TLS handshake over Port 6000, and immediately transmit an **80-byte binary authentication packet**.

The packet is structured in little-endian byte ordering as follows:

| Offset (Bytes) | Size (Bytes) | Data Type | Field Value / Description |
| :--- | :--- | :--- | :--- |
| `0 - 3` | 4 | `uint32` | `0x00000040` (Magic Header) |
| `4 - 7` | 4 | `uint32` | `0x00003000` (Command ID: 12288) |
| `8 - 15` | 8 | `bytes` | Zero-padding (`\x00` * 8) |
| `16 - 47` | 32 | `string` | `"bblp"` (Null-padded ASCII username) |
| `48 - 79` | 32 | `string` | `<access_code>` (Null-padded ASCII access code) |

Once authenticated, the printer continuously streams JPEG payloads back over the socket. Each frame is preceded by a **16-byte header**:
*   **Bytes 0-3**: `uint32` payload size `N` (little-endian). This represents the size of the subsequent raw JPEG data.
*   **Bytes 4-15**: Padding / metadata. Not always zero: a P1S on `01.10.00.00` sends `01` at byte 8 (2026-10-15). Its meaning is unknown, and `src/camera/binary.rs` reads only bytes 0-3.

The client must parse the size `N`, validate that `N` does not exceed a sanity limit of 10MB (to guard against malformed headers causing unbounded allocation), read exactly `N` bytes of data, and verify that the payload starts with the JPEG magic marker `\xff\xd8` and ends with `\xff\xd9` before displaying the frame.

#### Media Control Protocol (Port 6000) [REF-CAM-MEDIA]

Port 6000 also carries a TLS file service on newer printers. It reads internal/eMMC storage, which FTPS on port 990 does not expose, and it can read members of the running job's `.3mf` without a path. It uses the same 16-byte little-endian frame header as the stream above but a different login. Its `mtype` values 12289/12291 sit next to the chamber-image command id 12288. The full protocol, its sources, and what is known about which printers serve it are in Chapter 8 [REF-FILESVC]. (X2D hides the print file from FTPS per bambuddy issue #3126, from a user report; the firmware version is not recorded.)

#### RTSPS Protocol Handshake (Port 322)
RTSPS connection URLs are formatted as:

```text
rtsps://bblp:<access_code>@<printer_ip>:322/streaming/live/1
```

Because the printer's embedded RTSP server utilizes implicit TLS (RTSPS) with custom certificate parameters, plain TCP decrypting proxies may be constructed locally to interface with standard stream parsers. Under this proxy architecture, RTSP request-line URLs must be rewritten in transit:
1.  Plain RTSP requests directed to the proxy (`rtsp://127.0.0.1:<local_port>`) are wrapped in SSL/TLS and forwarded to Port 322.
2.  RTSP request-line URLs must be rewritten in transit from `rtsp://127.0.0.1:<local_port>` to `rtsps://<printer_ip>:322` before reaching the printer, so a proxy that acts as its own independent RTSP client toward the printer sends its outbound request against the correct URI.

**This URI rewrite alone does not repair an already-computed Digest `Authorization` header.** The `response=` value in a Digest `Authorization` header is a hash computed by the client (the media player) against the URI *it* used, before the proxy sees the request. Rewriting only the request-line URI does not change that already-computed hash. A proxy that merely relays the player's original `Authorization` header verbatim (rather than independently authenticating to the printer itself, using the access code, as its own RTSP client) will still receive a 401 from the printer, because the printer computes its own expected hash against the rewritten URI and the two will disagree. `bambino`'s `rewrite_rtsp_request_uri` implements only the request-line text rewrite described above — it has no access to the Digest nonce/realm/access code and cannot recompute the `response=` hash.

---

### 6.4 Mechanical & Firmware Quirks

#### P2S Frame & Timestamp Freezing Quirk (Firmware `01.02.00.00`)
P2S printers running firmware `01.02.00.00` suffer from two distinct RTSP stream implementation bugs:
1.  **Slow Keyframe Pacing**: The initial metadata packet is too small for standard format probing. Demuxers must be configured with a larger probe size (at least `1,048,576` bytes / 1MB) and extended format analysis duration to correctly identify the stream structure.
2.  **Non-Advancing RTP Timestamps**: Every frame is erroneously stamped with a static timestamp of approximately `0.06` seconds. If the demuxer utilizes Constant Frame Rate (CFR) conversion with default stream-embedded timestamps, it will interpret every frame after the first as a duplicate and drop them, causing the video stream to freeze.
    *   *Mitigation*: The stream must be processed using the wall-clock packet arrival times rather than trusting the stream-embedded RTP clock ticks.

#### X1C RTSP Sessions End After About a Minute
A stock X1C ends every RTSP session after roughly one minute. A long-lived viewer must reconnect, and any reconnect limit must count *consecutive* failures (reset by a session that delivered frames), not reconnects over the stream's lifetime — a lifetime cap stops an X1C live view for good after about half an hour. *(Verification source: bambuddy `camera_profiles.py` `rtsp_reconnect_max`; single source.)*

---

### 6.5 Multiple Cameras (H3C) [REF-CAM-MULTI]

A printer with several cameras reports which one the live view shows and which can record, and takes commands to change both. Sources: BambuStudio `DeviceManager.cpp` (`MachineObject::parse_json`, `command_switch_camera`, `command_ipcam_record_cam`, `command_ipcam_record`) and ha-bambulab's `MOCK-H3C.json` capture. ha-bambulab (`pybambu/commands.py`, `SWITCH_LIVEVIEW_CAMERA_TEMPLATE`, and `pybambu/models.py`, `_update_liveview_cameras`) agrees on `change_liveview_cam_idx` and `current_liveview`/`support_liveview_cams`. bambuddy has no reference to any of these (checked 2026-11-29). No bambino capture; the commands are unverified on hardware.

**Telemetry**, inside `print.ipcam`. All ids are JSON integers; the lists are arrays of integers:

| Field | Type | Meaning |
| :--- | :--- | :--- |
| `current_liveview` | int | Camera the live view shows. BambuStudio reads it only when numeric, and resets to -1 when absent. |
| `support_liveview_cams` | int[] | Cameras that can be shown live. |
| `support_record_cams` | int[] | Cameras that can record. |
| `enable_record_cams` | int[] | Cameras currently recording. |
| `cam_present` | int[] | In the H3C capture `[1, 4]`, while `support_liveview_cams` and `support_record_cams` are `[4]`: an id list, not a bitmask or count. BambuStudio never reads it, so its meaning is unverified. bambino keeps it raw. |

ha-bambulab names id 4 "main" and id 5 "birdseye" (`LIVEVIEW_CAMERAS` in `pybambu/const.py`, citing Bambu Studio's `LiveviewCameraType`). The H3C capture itself only shows id 4 and id 1.

**Commands**, both published under the `camera` envelope (`{"camera": {...}}`), not `print`:

| Command | Fields |
| :--- | :--- |
| `change_liveview_cam_idx` | `sequence_id` (string), `camera_id` (int), `peer_name: "studio"`, `version: 1` |
| `ipcam_record_set` | `sequence_id` (string), `camera_id` (int), `control: "enable"` or `"disable"` |

`ipcam_record_set` without `camera_id` is BambuStudio's whole-printer recording toggle (`command_ipcam_record`), under the same envelope; it sends only `command`, `sequence_id` and `control`. bambino sends both: `CameraRecordRequest::whole_printer` / `PrinterClient::set_camera_recording_all` pairs with `IpcamTelemetry::recording` (`print.ipcam.ipcam_record`), and `per_camera` / `set_camera_recording` pairs with `enable_record_cams`. BambuStudio handles an echo of `ipcam_record_set` by checking for `camera_id` (per-camera, updates `enable_record_cams`) or not (whole-printer), but it does not match the echo's `sequence_id`, so no sequence-echo evidence exists and neither command is in `ACK_CORRELATED_COMMANDS`. BambuStudio does not read a `change_liveview_cam_idx` echo at all.

bambino refuses `set_liveview_camera` and `set_camera_recording` (not the whole-printer form, which BambuStudio does not guard either) client-side unless `camera_id` is in the reported `support_liveview_cams` / `support_record_cams`.

**Unverified:** whether the RTSPS stream (Port 322) or the JPEG stream (Port 6000) follows the selected live-view camera, and whether `change_liveview_cam_idx` affects anything beyond Bambu's own live view.
