---
paths:
  - "src/diagnostics/kprofile.rs"
  - "src/client/ams.rs"
---

K-profile priming quirk (see doc comment on `ExtrusionCaliGetRequest` in `kprofile.rs` for why): `PrinterClient::get_k_profiles()` and `request_k_profiles()` auto-prime (the prime is published with no echo key and no handle, so its lost answer can't arm write-zombie detection, #718); opt out via `set_k_profile_primed(true)`. The opt-out is a caller setting (`ClientConfig::k_profile_caller_primes`) that survives reconnects; `MqttState::k_profile_primed` only records that this connection was primed, and `begin_connection()` resets it.

The Developer Mode test at connect (`MqttView::test_developer_mode`) sends this query on P1 and A1 printers. It primes and marks the connection primed the same way, so a later `get_k_profiles()` doesn't prime again. With the opt-out set it sends no prime, only the one query, which firmware may ignore; the mode then stays unknown.

`ExtrusionCaliGetResponse::from_reply` returns an error only for a signing refusal. `result: "fail"` without one is a P1S's answer when no profiles are stored, so it stays an empty table.
