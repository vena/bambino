//! Multi-camera commands: live-view camera selection and per-camera recording.
//!
//! Both commands are single-source (BambuStudio, `MachineObject::command_switch_camera` and
//! `MachineObject::command_ipcam_record_cam`), have no capture, and are not ack-correlated. Each
//! refuses a camera id the printer has not reported in the matching `ipcam` list. Whether the
//! RTSPS and JPEG streams follow the selected camera is unverified.

#[cfg(not(feature = "std"))]
use alloc::format;

use crate::error::Error;
use crate::io::{AsyncIo, RawStreamFactory, TimerProvider, TlsConnector};
use crate::mqtt::commands::{CameraRecordRequest, SwitchLiveviewCameraRequest};

use super::{CommandHandle, PrinterClient};

/// Returns `Ok` when `camera_id` is in the reported `list`, else the matching refusal.
fn check_camera_id(list: Option<&[i32]>, field: &str, camera_id: i32) -> Result<(), Error> {
    match list {
        None => Err(Error::InvalidState(
            format!("the printer has not reported {field}").into(),
        )),
        Some(ids) if ids.contains(&camera_id) => Ok(()),
        Some(_) => Err(Error::InvalidArgument(
            format!("camera {camera_id} is not in the reported {field}").into(),
        )),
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
    FtpsTimer: TimerProvider,
    FtpsFactory: RawStreamFactory<FtpsRawIO>,
    CameraRawIO: AsyncIo,
    CameraTls: TlsConnector<CameraRawIO>,
    CameraFactory: RawStreamFactory<CameraRawIO>,
{
    /// Selects which camera the live view shows.
    ///
    /// Read the selection back from [`IpcamTelemetry::current_liveview`](crate::types::IpcamTelemetry::current_liveview).
    /// **Unverified on hardware.**
    ///
    /// # Errors
    ///
    /// - [`Error::InvalidState`] when the printer has not reported `support_liveview_cams`.
    /// - [`Error::InvalidArgument`] when `camera_id` is not in that list.
    pub async fn set_liveview_camera(&mut self, camera_id: i32) -> Result<CommandHandle, Error> {
        check_camera_id(
            self.ipcam()
                .and_then(|ipcam| ipcam.support_liveview_cams.as_deref()),
            "support_liveview_cams",
            camera_id,
        )?;
        self.dispatch(|seq| SwitchLiveviewCameraRequest::new(camera_id, seq))
            .await
    }

    /// Turns recording on or off for one camera.
    ///
    /// Read the state back from
    /// [`IpcamTelemetry::enable_record_cams`](crate::types::IpcamTelemetry::enable_record_cams).
    /// **Unverified on hardware.**
    ///
    /// # Errors
    ///
    /// - [`Error::InvalidState`] when the printer has not reported `support_record_cams`.
    /// - [`Error::InvalidArgument`] when `camera_id` is not in that list.
    pub async fn set_camera_recording(
        &mut self,
        camera_id: i32,
        enabled: bool,
    ) -> Result<CommandHandle, Error> {
        check_camera_id(
            self.ipcam()
                .and_then(|ipcam| ipcam.support_record_cams.as_deref()),
            "support_record_cams",
            camera_id,
        )?;
        self.dispatch(|seq| CameraRecordRequest::per_camera(camera_id, enabled, seq))
            .await
    }

    /// Turns whole-printer camera recording on or off.
    ///
    /// Pairs with [`IpcamTelemetry::recording`](crate::types::IpcamTelemetry::recording), which
    /// reads `print.ipcam.ipcam_record`. BambuStudio's `command_ipcam_record` sends it with no
    /// guard, and so does this. **Unverified on hardware**, and the printer's ack is unverified.
    pub async fn set_camera_recording_all(
        &mut self,
        enabled: bool,
    ) -> Result<CommandHandle, Error> {
        self.dispatch(|seq| CameraRecordRequest::whole_printer(enabled, seq))
            .await
    }
}
