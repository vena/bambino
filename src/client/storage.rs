use crate::error::Error;
use crate::ftps::{Ftps, FtpsClient};
use crate::io::{AsyncIo, RawStreamFactory, TimerProvider, TlsConnector};

use super::PrinterClient;

/// Builds the FTPS handle from the session, its config and the timer, which are passed as fields so a caller can borrow `self.mqtt` beside it.
///
/// Only called after `ensure_ftps()` succeeded, which leaves both present: a session implies
/// its config (see `PrinterClient::ftps`).
pub(super) fn ftps_handle<'a, RawIO, Tls, Factory, T>(
    session: &'a mut Option<FtpsClient<Tls::Stream>>,
    config: &'a Option<(Tls, Factory)>,
    timer: &'a T,
) -> Ftps<'a, RawIO, Tls, Factory, T>
where
    RawIO: AsyncIo,
    Tls: TlsConnector<RawIO>,
    Factory: RawStreamFactory<RawIO>,
    T: TimerProvider,
{
    let (tls, factory) = config
        .as_ref()
        .expect("ensure_ftps() just verified the FTPS config is present");
    let session = session
        .as_mut()
        .expect("ensure_ftps() just verified the FTPS session is present");
    Ftps::new(session, tls, factory, timer)
}

impl<
    MqttRawIO,
    MqttTls,
    MqttFactory,
    Timer,
    FtpsRawIO,
    FtpsTls,
    FtpsFactory,
    CameraRawIO,
    CameraTls,
    CameraFactory,
>
    PrinterClient<
        MqttRawIO,
        MqttTls,
        MqttFactory,
        Timer,
        FtpsRawIO,
        FtpsTls,
        FtpsFactory,
        CameraRawIO,
        CameraTls,
        CameraFactory,
    >
where
    MqttRawIO: AsyncIo,
    MqttTls: TlsConnector<MqttRawIO>,
    MqttFactory: RawStreamFactory<MqttRawIO>,
    Timer: TimerProvider,
    FtpsRawIO: AsyncIo,
    FtpsTls: TlsConnector<FtpsRawIO>,
    FtpsFactory: RawStreamFactory<FtpsRawIO>,
    CameraRawIO: AsyncIo,
    CameraTls: TlsConnector<CameraRawIO>,
    CameraFactory: RawStreamFactory<CameraRawIO>,
{
    /// Injects a pre-connected FTPS session, with the connector and factory it runs against.
    ///
    /// Use this for test mocks or Embassy where the caller manages the FTPS
    /// connection. For lazy connection, use [`.with_ftps()`](Self::with_ftps). On a
    /// [`from_mqtt()`](Self::from_mqtt) client, whose FTPS type parameters are placeholders,
    /// use [`.with_attached_ftps()`](Self::with_attached_ftps) instead.
    ///
    /// `tls` must be the connector `session` was connected through. It and `factory` replace
    /// any FTPS configuration, and are kept for the session's data channels and its
    /// disconnect. A session already in the slot is disconnected first, as
    /// [`disconnect_ftps()`](Self::disconnect_ftps) does, so its TLS session is closed
    /// rather than dropped mid-stream.
    pub async fn attach_ftps(
        &mut self,
        tls: FtpsTls,
        factory: FtpsFactory,
        session: FtpsClient<FtpsTls::Stream>,
    ) {
        self.disconnect_ftps().await;
        self.ftps_config = Some((tls, factory));
        self.ftps = Some(session);
    }

    /// Returns the FTPS operations, connecting first if needed.
    ///
    /// Requires prior FTPS configuration via [`.with_ftps()`](Self::with_ftps) or
    /// [`.attach_ftps()`](Self::attach_ftps). A session that a transport failure poisoned is
    /// disconnected and redialed here rather than handed back. The handle borrows this client
    /// for one use; FTPS reads and writes are bounded by its timer
    /// ([`with_timer()`](Self::with_timer)).
    pub async fn ftps(
        &mut self,
    ) -> Result<Ftps<'_, FtpsRawIO, FtpsTls, FtpsFactory, Timer>, Error> {
        self.ensure_ftps().await?;
        Ok(ftps_handle(&mut self.ftps, &self.ftps_config, &self.timer))
    }

    /// Disconnects the FTPS session, if one exists, keeping its configuration for a reconnect.
    ///
    /// The session is closed through `ftps_config`'s connector, which stays in place, so the
    /// next [`ftps()`](Self::ftps) or [`connect_ftps()`](Self::connect_ftps) dials a fresh
    /// session, as the camera channel does.
    ///
    /// Idempotent — a no-op if no FTPS session is active. Infallible: a close failure on the way
    /// out is logged and swallowed, since the connection is going away either way.
    pub async fn disconnect_ftps(&mut self) {
        if let Some(session) = self.ftps.take() {
            // `ftps` being `Some` implies `ftps_config` is `Some`; without one there is
            // nothing to close through, and the session is dropped.
            if let Some((tls, _)) = &self.ftps_config {
                session
                    .disconnect::<FtpsRawIO, FtpsTls, Timer>(tls, &self.timer)
                    .await;
            }
        }
    }
}
