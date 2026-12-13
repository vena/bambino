//! `PrinterClient`'s port-6000 file tunnel session [REF-FILESVC], and [`FileTunnelView`].

use core::marker::PhantomData;

#[cfg(not(feature = "std"))]
use alloc::string::String;
#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

use crate::error::Error;
use crate::file_tunnel::{FileKind, FileTunnel, FileTunnelClient, TunnelFile};
use crate::io::{AsyncIo, RawStreamFactory, TimerProvider, TlsConnector};
use crate::quirks::Support;

use super::{ClientConfig, PrinterClient, TunnelState};

/// `PrinterClient`'s port-6000 file tunnel, borrowed apart from its other channels.
///
/// Holds the tunnel slot, the state the tunnel writes, the read-only settings, the port-6000
/// connector and the timer. It borrows nothing else, so it can run beside another channel of
/// the same client; get one with [`PrinterClient::channels`]. `PrinterClient`'s tunnel methods
/// run through it.
///
/// **The gate is checked when the view is made.**
/// [`Capabilities::file_tunnel_support`](super::Capabilities::file_tunnel_support) is copied in
/// then, because the view never reads the telemetry cache. A printer that reports `fun` bit 31
/// clear while the view is alive is still dialed by it; before the first report the client
/// dials anyway, as [`PrinterClient::file_tunnel`] documents.
///
/// Each operation connects first if needed and closes the session after an error that may have
/// left it unusable, as `PrinterClient`'s tunnel methods do: a refusal the printer sent in full
/// ([`Error::TunnelReply`]) and [`Error::Cancelled`] keep it.
pub struct FileTunnelView<'a, CameraRawIO, CameraTls, CameraFactory, Timer>
where
    CameraRawIO: AsyncIo,
    CameraTls: TlsConnector<CameraRawIO>,
    CameraFactory: RawStreamFactory<CameraRawIO>,
    Timer: TimerProvider,
{
    pub(crate) client: &'a mut Option<FileTunnelClient<CameraTls::Stream>>,
    pub(crate) state: &'a mut TunnelState,
    pub(crate) config: &'a ClientConfig,
    pub(crate) connector: &'a Option<(CameraTls, CameraFactory)>,
    pub(crate) timer: &'a Timer,
    /// `Capabilities::file_tunnel_support`, copied when the view was made.
    pub(crate) support: Support,
    pub(crate) _raw_io: PhantomData<CameraRawIO>,
}

impl<CameraRawIO, CameraTls, CameraFactory, Timer>
    FileTunnelView<'_, CameraRawIO, CameraTls, CameraFactory, Timer>
where
    CameraRawIO: AsyncIo,
    CameraTls: TlsConnector<CameraRawIO>,
    CameraFactory: RawStreamFactory<CameraRawIO>,
    Timer: TimerProvider,
{
    /// Same as [`PrinterClient::connect_file_tunnel`].
    pub async fn connect(&mut self) -> Result<(), Error> {
        self.ensure_file_tunnel().await
    }

    /// Same as [`PrinterClient::is_file_tunnel_connected`].
    pub fn is_connected(&self) -> bool {
        self.client
            .as_ref()
            .is_some_and(|client| !client.is_poisoned())
    }

    /// Same as [`PrinterClient::disconnect_file_tunnel`].
    pub async fn disconnect(&mut self) {
        let Some(client) = self.client.take() else {
            return;
        };
        match self.connector.as_ref() {
            Some((tls, _)) => client.disconnect(tls, self.timer).await,
            None => drop(client),
        }
    }

    /// Reads the printer's storage list; see [`FileTunnelClient::media_ability`].
    pub async fn media_ability(&mut self) -> Result<Vec<String>, Error> {
        let result = match self.tunnel().await {
            Ok(mut tunnel) => tunnel.media_ability().await,
            Err(e) => Err(e),
        };
        self.settle(&result).await;
        result
    }

    /// Lists one kind of file in one storage; see [`FileTunnelClient::list_files`].
    pub async fn list_files(
        &mut self,
        kind: FileKind,
        storage: Option<&str>,
    ) -> Result<Vec<TunnelFile>, Error> {
        let result = match self.tunnel().await {
            Ok(mut tunnel) => tunnel.list_files(kind, storage).await,
            Err(e) => Err(e),
        };
        self.settle(&result).await;
        result
    }

    /// Downloads a listed file, passing each read to `sink`; see [`FileTunnelClient::download`].
    pub async fn download(
        &mut self,
        file: &TunnelFile,
        sink: impl FnMut(&[u8]) -> Result<(), Error>,
    ) -> Result<u64, Error> {
        let result = match self.tunnel().await {
            Ok(mut tunnel) => tunnel.download(file, sink).await,
            Err(e) => Err(e),
        };
        self.settle(&result).await;
        result
    }

    /// Deletes a listed file; see [`FileTunnelClient::delete_file`].
    pub async fn delete_file(&mut self, file: &TunnelFile) -> Result<(), Error> {
        let result = match self.tunnel().await {
            Ok(mut tunnel) => tunnel.delete_file(file).await,
            Err(e) => Err(e),
        };
        self.settle(&result).await;
        result
    }

    /// Connects if needed and returns the session paired with the timer.
    async fn tunnel(&mut self) -> Result<FileTunnel<'_, CameraTls::Stream, Timer>, Error> {
        self.ensure_file_tunnel().await?;
        Ok(FileTunnel {
            client: self
                .client
                .as_mut()
                .expect("ensure_file_tunnel() just connected the file tunnel"),
            timer: self.timer,
        })
    }

    /// Closes the file tunnel session when `result` is an error that may have left it unusable.
    ///
    /// A [`Error::TunnelReply`] is a refusal the printer sent in full and leaves the session
    /// working, also as an [`Error::UploadIncomplete`]'s cause. An [`Error::Cancelled`] is the
    /// caller's stop, which the tunnel client turned into a `TASK_CANCEL` and poisoned itself
    /// only if that couldn't be sent (`ensure_file_tunnel` redials a poisoned one). Any other
    /// error is taken as poisoned, and the next tunnel call redials.
    pub(crate) async fn settle<R>(&mut self, result: &Result<R, Error>) {
        if let Err(e) = result
            && !matches!(
                e.upload_cause(),
                Error::TunnelReply { .. } | Error::Cancelled
            )
        {
            self.disconnect().await;
        }
    }
}

