//! Pending-message buffer management for `MqttClient`.

#[cfg(not(feature = "std"))]
use alloc::collections::VecDeque;
#[cfg(feature = "std")]
use std::collections::VecDeque;

use super::{MqttClient, MqttMessage};
use crate::io::AsyncIo;

/// Upper bound on the combined topic+payload size of all buffered `pending_messages`, on a full host.
///
/// Generous for a handful of telemetry updates. Once exceeded, `push_pending()` evicts from the
/// front (oldest first) until the new message fits, logging a `log::warn!` for each eviction.
#[cfg(all(feature = "std", not(feature = "esp-idf")))]
pub(crate) const MQTT_PENDING_BUFFER_MAX_BYTES: usize = 2_097_152; // 2 MiB

/// Upper bound on buffered `pending_messages` on a memory-constrained target.
///
/// Moved in step with `MQTT_MAX_PAYLOAD_BYTES` (frame.rs), not scaled independently: the
/// assertion below requires one worst-case message to fit under this cap, so scaling the
/// payload bound without this one would leave a 2 MiB reserve on a heap measured in KB, and
/// scaling this one without that would fail to compile. Same target predicate as there, so the
/// two always move together.
#[cfg(any(not(feature = "std"), feature = "esp-idf"))]
pub(crate) const MQTT_PENDING_BUFFER_MAX_BYTES: usize = 262_144; // 256 KiB

// `push_pending`'s eviction loop stops once the buffer is empty (see its `while`
// guard below) and unconditionally pushes the incoming message regardless of whether it fit
// — so a single message whose own size exceeds the cap slips through unenforced. That's
// currently unreachable only by convention: `MQTT_MAX_PAYLOAD_BYTES` (frame.rs) plus the
// worst-case MQTT topic length (`u16::MAX`, the wire format's topic-length field width) must
// stay under this cap, and nothing linked the two constants together until this assertion.
const _: () = assert!(
    super::frame::MQTT_MAX_PAYLOAD_BYTES + u16::MAX as usize <= MQTT_PENDING_BUFFER_MAX_BYTES,
    "a single MQTT message's worst-case size (MQTT_MAX_PAYLOAD_BYTES + max topic length) must \
     fit under MQTT_PENDING_BUFFER_MAX_BYTES, or push_pending's eviction loop can never evict \
     enough to bring the buffer back under the cap"
);

/// One message waiting in the pending buffer.
pub(crate) struct PendingMessage {
    pub(crate) message: MqttMessage,
    /// Whether the owning client's telemetry cache already reflects this message.
    ///
    /// Set when an inline wait claims a newer reply and applies the older messages first, so
    /// delivering this one later must not apply it again over the reply.
    pub(crate) cached: bool,
}

/// A message an inline wait claimed, and where it stood among the buffered ones.
pub(crate) struct Claimed<T> {
    /// What the matcher made of the message.
    pub(crate) value: T,
    /// How many messages at the front of the pending buffer arrived before it.
    pub(crate) older: usize,
    /// The claimed message's own [`PendingMessage::cached`].
    pub(crate) cached: bool,
}

impl<IO: AsyncIo> MqttClient<IO> {
    /// Combined topic+payload byte size accounted for a single buffered message.
    /// Shared by `push_pending()` (accounting on insert/evict) and `poll_telemetry()`
    /// (accounting on drain) so both stay in sync with `pending_bytes`.
    pub(crate) fn message_size(msg: &MqttMessage) -> usize {
        msg.topic.len() + msg.payload.len()
    }

