//! [`PrinterClient::channels`]: every channel's view at once, for running them side by side.

use core::marker::PhantomData;

use crate::io::{AsyncIo, RawStreamFactory, TimerProvider, TlsConnector};

use super::{FileTunnelView, FtpsView, MqttView, PrinterClient};

/// One view per channel of a [`PrinterClient`], from [`PrinterClient::channels`].
///
/// Each field borrows a different part of the client, so the views can be used at the same time
/// on one task with `join` or `select!`. Take the ones you need; the rest are dropped unused and
/// never touch the network.
pub struct Channels<
    'a,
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
> where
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
    /// The MQTT session: telemetry, command outcomes and print control.
    pub mqtt: MqttView<'a, MqttRawIO, MqttTls, MqttFactory, Timer>,
    /// The port-6000 file tunnel, on printers that serve it.
    pub file_tunnel: FileTunnelView<'a, CameraRawIO, CameraTls, CameraFactory, Timer>,
    /// The FTPS session to the SD card, on printers configured with it.
    pub ftps: FtpsView<'a, FtpsRawIO, FtpsTls, FtpsFactory, Timer>,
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
    /// Splits this client into one view per channel, so the channels can work at the same time.
    ///
    /// Every other method takes `&mut self`, so one channel's work waits for another's. The
    /// views borrow different parts of the client, so a consumer can drive them together on
    /// one task with `join` or `select!`: for example connect MQTT while the file tunnel
    /// connects and reads the storage list, or read telemetry and keep a stop ready while an
    /// FTPS transfer runs. Each handshake is mostly waiting on the printer,
    /// and the printers refuse TLS session resumption (`reference/01_network_discovery.md`),
    /// so overlapping them saves about one handshake. Both sessions are then open at once,
    /// which on an embedded target costs a TLS session's memory each.
    ///
    /// **Nothing is opened here.** A view connects when one of its methods is called, as this
    /// client does. The file tunnel's gate,
    /// [`Capabilities::file_tunnel_support`](super::Capabilities::file_tunnel_support), is
    /// checked now and not again while the views live (see [`FileTunnelView`]). The client is
    /// usable again, with every session the views opened, once they are dropped.
    ///
    /// **Send print control through the view you read from.** A consumer that reads while it
    /// may need to stop a print sends [`MqttView::stop_print`] and the other print-control
    /// commands through `channels.mqtt`, not through a second client or MQTT session. On the
    /// same session the command's echo is matched to the command, so its outcome arrives as
    /// [`TelemetryEvent::Command`](super::TelemetryEvent::Command) in the telemetry being read;
    /// a second session costs another TLS handshake, and this client would see the echo only
    /// as [`TelemetryEvent::Unknown`](super::TelemetryEvent::Unknown).
    ///
    /// # Example
    ///
    /// A visit that reads the storage list while MQTT connects, then a loop that keeps a stop
    /// one branch away while a download runs on the tunnel (over FTPS, the download is
    /// `ftps.ftps().await?.download_file_each(path, sink)` on `channels.ftps`):
    ///
    /// ```rust,ignore
    /// let Channels { mut mqtt, mut file_tunnel, .. } = printer.channels();
    /// let storages = async { file_tunnel.file_tunnel().await?.media_ability().await };
    /// let (connected, storages) = join(mqtt.connect(), storages).await;
    ///
    /// let download = async {
    ///     file_tunnel.file_tunnel().await?.download(&file, |chunk| sink.write(chunk)).await
    /// };
    /// let watch = async {
    ///     loop {
    ///         select! {
    ///             event = mqtt.poll_telemetry() => handle(event?),
    ///             _ = stop_button.wait() => {
    ///                 // Await the send in full: a publish cancelled part-way may not go out.
    ///                 let handle = mqtt.stop_print().await?;
    ///                 // Bound the wait for the answer instead, with the executor's timeout.
    ///                 return with_timeout(ANSWER_WAIT, mqtt.await_ack(&handle)).await;
    ///             }
    ///         }
    ///     }
    /// };
    /// join(download, watch).await;
    /// ```
    pub fn channels(
        &mut self,
    ) -> Channels<
        '_,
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
    > {
        let support = self.telemetry().capabilities().file_tunnel_support();
        Channels {
            mqtt: MqttView {
                client: &mut self.mqtt,
                state: &mut self.core.mqtt,
                config: &self.core.config,
                tls: &self.mqtt_tls,
                factory: &self.mqtt_factory,
                timer: &self.timer,
                _raw_io: PhantomData,
            },
            file_tunnel: FileTunnelView {
                client: &mut self.file_tunnel,
                state: &mut self.core.tunnel,
                config: &self.core.config,
                connector: &self.camera_config,
                timer: &self.timer,
                support,
                _raw_io: PhantomData,
            },
            ftps: FtpsView {
                client: &mut self.ftps,
                connector: &self.ftps_config,
                config: &self.core.config,
                timer: &self.timer,
                _raw_io: PhantomData,
            },
        }
    }
}
