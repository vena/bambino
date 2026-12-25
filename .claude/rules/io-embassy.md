---
paths:
  - "src/io/embassy.rs"
  - "tests/embassy_socket_teardown_test.rs"
  - "tests/embassy_tls_version_test.rs"
  - "embassy-hw-probe/**"
---

# Embassy backend (`src/io/embassy.rs`)

Shared `src/io` notes are in `src/io/CLAUDE.md`.

- **Embassy's TLS backend is `mbedtls-rs`**, giving real TLS 1.2+1.3 and hardware crypto. `EmbassyTlsConnector<'a>` holds a `TlsReference<'a>` into one process-wide `Tls`, because MbedTLS permits only one instance. `negotiated_version()` returning `None` means "handshake not complete or session closed", not "can't tell": `mbedtls-rs` gates the accessor on its own `connected` flag, because MbedTLS seeds the underlying field with the *configured maximum*. `connect()` sets only `min_version`, deliberately not `max_version`: no affected model is known to offer 1.3, and #196 (closed) left the right scope for such a knob undecided. Against a peer that insists on 1.3, the FTPS `allow_unverified_tls_1_2` bypass (`src/ftps/CLAUDE.md`) is the only way through. Hardware results: #292.
- **Every embassy dial goes through `EmbassySocketPool`, which never removes a socket, because embassy-net can't otherwise close a connection with a FIN.** embassy-net 0.9.1's `TcpSocket::drop` removes the socket from the stack before the queued FIN is sent, and its `TcpClient` drops sockets exactly that way. The pool's states (`Closed`/`TimeWait` as the only free states, draining, the RST only after `DRAIN_BOUND_MS`, the pool task) are explained in commit `1aaf503`. `tests/embassy_socket_teardown_test.rs` guards the FIN on the host, but only `embassy-hw-probe` shows how the printer reacts. Re-run it after any embassy-net or smoltcp change (see the warning above `embassy-net` in `Cargo.toml`, and the probe's README).
- **`abort_on_drop` is the pool's one RST-first path** (#629). A marked `EmbassyTcpStream` goes back as `SlotUsage::Aborting`: `abort()` in `Drop`, then the settle pass flushes the RST (bounded by `RST_FLUSH_BOUND_MS`) before the socket is leased again, as embassy-net's `TcpSocket::abort` asks. No drain, because draining is exactly what pulls the rest of a file the printer keeps sending after a FIN. `tests/embassy_socket_teardown_test.rs` checks the RST and the immediate reuse on the host.
- **Teardown calls `TlsConnector::close` and then drops the stream** (#293; the rule for every backend is `.claude/rules/tls-session-teardown.md`). On embassy a session sends close_notify only on `close` and frees its memory only on drop. As a result, `mbedtls-rs`'s "Session dropped without being closed properly" warning fires only for a stream dropped without `close`, which keeps it useful as a signal. It is expected for a poisoned session, which is dropped without `close` on purpose. One such case is not a fault: after `Ftps::download_prefix` or `download_file_each` stops early, the printer has closed the control connection, so the poisoned client's `disconnect` drops that session without `close` (#629). Session memory and the two-sessions-not-three limit on a C6 are in the `mbedtls-rs` comment in the root `Cargo.toml`.
