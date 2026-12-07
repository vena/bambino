---
paths:
  - "src/client/transfer_keepalive.rs"
  - "src/client/files.rs"
  - "src/ftps/client.rs"
  - "src/ftps/protocol.rs"
  - "src/file_tunnel/client.rs"
  - "src/mqtt/client/mod.rs"
---

A long file transfer must not end the MQTT session (#716). `PrinterClient`'s file calls take `&mut self` and run to completion, and the MQTT keep-alive PINGREQ is sent only from inside an MQTT read, so a transfer longer than about 45 s (`MQTT_KEEP_ALIVE_SECS` 30, times 1.5) used to get the client dropped by the broker.

**The transfer loops call a `TransferHook` between chunks** (`src/client/transfer_keepalive.rs`): `FtpsClient::upload_from_with` (per 64 KiB chunk), `FtpsClient::download_file_each_with` (`read_each_to_eof`, per read the sink accepted), `FileTunnelClient::upload_with` (per chunk) and `download_with` (per fragment but the last). The hook sits in the loop, not in the sink, because the sink is a synchronous `FnMut`. The public methods (`upload_from`, `download_file_each`, `upload`, `download`) pass `NoHook`. `PrinterClient::upload_file`, `download_file` and `read_project`'s FTPS read (`read_project_over_ftps`, which `read_print_dialog`, `read_slice_info`, `read_gcode_plates` and `read_plate_images` share, and `start_print`'s model lookup on a printer without the tunnel, #717, #724) and its tunnel front download (`project_over_tunnel`, through `download_with`) pass `MqttService`, which borrows `self.mqtt` and `self.timer` disjointly from the FTPS/tunnel field. **A new full-file transfer path must take the hook the same way**, or it reintroduces the drop.

**What `MqttService` does.** It does nothing without an MQTT session (it never dials) and without a real clock (`TimerProvider::has_real_clock`), where a read could block forever. Otherwise on every call it runs `send_keepalive_if_due` (writes only when a ping is due), and at most once per `TRANSFER_SERVICE_INTERVAL_MS` it runs `MqttClient::drain_available`: up to `MQTT_DRAIN_MAX_FRAMES` frames, each read bounded by `MQTT_DRAIN_READ_BUDGET_MS` through `read_exact_packet` and the shared `read_state`, so a frame cut off by the deadline resumes on the next read (`.claude/rules/wire-read-deadline.md`). Packet handling is `handle_packet`, shared with `poll_wire`, so PUBACKs, `in_flight` and the zombie timer behave identically. Messages go to the back of `pending_messages`, which `poll_telemetry()` drains first, in order. Draining stops, without evicting, when `pending_bytes` is within one worst-case message of `MQTT_PENDING_BUFFER_MAX_BYTES`; the rest waits in the socket under TCP flow control.

**A servicing error never fails the transfer.** It is logged (`log::warn!`), and `MqttService` stops servicing for the rest of that transfer. A session it left poisoned is redialed by the next command (`ensure_mqtt`, #713). A read deadline expiring is the normal "nothing more now" case, not an error.

**Not serviced:** the wait for the final FTPS `226` or tunnel reply after the last chunk, and the transfer's setup (`PASV`, `STOR`, init). Short calls (listings, deletes, thumbnails, prefix reads) don't use the hook.

**Verified on hardware over FTPS only** (#716, `esp32-hw-probe` on an ESP32-C6 against a P1S). A 23.6 MB upload and download, about 100 s each, kept the session on one TLS handshake. A PINGREQ went out every 20 s and each was answered, and telemetry from during the transfer came back from `poll_telemetry()` in order. Throughput was within 0.5% of the same transfer with MQTT never connected, and the unserviced final-reply wait was under 2 s. The tunnel routes (`upload_with`/`download_with`) and `read_project_over_ftps`'s timing (#717) are unverified: the mock tests prove the calls happen, not that a real broker keeps the session or that a drain read doesn't slow a transfer (`.claude/rules/wire-framing-hardware-verification.md`). A change to the drain's read shape or budget needs a new hardware run.
