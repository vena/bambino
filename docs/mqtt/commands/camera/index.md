*[bambino](../../../index.md) / [mqtt](../../index.md) / [commands](../index.md) / [camera](index.md)*

---

# Module `camera`

Multi-camera commands, published under the `camera` envelope rather than `print`.

Both are single-source (BambuStudio `DeviceManager.cpp`: `MachineObject::command_switch_camera`
and `MachineObject::command_ipcam_record_cam`). Neither has a capture, and the ack of neither
is verified, so neither is in `ACK_CORRELATED_COMMANDS`.

## Quick Reference

| Item | Kind | Description |
|------|------|-------------|
| [`CameraRecordPayload`](#camerarecordpayload) | struct | Payload of [`CameraRecordRequest`](#camerarecordrequest). |
| [`SwitchLiveviewCameraPayload`](#switchliveviewcamerapayload) | struct | Payload of [`SwitchLiveviewCameraRequest`](#switchliveviewcamerarequest). |
| [`CameraRecordRequest`](#camerarecordrequest) | type | Turns recording on or off, for one camera or for the whole printer. |
| [`SwitchLiveviewCameraRequest`](#switchliveviewcamerarequest) | type | Selects which camera the live view shows (BambuStudio `MachineObject::command_switch_camera`). |

## Types

### `CameraRecordPayload`

```rust
struct CameraRecordPayload {
    pub command: &'static str,
    pub sequence_id: super::ClampedTaskId,
    pub camera_id: Option<i32>,
    pub control: &'static str,
}
```

Payload of [`CameraRecordRequest`](#camerarecordrequest).

#### Fields

- **`command`**: `&'static str`

  Wire command name, always `"ipcam_record_set"`.

- **`sequence_id`**: `super::ClampedTaskId`

  Request sequence ID, serialized as a string on the wire.

- **`camera_id`**: `Option<i32>`

  The camera addressed, an integer id from `support_record_cams`; omitted for the
  whole-printer form.

- **`control`**: `&'static str`

  `"enable"` or `"disable"`.

#### Trait Implementations

##### `impl Clone for CameraRecordPayload`

- <span id="camerarecordpayload-clone"></span>`fn clone(&self) -> CameraRecordPayload` — [`CameraRecordPayload`](#camerarecordpayload)

##### `impl Debug for CameraRecordPayload`

- <span id="camerarecordpayload-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Serialize for CameraRecordPayload`

- <span id="camerarecordpayload-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `SwitchLiveviewCameraPayload`

```rust
struct SwitchLiveviewCameraPayload {
    pub command: &'static str,
    pub sequence_id: super::ClampedTaskId,
    pub camera_id: i32,
    pub peer_name: &'static str,
    pub version: u32,
}
```

Payload of [`SwitchLiveviewCameraRequest`](#switchliveviewcamerarequest).

#### Fields

- **`command`**: `&'static str`

  Wire command name, always `"change_liveview_cam_idx"`.

- **`sequence_id`**: `super::ClampedTaskId`

  Request sequence ID, serialized as a string on the wire.

- **`camera_id`**: `i32`

  The camera to show, an integer id from `support_liveview_cams`.

- **`peer_name`**: `&'static str`

  Always `"studio"`, as BambuStudio sends it.

- **`version`**: `u32`

  Always `1`, as BambuStudio sends it.

#### Trait Implementations

##### `impl Clone for SwitchLiveviewCameraPayload`

- <span id="switchliveviewcamerapayload-clone"></span>`fn clone(&self) -> SwitchLiveviewCameraPayload` — [`SwitchLiveviewCameraPayload`](#switchliveviewcamerapayload)

##### `impl Debug for SwitchLiveviewCameraPayload`

- <span id="switchliveviewcamerapayload-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Serialize for SwitchLiveviewCameraPayload`

- <span id="switchliveviewcamerapayload-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `CameraRecordRequest`

```rust
type CameraRecordRequest = super::Camera<CameraRecordPayload>;
```

Turns recording on or off, for one camera or for the whole printer.

The per-camera form is BambuStudio's `MachineObject::command_ipcam_record_cam`; the
whole-printer form (`command_ipcam_record`) is the same command without `camera_id`.

### `SwitchLiveviewCameraRequest`

```rust
type SwitchLiveviewCameraRequest = super::Camera<SwitchLiveviewCameraPayload>;
```

Selects which camera the live view shows (BambuStudio `MachineObject::command_switch_camera`).