impl<
    MqttRawIO,
    MqttTls,
    MqttFactory,
    Timer,
    FtpsRawIO,
    FtpsTls,
    FtpsFactory,
    FtpsTimer,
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
        FtpsTimer,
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
    FtpsTimer: TimerProvider,
    CameraRawIO: AsyncIo,
    CameraTls: TlsConnector<CameraRawIO>,
    CameraFactory: RawStreamFactory<CameraRawIO>,
{
    /// Borrows the file tunnel and its state as a [`FileTunnelView`], copying the tunnel gate.
    pub(crate) fn file_tunnel_view(
        &mut self,
    ) -> FileTunnelView<'_, CameraRawIO, CameraTls, CameraFactory, Timer> {
        let support = self.capabilities().file_tunnel_support();
        FileTunnelView {
            client: &mut self.file_tunnel,
            state: &mut self.core.tunnel,
            config: &self.core.config,
            connector: &self.camera_config,
            timer: &self.timer,
            support,
            _raw_io: PhantomData,
        }
    }

    /// Returns the port-6000 file tunnel, connecting first if needed.
    ///
    /// Requires [`.with_file_tunnel()`](Self::with_file_tunnel). Refuses with
    /// [`Error::ModelMismatch`] without dialing when the printer doesn't serve the tunnel (see
    /// [`Capabilities::file_tunnel_support`](super::Capabilities::file_tunnel_support)): every
    /// chamber-image model, and any printer that reported `fun` bit 31 clear. A printer assumed to
    /// serve it that fails the handshake returns that error, which is the signal to use FTPS.
    ///
    /// The returned handle borrows this client and bounds every call with its timer; chain
    /// [`.with_timer()`](Self::with_timer), or a printer that ignores the login is only detected
    /// when it closes the connection after 60 s. The session stays open after the call; close it
    /// with [`disconnect_file_tunnel()`](Self::disconnect_file_tunnel) when done, since each live
    /// TLS session costs memory on embedded targets.
    ///
    /// The handle borrows the whole client, so nothing else on it runs meanwhile. To use the
    /// tunnel beside MQTT, for example to read the storage list while the MQTT session connects,
    /// use the views from [`channels()`](Self::channels).
    pub async fn file_tunnel(&mut self) -> Result<FileTunnel<'_, CameraTls::Stream, Timer>, Error> {
        self.ensure_file_tunnel().await?;
        Ok(FileTunnel {
            client: self
                .file_tunnel
                .as_mut()
                .expect("ensure_file_tunnel() just connected the file tunnel"),
            timer: &self.timer,
        })
    }

    /// Eagerly establishes the file tunnel session.
    ///
    /// Idempotent: returns `Ok(())` if already connected. Not part of
    /// [`connect_all()`](Self::connect_all), which already opens three TLS sessions.
    pub async fn connect_file_tunnel(&mut self) -> Result<(), Error> {
        self.ensure_file_tunnel().await
    }

    /// Returns whether a usable file tunnel session is open (a poisoned one is not).
    pub fn is_file_tunnel_connected(&self) -> bool {
        self.file_tunnel
            .as_ref()
            .is_some_and(|client| !client.is_poisoned())
    }

    /// Closes and drops the file tunnel session, if one is open.
    ///
    /// Sends `close_notify` through the configured connector, then drops the stream, which is what
    /// frees its memory (`.claude/rules/tls-session-teardown.md`); a poisoned session is dropped
    /// without the close. Idempotent, and the next file tunnel call redials.
    pub async fn disconnect_file_tunnel(&mut self) {
        self.file_tunnel_view().disconnect().await;
    }
}