    /// Stashes a message back into the pending buffer for later retrieval.
    ///
    /// Used by `PrinterClient::poll_until()` to buffer non-matching messages
    /// during request-response round-trips.
    ///
    /// **Bounded growth:** if adding `msg` would push the buffer's total tracked size
    /// (`pending_bytes`) past `MQTT_PENDING_BUFFER_MAX_BYTES`, the oldest buffered
    /// messages are evicted from the front (FIFO) until it fits, each eviction logged
    /// via `log::warn!`. Without this, a caller that keeps issuing request-response
    /// calls whose responses never arrive (firmware bug, wrong echoed sequence_id, or a
    /// malicious/compromised device on the LAN) could grow this buffer unboundedly —
    /// unacceptable on the ESP-IDF/Embassy targets this crate supports, where RAM is
    /// measured in KB.
    pub(crate) fn push_pending(&mut self, msg: MqttMessage) {
        let incoming_size = Self::message_size(&msg);

        while !self.pending_messages.is_empty()
            && self.pending_bytes + incoming_size > MQTT_PENDING_BUFFER_MAX_BYTES
        {
            if let Some(PendingMessage {
                message: evicted, ..
            }) = self.pending_messages.pop_front()
            {
                let evicted_size = Self::message_size(&evicted);
                self.pending_bytes = self.pending_bytes.saturating_sub(evicted_size);
                log::warn!(
                    "Pending MQTT message buffer exceeded {} bytes; evicting oldest buffered message (topic: '{}', {} bytes)",
                    MQTT_PENDING_BUFFER_MAX_BYTES,
                    evicted.topic,
                    evicted_size
                );
            }
        }

        self.pending_bytes += incoming_size;
        self.pending_messages.push_back(PendingMessage {
            message: msg,
            cached: false,
        });
    }

    /// Scans the pending buffer (FIFO order) for the first message `matcher` accepts, removing and returning it.
    /// Non-matching messages are left in the buffer in their original relative order.
    ///
    /// Used by `PrinterClient::poll_until()` to check previously-buffered messages
    /// (stashed by an earlier, unrelated `poll_until()` call) for a match before falling
    /// through to reading new packets off the wire.
    pub(crate) fn take_pending_matching<F, T>(&mut self, mut matcher: F) -> Option<Claimed<T>>
    where
        F: FnMut(&MqttMessage) -> Option<T>,
    {
        self.settle_parked();
        // Scanned in place: rebuilding the deque allocated and moved every buffered message on
        // each call, even when nothing matched. `VecDeque::remove` keeps the rest in order.
        let (index, value) = self
            .pending_messages
            .iter()
            .enumerate()
            .find_map(|(i, entry)| matcher(&entry.message).map(|r| (i, r)))?;
        let entry = self.pending_messages.remove(index)?;
        self.pending_bytes = self
            .pending_bytes
            .saturating_sub(Self::message_size(&entry.message));
        Some(Claimed {
            value,
            older: index,
            cached: entry.cached,
        })
    }

    /// Moves a message left in the `parked` slot by a cancelled PUBACK write to the back of the buffer.
    ///
    /// The parked message was read after everything already buffered and before anything read
    /// since, so the back is its place in delivery order (#735). Every entry point that reads
    /// the buffer or the wire calls this first.
    pub(crate) fn settle_parked(&mut self) {
        if let Some(message) = self.parked.take() {
            self.push_pending(message);
        }
    }

    /// Pops the oldest buffered message, keeping `pending_bytes` in sync.
    pub(crate) fn take_pending(&mut self) -> Option<PendingMessage> {
        self.settle_parked();
        let entry = self.pending_messages.pop_front()?;
        self.pending_bytes = self
            .pending_bytes
            .saturating_sub(Self::message_size(&entry.message));
        Some(entry)
    }

    /// Whether a message is waiting to be taken, a parked one included.
    pub(crate) fn has_pending(&self) -> bool {
        self.parked.is_some() || !self.pending_messages.is_empty()
    }

    /// Returns how many messages the buffer holds.
    pub(crate) fn pending_len(&self) -> usize {
        self.pending_messages.len()
    }

    /// The buffered messages, oldest first, for a caller that marks them [`cached`](PendingMessage::cached).
    ///
    /// Adding or removing a message through this would leave `pending_bytes` wrong.
    pub(crate) fn pending_messages_mut(&mut self) -> &mut VecDeque<PendingMessage> {
        &mut self.pending_messages
    }
}

#[cfg(test)]
mod tests {
    // Not tokio-gated: these are pure buffer logic, so they also run under `make
    // test-embassy-host`, which is the only gate that checks the embedded
    // `MQTT_PENDING_BUFFER_MAX_BYTES`.
    mod buffer_tests {
        use super::super::*;
        use crate::test_support::MockIo;

