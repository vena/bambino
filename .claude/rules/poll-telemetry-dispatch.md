---
paths:
  - "src/client/telemetry.rs"
  - "src/mqtt/client/mod.rs"
---

`PrinterClient::poll_telemetry()` returns `TelemetryEvent` (discriminated enum), not raw `MqttMessage`. Use `poll_raw()` or `MqttClient::poll_telemetry(&timer)` for raw access. The message buffer lives on `MqttClient` — command-response methods (`get_version()`, `get_k_profiles()`, `await_ack()`) wait through `poll_until()`, which stashes non-matching messages there, and `poll_telemetry()` drains them first. **The cache is updated in wire order, not delivery order, wherever a claimed reply sets values that telemetry or another reply also sets** (`print_option`, `project_file`): `apply_claimed_reply` applies the older buffered messages first and marks them `cached`, so delivering them later only produces their events (#865). A new command whose reply writes such a value joins the `ordered` match there. Each of the query methods (`get_version()`, `get_k_profiles()`, `get_auto_nozzle_mapping()`, `refill_*`) has a non-blocking `request_*` form that returns the `CommandHandle`; its reply arrives as `TelemetryEvent::Command` (or `Unknown` for another client's) and is decoded with the reply type's `from_reply` (`VersionInfo`, `ExtrusionCaliGetResponse`, `AutoNozzleMappingReply`, `RefillReply`), not from the event's `CommandOutcome`.
