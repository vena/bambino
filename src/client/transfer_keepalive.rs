//! Keeps the MQTT session alive while a file transfer holds the task.
//!
//! `PrinterClient`'s file calls take `&mut self` and run to completion, so no MQTT read happens
//! while one runs, and the keep-alive PINGREQ is only ever sent from inside a read. The broker
//! drops a client after about 45 s of outbound silence (#716). The transfer loops in
//! [`FtpsClient`](crate::ftps::FtpsClient) and [`FileTunnelClient`](crate::file_tunnel::FileTunnelClient)
//! therefore call a [`TransferHook`] between chunks, and `PrinterClient::upload_file` and
//! `download_file` pass one that services the session. See `.claude/rules/transfer-keepalive.md`.

use crate::io::{AsyncIo, TimerProvider};
use crate::mqtt::MqttClient;
use crate::mqtt::client::TRANSFER_SERVICE_INTERVAL_MS;

/// Work a transfer loop does between two chunks, off the transfer's own wire.
///
/// Infallible by design: a failure here must never fail the transfer, so an implementation logs
/// it and stops doing the work.
#[allow(async_fn_in_trait)]
pub(crate) trait TransferHook {
    /// Runs between two chunks of a transfer.
    async fn between_chunks(&mut self);
}

/// The hook of a transfer that has no session to keep alive.
pub(crate) struct NoHook;

impl TransferHook for NoHook {
    async fn between_chunks(&mut self) {}
}

/// Sends the MQTT keep-alive and buffers inbound frames between a transfer's chunks.
///
/// Holds the session by a disjoint borrow of `PrinterClient::mqtt`, so the transfer's own client
/// can be borrowed at the same time. With no session it does nothing and never dials.
pub(crate) struct MqttService<'a, IO: AsyncIo, T: TimerProvider> {
    mqtt: Option<&'a mut MqttClient<IO>>,
    timer: &'a T,
    /// When the frames were last read, on `timer`'s clock; `None` before the first read.
    last_drain_ms: Option<u64>,
}

impl<'a, IO: AsyncIo, T: TimerProvider> MqttService<'a, IO, T> {
    /// A hook over `mqtt` (`None` for no session), timed by `timer`.
    pub(crate) fn new(mqtt: Option<&'a mut MqttClient<IO>>, timer: &'a T) -> Self {
        Self {
            mqtt,
            timer,
            last_drain_ms: None,
        }
    }
}

impl<IO: AsyncIo, T: TimerProvider> TransferHook for MqttService<'_, IO, T> {
    /// Pings when a ping is due (every call, since it only writes when due), and reads the
    /// frames already waiting at most once per [`TRANSFER_SERVICE_INTERVAL_MS`].
    ///
    /// An error is logged and ends the servicing for the rest of the transfer. The session is
    /// then redialed by the next command that needs it (`ensure_mqtt()` replaces a poisoned
    /// one), and a transfer that was only slowed by the failed servicing completes.
    async fn between_chunks(&mut self) {
        // Without a real clock the read could block forever and no ping is ever due.
        if !self.timer.has_real_clock() {
            return;
        }
        let Some(mqtt) = self.mqtt.as_mut() else {
            return;
        };
        let now = self.timer.now_millis();
        let drain = self
            .last_drain_ms
            .is_none_or(|last| now.saturating_sub(last) >= TRANSFER_SERVICE_INTERVAL_MS);
        if drain {
            self.last_drain_ms = Some(now);
        }
        let result = match mqtt.send_keepalive_if_due(self.timer).await {
            Ok(()) if drain => mqtt.drain_available(self.timer).await,
            other => other,
        };
        if let Err(e) = result {
            log::warn!(
                "MQTT servicing during a file transfer failed ({e}); not servicing it again \
                 for this transfer"
            );
            self.mqtt = None;
        }
    }
}
