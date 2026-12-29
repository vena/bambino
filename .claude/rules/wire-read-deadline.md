---
paths:
  - "src/io/mod.rs"
  - "src/mqtt/client/frame.rs"
  - "src/camera/binary.rs"
  - "src/ftps/protocol.rs"
  - "src/file_tunnel/client.rs"
  - "src/bin/bambino-cli/monitor/**"
---

`poll_wire`/`read_exact_packet` enforce a per-read deadline against a connection that stalls with zero incoming bytes (the connect timeout only covers the dial+connect sequence, not a connection gone silent after). Correctness hinge: on timeout, bytes already read for the in-progress frame must not be lost — `FrameReadState` persists partial-frame progress so a retry resumes mid-frame instead of desyncing the parser. `TimerProvider::has_real_clock()` (`false` for `DummyTimer`) makes this safe: without it, racing every read against `DummyTimer`'s instant-complete `sleep()` would fail every call under the default timer-less `PrinterClient` config.

**The 30 s limit counts waiting since the last packet, across calls** (`MqttClient::silent_wait_ms`, #900). The `SilentWait` drop guard (`src/io/mod.rs`) adds the time each read was blocked, so cancelled reads count, and `handle_packet` resets it. Don't replace it with a "last packet" timestamp: a caller that stopped polling for a minute would then get `TimedOut` on a healthy, quiet link before its ping could be answered. Reporting the error resets the count, so a caller may retry.

**If a read can resume after a cancel, its silence limit must carry over too.** Otherwise a caller that cancels more often than the limit never learns the link is dead. The camera does it like MQTT, with its own `BinaryCameraStream::silent_wait_ms` (#901), but its limit covers a whole frame, so partial data doesn't reset it; any call that returns does. A new resumable read takes a `SilentWait` and a counter.

**Never race a call that may write; shorten its read instead** (#900, #902). `poll_wire` also sends: a due PINGREQ, and a PUBACK per QoS 1 message. Racing it against a timeout can cancel either part-way, which poisons the session. `poll_wire_until(timer, wake_at_ms)` treats the wake time as one more limit in `read_budget_ms`, beside the due ping, and returns `None` when it passes. The `None` never reaches a caller: `MqttView::poll_telemetry` and `poll_telemetry_until` go round again (`event_before_read` returns a command's outcome), and `poll_until` turns it into `Error::Timeout`. The cost: only `MQTT_WRITE_TIMEOUT_SECS` (30 s) cuts off a blocked write, so a wait can end that much late.

**A wait's deadline must limit the blocking read itself, and unrelated traffic must not extend it.** Take it once, when the wait starts, and pass it to every read. A deadline computed inside the loop that skips other frames restarts with each one: a file-tunnel request got up to 64 times its 30 s that way (#903, `FrameDeadline` in `src/file_tunnel/client.rs`).

**`poll_wire`'s own deadline does not bound a wait:** it restarts after every packet, so a link that answers pings and publishes nothing keeps one call going forever. A wait with a timeout therefore passes its deadline down as the wake time (`poll_until`, `poll_telemetry_until`), never checks it only between messages, and leaves the connect out of it, bounded by the connect timeout (#796, #864).

`race`, `Raced`, `SilentWait` and `read_chunk` live in `src/io/mod.rs` (`pub(crate)`) — shared by `mqtt/client` and `camera/binary.rs`. `read_exact_packet`/`FrameReadState` live in `src/mqtt/client/frame.rs` (MQTT-specific). `read_next_frame()` delegates to `read_next_frame_with_timer(&DummyTimer)` — don't give it an independent implementation; both share one `read_state` field. `ftps/protocol.rs` mirrors the same stall-timeout shape for the FTPS data channel, and satisfies the partial-progress half of the hinge with its persistent control-channel `fill_buf` rather than a `FrameReadState`: `read_line_raw` never moves bytes out of `fill_buf` into its per-call `line_buf` until a complete line is buffered, so a deadline firing mid-line leaves the partial line where the next call finds it. Don't reintroduce an eager drain into `line_buf` — the safety would then rest only on `.claude/rules/ftps-poisoning.md`'s never-un-poison convention.

`read_chunk`'s no-deadline branch (`DummyTimer`) maps a `0`-byte read to `SocketError::ConnectionReset`, matching the with-deadline branch — otherwise a legitimate EOF looks identical to "no bytes yet" to callers' fill-loops, which would spin forever instead of erroring.

`select!`-multiplexed consumers get the 30 s `TimedOut` too, since cancelled polls count (before #900 each cancel restarted the limit and only the 60 s check caught a dead link). `bambino-cli`'s `monitor::run` treats it as a warning and keeps polling; `tick_zombie_check`'s independent 60 s counter, run by `PrinterClient::keepalive_tick`, ends its loop.