        /// Builds a `MqttClient` without going through `connect()`'s handshake — the stream is never touched by the pending-buffer tests below.
        fn test_client() -> MqttClient<MockIo> {
            MqttClient::with_stream(MockIo::empty(), "test")
        }

        /// Regression test: a caller that keeps issuing request-response calls whose responses never arrive (firmware bug, wrong echoed sequence_id, or a malicious/compromised device on the LAN) must not be able to grow `pending_messages` without bound — unacceptable on ESP-IDF/Embassy targets where RAM is measured in KB.
        /// Pushes 320 never-matching messages (well past a generous margin) and asserts the buffer stays
        /// within `MQTT_PENDING_BUFFER_MAX_BYTES` with the oldest entries evicted first (FIFO).
        #[test]
        fn test_push_pending_evicts_oldest_beyond_max_bytes() {
            let mut client = test_client();

            // ~8 KiB payload per message; 320 messages ≈ 2.5 MiB, past both the host (2 MiB) and
            // the embedded cap.
            let payload_size = 8 * 1024;
            let total_messages = 320;
            for i in 0..total_messages {
                client.push_pending(MqttMessage {
                    topic: format!("device/test/report/{}", i),
                    payload: vec![0u8; payload_size],
                });
            }

            assert!(
                client.pending_bytes <= MQTT_PENDING_BUFFER_MAX_BYTES,
                "pending_bytes ({}) exceeded cap ({})",
                client.pending_bytes,
                MQTT_PENDING_BUFFER_MAX_BYTES
            );
            assert!(
                client.pending_messages.len() < total_messages,
                "expected eviction to have dropped some of the {} pushed messages, {} remain",
                total_messages,
                client.pending_messages.len()
            );

            // FIFO eviction: the newest message must have survived...
            let newest = client
                .pending_messages
                .back()
                .expect("buffer should not be empty");
            assert_eq!(
                newest.message.topic,
                format!("device/test/report/{}", total_messages - 1)
            );

            // ...and the very first pushed message must have been evicted.
            assert!(
                !client
                    .pending_messages
                    .iter()
                    .any(|m| m.message.topic == "device/test/report/0"),
                "oldest message should have been evicted first"
            );
        }

        /// Regression test for the `poll_until` integration: `take_pending_matching` must find and remove exactly the matching message, leaving the rest in their original relative order, and must keep `pending_bytes` accounting in sync with the removal.
        #[test]
        fn test_take_pending_matching_removes_only_the_match() {
            let mut client = test_client();

            client.push_pending(MqttMessage {
                topic: "a".to_string(),
                payload: vec![1],
            });
            client.push_pending(MqttMessage {
                topic: "b".to_string(),
                payload: vec![2, 2],
            });
            client.push_pending(MqttMessage {
                topic: "c".to_string(),
                payload: vec![3],
            });
            let bytes_before = client.pending_bytes;

            let found = client
                .take_pending_matching(|m| {
                    if m.topic == "b" {
                        Some(m.payload.clone())
                    } else {
                        None
                    }
                })
                .expect("the buffered match");

            assert_eq!(found.value, vec![2, 2]);
            assert_eq!(found.older, 1, "only \"a\" arrived before it");
            let topics: Vec<&str> = client
                .pending_messages
                .iter()
                .map(|m| m.message.topic.as_str())
                .collect();
            assert_eq!(
                topics,
                vec!["a", "c"],
                "non-matching messages must survive in order"
            );
            // Removed message was topic "b" (1 byte) + payload [2, 2] (2 bytes) = 3 bytes.
            assert_eq!(
                client.pending_bytes,
                bytes_before - 3,
                "pending_bytes must shrink by exactly the removed message's size"
            );
        }

        /// `take_pending_matching` must return `None` and leave the buffer untouched when nothing matches.
        #[test]
        fn test_take_pending_matching_returns_none_when_no_match() {
            let mut client = test_client();
            client.push_pending(MqttMessage {
                topic: "a".to_string(),
                payload: vec![1],
            });
            let bytes_before = client.pending_bytes;

            let found = client.take_pending_matching(|_| None::<()>);

            assert!(found.is_none());
            assert_eq!(client.pending_messages.len(), 1);
            assert_eq!(client.pending_bytes, bytes_before);
        }
    }
}
