//! `PrinterClient`'s FTPS session, and [`FtpsView`].

use core::marker::PhantomData;

use crate::error::Error;
use crate::ftps::{Ftps, FtpsClient};
use crate::io::{AsyncIo, RawStreamFactory, TimerProvider, TlsConnector};

use super::{ClientConfig, PrinterClient};

/// `PrinterClient`'s FTPS session, borrowed apart from its other channels.
///
/// Holds the FTPS slot, the FTPS connector and data-channel factory, the read-only settings and
/// the timer. It borrows nothing else, so it can run beside another channel of the same client,
/// for example a transfer while [`MqttView::poll_telemetry`](super::MqttView::poll_telemetry)
/// reads and a stop stays one `select!` branch away; get one with [`PrinterClient::channels`].
/// `PrinterClient`'s FTPS connect and disconnect run through it.
///
/// [`ftps()`](Self::ftps) hands out the [`Ftps`] operations, as [`PrinterClient::ftps`] does,
/// rather than the view repeating each one: the session poisons itself after a failure that may
/// have left it unusable, or an operation dropped part-way (a losing `select!` branch), and the
/// next `ftps()` redials it. The listings that rebuild a file's
/// year or overlay the tunnel's times, [`PrinterClient::list_folder`] and its kin, stay on
/// `PrinterClient`, since they read the printer clock or the tunnel.
pub struct FtpsView<'a, FtpsRawIO, FtpsTls, FtpsFactory, Timer>
where
    FtpsRawIO: AsyncIo,
    FtpsTls: TlsConnector<FtpsRawIO>,
    FtpsFactory: RawStreamFactory<FtpsRawIO>,
    Timer: TimerProvider,
{
    pub(crate) client: &'a mut Option<FtpsClient<FtpsTls::Stream>>,
    pub(crate) connector: &'a Option<(FtpsTls, FtpsFactory)>,
    pub(crate) config: &'a ClientConfig,
    pub(crate) timer: &'a Timer,
    pub(crate) _raw_io: PhantomData<FtpsRawIO>,
}

impl<FtpsRawIO, FtpsTls, FtpsFactory, Timer> FtpsView<'_, FtpsRawIO, FtpsTls, FtpsFactory, Timer>
where
    FtpsRawIO: AsyncIo,
    FtpsTls: TlsConnector<FtpsRawIO>,
    FtpsFactory: RawStreamFactory<FtpsRawIO>,
    Timer: TimerProvider,
{
    /// Same as [`PrinterClient::connect_ftps`].
    pub async fn connect(&mut self) -> Result<(), Error> {
        self.ensure_ftps().await
    }

    /// Same as [`PrinterClient::is_ftps_connected`].
    pub fn is_connected(&self) -> bool {
        self.client
            .as_ref()
            .is_some_and(|client| !client.is_poisoned())
    }

    /// Same as [`PrinterClient::disconnect_ftps`].
    pub async fn disconnect(&mut self) {
        if let Some(session) = self.client.take() {
            // A session implies its connector; without one there is nothing to close through,
            // and the session is dropped.
            if let Some((tls, _)) = self.connector {
                session
                    .disconnect::<FtpsRawIO, FtpsTls, Timer>(tls, self.timer)
                    .await;
            }
        }
    }

    /// Same as [`PrinterClient::ftps`]: the FTPS operations, connecting first if needed.
    ///
    /// The handle borrows this view for one use. A session poisoned by a transport failure or a
    /// dropped operation is disconnected and redialed here rather than handed back.
    pub async fn ftps(
        &mut self,
    ) -> Result<Ftps<'_, FtpsRawIO, FtpsTls, FtpsFactory, Timer>, Error> {
        self.ensure_ftps().await?;
        Ok(ftps_handle(&mut *self.client, self.connector, self.timer))
    }
}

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
    /// Borrows the FTPS session and its connector as an [`FtpsView`].
    pub(crate) fn ftps_view(&mut self) -> FtpsView<'_, FtpsRawIO, FtpsTls, FtpsFactory, Timer> {
        FtpsView {
            client: &mut self.ftps,
            connector: &self.ftps_config,
            config: &self.core.config,
            timer: &self.timer,
            _raw_io: PhantomData,
        }
    }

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
    /// [`.attach_ftps()`](Self::attach_ftps). A session poisoned by a transport failure or a
    /// dropped operation is disconnected and redialed here rather than handed back. The handle
    /// borrows this client for one use; its FTPS dials, handshakes, reads and writes are bounded
    /// by the client's timer ([`with_timer()`](Self::with_timer)).
    ///
    /// The handle borrows the whole client, so nothing else on it runs meanwhile. To read
    /// telemetry or send a stop while a transfer runs, use the views from
    /// [`channels()`](Self::channels).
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
        self.ftps_view().disconnect().await;
    }
}
