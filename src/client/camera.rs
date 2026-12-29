#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

use crate::camera::binary::BinaryCameraStream;
use crate::error::Error;
use crate::io::{AsyncIo, RawStreamFactory, TimerProvider, TlsConnector, with_deadline};

use super::PrinterClient;
use crate::camera::binary::CAMERA_READ_TIMEOUT_SECS;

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
    /// Injects a pre-connected [`BinaryCameraStream`] directly.
    ///
    /// Use this for test mocks or Embassy where the caller manages the camera
    /// connection. For lazy connection, use [`.with_camera()`](Self::with_camera). On a
    /// [`from_mqtt()`](Self::from_mqtt) client, whose camera type parameters are placeholders,
    /// use [`.with_attached_camera()`](Self::with_attached_camera) instead.
    ///
    /// A session already in the slot is disconnected first, as
    /// [`disconnect_camera()`](Self::disconnect_camera) does. The attached stream is closed on a
    /// later disconnect only if a connector is configured (`.with_camera()` or
    /// `.with_attached_camera()`); without one it is dropped without `close_notify`.
    pub async fn attach_camera(&mut self, camera: BinaryCameraStream<CameraTls::Stream>) {
        self.disconnect_camera().await;
        self.camera = Some(camera);
    }

    /// Returns direct access to the underlying [`BinaryCameraStream`], auto-connecting if needed.
    ///
    /// Requires prior camera configuration via [`.with_camera()`](Self::with_camera),
    /// [`.attach_camera()`](Self::attach_camera) or
    /// [`.with_attached_camera()`](Self::with_attached_camera). Returns `Error::ModelMismatch`
    /// immediately for RTSPS models — see `ensure_camera()`'s doc
    /// comment.
    pub async fn camera(&mut self) -> Result<&mut BinaryCameraStream<CameraTls::Stream>, Error> {
        self.ensure_camera().await?;
        Ok(self
            .camera
            .as_mut()
            .expect("ensure_camera() just verified self.camera is Some"))
    }

    /// Reads and returns the next camera frame, auto-connecting (and authenticating) if needed.
    ///
    /// Fails with [`Error::Network`] (`TimedOut`) once this client has waited 30 s for a frame,
    /// which needs a real clock ([`with_timer()`](Self::with_timer)). Calls cancelled in a
    /// `select!` count towards that; time spent not reading doesn't. Reading again starts a new
    /// 30 s. Safe to cancel: a frame cut off part-way resumes on the next call.
    pub async fn read_camera_frame(&mut self) -> Result<Vec<u8>, Error> {
        self.ensure_camera().await?;
        self.camera
            .as_mut()
            .expect("ensure_camera() just verified self.camera is Some")
            .read_next_frame_with_timer(&self.timer, CAMERA_READ_TIMEOUT_SECS * 1000)
            .await
    }

    /// Disconnects the camera session, if one exists, and clears it from the client.
    ///
    /// A dead stream (`ConnectionReset`, bad markers, etc.) would otherwise leave `self.camera`
    /// stuck `Some(...)` forever, since `ensure_camera()`'s `is_some()` short-circuit would
    /// keep handing back the same broken stream.
    ///
    /// There is no protocol-level teardown on `BinaryCameraStream` to call, but the TLS session
    /// underneath it is shut down properly before the slot is cleared —
    /// [`TlsConnector::close`] sends `close_notify` so the
    /// printer sees an orderly teardown rather than a truncated stream (GitHub issue #293).
    /// Failure there is logged and ignored: the connection is going away either way. With a real
    /// clock ([`with_timer()`](Self::with_timer)) the close is given up after 30 s.
    ///
    /// Idempotent, and reconnectable like [`disconnect_ftps()`](Self::disconnect_ftps):
    /// `ensure_camera()` never consumes `camera_config` (nothing is moved out of it), so the
    /// next camera call redials.
    pub async fn disconnect_camera(&mut self) {
        if let Some((tls, _)) = self.camera_config.as_ref()
            && let Some(mut camera) = self.camera.take()
        {
            let close = tls.close(camera.stream_mut());
            match with_deadline(close, &self.timer, CAMERA_READ_TIMEOUT_SECS * 1000).await {
                Ok(Ok(())) => {}
                Ok(Err(e)) | Err(e) => log::debug!("camera TLS close failed: {e:?}"),
            }
        }
        self.camera = None;
    }
}
