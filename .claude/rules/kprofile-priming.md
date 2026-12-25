---
paths:
  - "src/diagnostics/kprofile.rs"
  - "src/client/ams.rs"
---

K-profile priming quirk (see doc comment on `ExtrusionCaliGetRequest` in `kprofile.rs` for why): `PrinterClient::get_k_profiles()` and `request_k_profiles()` auto-prime (the prime is published with no echo key and no handle, so its lost answer can't arm write-zombie detection, #718); opt out via `set_k_profile_primed(true)`. The opt-out is a caller setting (`ClientConfig::k_profile_caller_primes`) that survives reconnects; `MqttState::k_profile_primed` only records that this connection was primed, and `begin_connection()` resets it.
