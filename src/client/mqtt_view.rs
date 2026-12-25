//! [`MqttView`]: `PrinterClient`'s MQTT session and the state it writes, borrowed apart from the other channels.

use core::marker::PhantomData;

use crate::io::{AsyncIo, RawStreamFactory, TimerProvider, TlsConnector};
use crate::mqtt::MqttClient;

use super::{ClientConfig, MqttState, PrinterClient, Telemetry};

/// `PrinterClient`'s MQTT session, borrowed apart from its other channels.
///
/// Holds the MQTT slot, the state the session writes (sequence ids, command tracking, the
/// telemetry cache), the read-only settings, the MQTT connector and the timer. It borrows
/// nothing else, so it can run beside another channel of the same client. `PrinterClient`'s
/// MQTT methods run through it, so each is implemented once.
///
/// While a view is alive the client is borrowed, but the telemetry cache stays readable
/// through [`telemetry()`](Self::telemetry), for instance
/// [`print_status()`](Telemetry::print_status).
///
/// [`poll_telemetry()`](Self::poll_telemetry) is safe to cancel, so a wait is built from it with
/// the executor's own timeout or `select!`, which also keeps a stop one branch away. A command's
/// send is not: a publish cancelled part-way poisons the session, and the command may not have
/// gone out. Await [`stop_print()`](Self::stop_print) and the other commands in full, and put a
/// timeout on waiting for the outcome ([`await_ack()`](Self::await_ack)) instead.
pub struct MqttView<'a, MqttRawIO, MqttTls, MqttFactory, Timer>
where
    MqttRawIO: AsyncIo,
    MqttTls: TlsConnector<MqttRawIO>,
    MqttFactory: RawStreamFactory<MqttRawIO>,
    Timer: TimerProvider,
{
    pub(crate) client: &'a mut Option<MqttClient<MqttTls::Stream>>,
    pub(crate) state: &'a mut MqttState,
    pub(crate) config: &'a ClientConfig,
    pub(crate) tls: &'a MqttTls,
    pub(crate) factory: &'a MqttFactory,
    pub(crate) timer: &'a Timer,
    pub(crate) _raw_io: PhantomData<MqttRawIO>,
}

impl<MqttRawIO, MqttTls, MqttFactory, Timer> MqttView<'_, MqttRawIO, MqttTls, MqttFactory, Timer>
where
    MqttRawIO: AsyncIo,
    MqttTls: TlsConnector<MqttRawIO>,
    MqttFactory: RawStreamFactory<MqttRawIO>,
    Timer: TimerProvider,
{
    /// The model's quirks row, as `PrinterClient::quirks` returns it.
    pub(crate) fn quirks(&self) -> &'static crate::quirks::ModelQuirks {
        self.config.identity.model.quirks()
    }

    /// Returns a read-only [`Telemetry`] handle over the cache this view writes.
    ///
    /// A snapshot, as [`PrinterClient::telemetry()`] returns: reports carry only changed fields,
    /// so merged state such as [`sdcard_status()`](Telemetry::sdcard_status) comes from here.
    #[must_use]
    pub fn telemetry(&self) -> Telemetry<'_> {
        Telemetry {
            state: &*self.state,
            config: self.config,
            session_live: super::telemetry::session_is_live(&*self.client),
        }
    }

    /// The firmware version cached on the current connection; see `MqttState::firmware_this_connection`.
    pub(crate) fn firmware_this_connection(&self) -> Option<&str> {
        self.state.firmware_this_connection()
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
    /// Borrows the MQTT session and its state as an [`MqttView`], leaving the other channels free.
    pub(crate) fn mqtt_view(&mut self) -> MqttView<'_, MqttRawIO, MqttTls, MqttFactory, Timer> {
        MqttView {
            client: &mut self.mqtt,
            state: &mut self.core.mqtt,
            config: &self.core.config,
            tls: &self.mqtt_tls,
            factory: &self.mqtt_factory,
            timer: &self.timer,
            _raw_io: PhantomData,
        }
    }
}
