---
paths:
  - "src/client/**"
---

`PrinterClient` is being split into per-channel views that borrow disjoint fields, so a consumer can run several channels of one client at once with `join`/`select` on one task (#790). `MqttView` (`src/client/mqtt_view.rs`) exists; the file tunnel view and `channels()` follow (#789), then FTPS (#793).

**MQTT logic lives on `MqttView`, once.** The view borrows `self.mqtt`, `core.mqtt` (`MqttState`), `core.config` (`ClientConfig`), the MQTT connector and factory, and the timer; nothing else. Connecting, publishing (`dispatch`, `publish_payload`), reading (`poll_telemetry`, `poll_until`, `await_ack`, `await_reply`), classifying messages and every cache update are `impl MqttView` blocks, kept in the file the logic always lived in. `PrinterClient`'s MQTT methods are one-line calls through `self.mqtt_view()`. A new piece of MQTT machinery goes on the view; give `PrinterClient` a forwarding method only if something outside the view calls it. A view method can't call anything on `PrinterClient`, which is what keeps the borrow disjoint. `quirk_context()`, `firmware_this_connection()` and the settings `home_flag` check are `MqttState` methods for the same reason, and the view has its own `quirks()`/`capabilities()`.

**The view's public set is deliberate** (owner decision on #792): `connect`, `poll_telemetry`, `poll_raw`, `keepalive_tick`, `request_pushall`, `await_ack`, and print control (`stop_print`, `pause_print`, `resume_print`, `stop_print_after_error`, `resume_print_after_error`, `ignore_error_and_resume`, `stop_drying`). Other typed commands stay on `PrinterClient` only. **Never add a generic publish to the view:** the temperature, motion and model safety checks live in the typed methods. No wait helper either: `poll_telemetry` is safe to cancel, so a consumer builds waits with its executor's timeout and `select!`, which keeps a stop one branch away. A command's send is not safe to cancel (a cancelled write poisons the session), which the view's docs say.

**Methods that span channels stay on `PrinterClient`, never on a view:** anything that needs two channels, or the telemetry cache together with another channel (`upload_storages`, `upload_file`, `start_print`'s model lookup, `job_file`, `read_project` and its wrappers, `list_folder`, the routing helpers). The cache getters stay on `PrinterClient` until #794.
