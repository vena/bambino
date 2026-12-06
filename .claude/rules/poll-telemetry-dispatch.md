---
paths:
  - "src/client/telemetry.rs"
  - "src/mqtt/client/mod.rs"
---

`PrinterClient::poll_telemetry()` returns `TelemetryEvent` (discriminated enum), not raw `MqttMessage`. Use `poll_raw()` or `MqttClient::poll_telemetry(&timer)` for raw access. The message buffer lives on `MqttClient` — command-response methods (`get_version()`, `get_k_profiles()`, `await_ack()`) wait through `poll_until()`, which stashes non-matching messages there, and `poll_telemetry()` drains them first. Each of the query methods (`get_version()`, `get_k_profiles()`, `get_auto_nozzle_mapping()`, `refill_*`) has a non-blocking `request_*` form that returns the `CommandHandle`; its reply arrives as `TelemetryEvent::Command` (or `Unknown` for another client's) and is decoded with the reply type's `from_reply` (`VersionInfo`, `ExtrusionCaliGetResponse`, `AutoNozzleMappingReply`, `RefillReply`), not from the event's `CommandOutcome`.
