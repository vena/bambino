//! Multi-camera commands, published under the `camera` envelope rather than `print`.
//!
//! Both are single-source (BambuStudio `DeviceManager.cpp`: `MachineObject::command_switch_camera`
//! and `MachineObject::command_ipcam_record_cam`). Neither has a capture, and the ack of neither
//! is verified, so neither is in `ACK_CORRELATED_COMMANDS`.

use serde::Serialize;

use super::ClampedTaskId;

/// Wire value of the `peer_name` BambuStudio sends with `change_liveview_cam_idx`.
const LIVEVIEW_PEER_NAME: &str = "studio";

/// Wire value of the `version` BambuStudio sends with `change_liveview_cam_idx`.
const LIVEVIEW_SWITCH_VERSION: u32 = 1;

/// Payload of [`SwitchLiveviewCameraRequest`].
#[derive(Debug, Clone, Serialize)]
pub struct SwitchLiveviewCameraPayload {
    /// Wire command name, always `"change_liveview_cam_idx"`.
    pub command: &'static str,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
    /// The camera to show, an integer id from `support_liveview_cams`.
    pub camera_id: i32,
    /// Always `"studio"`, as BambuStudio sends it.
    pub peer_name: &'static str,
    /// Always `1`, as BambuStudio sends it.
    pub version: u32,
}

/// Selects which camera the live view shows (BambuStudio `MachineObject::command_switch_camera`).
pub type SwitchLiveviewCameraRequest = super::Camera<SwitchLiveviewCameraPayload>;

impl SwitchLiveviewCameraRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "change_liveview_cam_idx";

    /// Builds a `change_liveview_cam_idx` request.
    pub fn new(camera_id: i32, sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self {
            camera: SwitchLiveviewCameraPayload {
                command: Self::COMMAND,
                sequence_id: sequence_id.into(),
                camera_id,
                peer_name: LIVEVIEW_PEER_NAME,
                version: LIVEVIEW_SWITCH_VERSION,
            },
        }
    }
}

/// Payload of [`CameraRecordRequest`].
#[derive(Debug, Clone, Serialize)]
pub struct CameraRecordPayload {
    /// Wire command name, always `"ipcam_record_set"`.
    pub command: &'static str,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
    /// The camera addressed, an integer id from `support_record_cams`; omitted for the
    /// whole-printer form.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub camera_id: Option<i32>,
    /// `"enable"` or `"disable"`.
    pub control: &'static str,
}

/// Turns recording on or off, for one camera or for the whole printer.
///
/// The per-camera form is BambuStudio's `MachineObject::command_ipcam_record_cam`; the
/// whole-printer form (`command_ipcam_record`) is the same command without `camera_id`.
pub type CameraRecordRequest = super::Camera<CameraRecordPayload>;

impl CameraRecordRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "ipcam_record_set";

    /// Builds a per-camera `ipcam_record_set` request.
    pub fn per_camera(camera_id: i32, enable: bool, sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self::build(Some(camera_id), enable, sequence_id.into())
    }

    /// Builds a whole-printer `ipcam_record_set` request, without `camera_id`.
    pub fn whole_printer(enable: bool, sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self::build(None, enable, sequence_id.into())
    }

    fn build(camera_id: Option<i32>, enable: bool, sequence_id: ClampedTaskId) -> Self {
        Self {
            camera: CameraRecordPayload {
                command: Self::COMMAND,
                sequence_id,
                camera_id,
                control: if enable { "enable" } else { "disable" },
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_switch_liveview_camera_json() {
        let json = serde_json::to_vec(&SwitchLiveviewCameraRequest::new(5, 7_u64)).unwrap();
        assert_eq!(
            core::str::from_utf8(&json).unwrap(),
            r#"{"camera":{"command":"change_liveview_cam_idx","sequence_id":"7","camera_id":5,"peer_name":"studio","version":1}}"#
        );
    }

    #[test]
    fn test_camera_record_json() {
        let on = serde_json::to_vec(&CameraRecordRequest::per_camera(4, true, 8_u64)).unwrap();
        assert_eq!(
            core::str::from_utf8(&on).unwrap(),
            r#"{"camera":{"command":"ipcam_record_set","sequence_id":"8","camera_id":4,"control":"enable"}}"#
        );
        let off = serde_json::to_vec(&CameraRecordRequest::per_camera(4, false, 9_u64)).unwrap();
        assert!(
            core::str::from_utf8(&off)
                .unwrap()
                .ends_with(r#""control":"disable"}}"#)
        );
        let all = serde_json::to_vec(&CameraRecordRequest::whole_printer(true, 10_u64)).unwrap();
        assert_eq!(
            core::str::from_utf8(&all).unwrap(),
            r#"{"camera":{"command":"ipcam_record_set","sequence_id":"10","control":"enable"}}"#
        );
    }
}
