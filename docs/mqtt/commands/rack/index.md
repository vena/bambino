*[bambino](../../../index.md) / [mqtt](../../index.md) / [commands](../index.md) / [rack](index.md)*

---

# Module `rack`

Hotend rack control commands (`nozzle_exchange`, `nozzle_holder_ctrl`, `nozzle_info_confirm`,
`holder_nozzle_refresh`).

**Single-source (BambuStudio, `DeviceCore/DevNozzleRackCtrl.cpp`) and unverified on hardware.**
No capture of any of these commands or of the printer's answer exists, so none is in
`ACK_CORRELATED_COMMANDS`: each settles on publish. These move the toolhead and the rack; the
client methods in `src/client/rack.rs` gate them, and the request constructors here do not.

## Contents

- [Types](#types)
  - [`HolderNozzleRefreshPayload`](#holdernozzlerefreshpayload)
  - [`NozzleExchangePayload`](#nozzleexchangepayload)
  - [`NozzleHolderCtrlPayload`](#nozzleholderctrlpayload)
  - [`NozzleInfoConfirmPayload`](#nozzleinfoconfirmpayload)
  - [`AbRackPosition`](#abrackposition)
  - [`DirectRackPosition`](#directrackposition)
  - [`RackPosition`](#rackposition)
  - [`HolderNozzleRefreshRequest`](#holdernozzlerefreshrequest)
  - [`NozzleExchangeRequest`](#nozzleexchangerequest)
  - [`NozzleHolderCtrlRequest`](#nozzleholderctrlrequest)
  - [`NozzleInfoConfirmRequest`](#nozzleinfoconfirmrequest)

## Quick Reference

| Item | Kind | Description |
|------|------|-------------|
| [`HolderNozzleRefreshPayload`](#holdernozzlerefreshpayload) | struct | Makes the rack re-read the information of its hotends. |
| [`NozzleExchangePayload`](#nozzleexchangepayload) | struct | Swaps a hotend between the toolhead and a rack dock. |
| [`NozzleHolderCtrlPayload`](#nozzleholderctrlpayload) | struct | Moves the hotend rack holder. |
| [`NozzleInfoConfirmPayload`](#nozzleinfoconfirmpayload) | struct | Confirms what the printer has recorded for a rack hotend. |
| [`AbRackPosition`](#abrackposition) | enum | A move of the H2C's AB rack, the `action` of `nozzle_holder_ctrl`. |
| [`DirectRackPosition`](#directrackposition) | enum | A move of a directly connected rack (H3C, P3C), the `action` of `nozzle_holder_ctrl`. |
| [`RackPosition`](#rackposition) | enum | Where a hotend sits for [`NozzleExchangeRequest`]: on the toolhead or in a rack dock. |
| [`HolderNozzleRefreshRequest`](#holdernozzlerefreshrequest) | type | Re-reads the information of one rack hotend or all of them. |
| [`NozzleExchangeRequest`](#nozzleexchangerequest) | type | Moves a hotend between the toolhead and a rack dock. |
| [`NozzleHolderCtrlRequest`](#nozzleholderctrlrequest) | type | Moves the hotend rack holder. |
| [`NozzleInfoConfirmRequest`](#nozzleinfoconfirmrequest) | type | Confirms the recorded information of one rack hotend or all of them. |

## Types

### `HolderNozzleRefreshPayload`

```rust
struct HolderNozzleRefreshPayload {
    pub command: &'static str,
    pub sequence_id: super::ClampedTaskId,
    pub id: u8,
    pub mode: Option<u8>,
}
```

Makes the rack re-read the information of its hotends.

#### Fields

- **`command`**: `&'static str`

  Wire command name, always `"holder_nozzle_refresh"`.

- **`sequence_id`**: `super::ClampedTaskId`

  Request sequence ID, serialized as a string on the wire.

- **`id`**: `u8`

  `0x10 + dock`, or `0xFF` for every hotend.

- **`mode`**: `Option<u8>`

  `1` when reading every hotend; absent for one.

#### Trait Implementations

##### `impl Clone for HolderNozzleRefreshPayload`

- <span id="holdernozzlerefreshpayload-clone"></span>`fn clone(&self) -> HolderNozzleRefreshPayload` — [`HolderNozzleRefreshPayload`](#holdernozzlerefreshpayload)

##### `impl Debug for HolderNozzleRefreshPayload`

- <span id="holdernozzlerefreshpayload-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Serialize for HolderNozzleRefreshPayload`

- <span id="holdernozzlerefreshpayload-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `NozzleExchangePayload`

```rust
struct NozzleExchangePayload {
    pub command: &'static str,
    pub sequence_id: super::ClampedTaskId,
    pub from: u8,
    pub to: u8,
    pub temper_check: Option<bool>,
}
```

Swaps a hotend between the toolhead and a rack dock.

#### Fields

- **`command`**: `&'static str`

  Wire command name, always `"nozzle_exchange"`.

- **`sequence_id`**: `super::ClampedTaskId`

  Request sequence ID, serialized as a string on the wire.

- **`from`**: `u8`

  Source position, see [`RackPosition::wire`](#rackposition).

- **`to`**: `u8`

  Destination position, see [`RackPosition::wire`](#rackposition).

- **`temper_check`**: `Option<bool>`

  `Some(false)` skips the printer's chamber-temperature check; absent otherwise.

#### Trait Implementations

##### `impl Clone for NozzleExchangePayload`

- <span id="nozzleexchangepayload-clone"></span>`fn clone(&self) -> NozzleExchangePayload` — [`NozzleExchangePayload`](#nozzleexchangepayload)

##### `impl Debug for NozzleExchangePayload`

- <span id="nozzleexchangepayload-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Serialize for NozzleExchangePayload`

- <span id="nozzleexchangepayload-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `NozzleHolderCtrlPayload`

```rust
struct NozzleHolderCtrlPayload {
    pub command: &'static str,
    pub sequence_id: super::ClampedTaskId,
    pub action: u8,
}
```

Moves the hotend rack holder.

#### Fields

- **`command`**: `&'static str`

  Wire command name, always `"nozzle_holder_ctrl"`.

- **`sequence_id`**: `super::ClampedTaskId`

  Request sequence ID, serialized as a string on the wire.

- **`action`**: `u8`

  The move; its meaning depends on the rack kind, see [`DirectRackPosition`](#directrackposition) and [`AbRackPosition`](#abrackposition).

#### Trait Implementations

##### `impl Clone for NozzleHolderCtrlPayload`

- <span id="nozzleholderctrlpayload-clone"></span>`fn clone(&self) -> NozzleHolderCtrlPayload` — [`NozzleHolderCtrlPayload`](#nozzleholderctrlpayload)

##### `impl Debug for NozzleHolderCtrlPayload`

- <span id="nozzleholderctrlpayload-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Serialize for NozzleHolderCtrlPayload`

- <span id="nozzleholderctrlpayload-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `NozzleInfoConfirmPayload`

```rust
struct NozzleInfoConfirmPayload {
    pub command: &'static str,
    pub sequence_id: super::ClampedTaskId,
    pub id: u8,
}
```

Confirms what the printer has recorded for a rack hotend.

#### Fields

- **`command`**: `&'static str`

  Wire command name, always `"nozzle_info_confirm"`.

- **`sequence_id`**: `super::ClampedTaskId`

  Request sequence ID, serialized as a string on the wire.

- **`id`**: `u8`

  `0x10 + dock`, or `0xFF` for every hotend.

#### Trait Implementations

##### `impl Clone for NozzleInfoConfirmPayload`

- <span id="nozzleinfoconfirmpayload-clone"></span>`fn clone(&self) -> NozzleInfoConfirmPayload` — [`NozzleInfoConfirmPayload`](#nozzleinfoconfirmpayload)

##### `impl Debug for NozzleInfoConfirmPayload`

- <span id="nozzleinfoconfirmpayload-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Serialize for NozzleInfoConfirmPayload`

- <span id="nozzleinfoconfirmpayload-serialize"></span>`fn serialize<__S>(&self, __serializer: __S) -> _serde::__private228::Result<<__S as >::Ok, <__S as >::Error>`

### `AbRackPosition`

```rust
enum AbRackPosition {
    Home,
    ATop,
    BTop,
}
```

A move of the H2C's AB rack, the `action` of `nozzle_holder_ctrl`.

BambuStudio's `DevNozzleRack::RackABPos` plus `CtrlRackPosGoHome`. A directly connected rack
reads the same `action` numbers differently: see [`DirectRackPosition`](#directrackposition).

#### Variants

- **`Home`**

  Home (`0`).

- **`ATop`**

  Row A on top (`1`).

- **`BTop`**

  Row B on top (`2`).

#### Trait Implementations

##### `impl Clone for AbRackPosition`

- <span id="abrackposition-clone"></span>`fn clone(&self) -> AbRackPosition` — [`AbRackPosition`](#abrackposition)

##### `impl Copy for AbRackPosition`

##### `impl Debug for AbRackPosition`

- <span id="abrackposition-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for AbRackPosition`

##### `impl Hash for AbRackPosition`

- <span id="abrackposition-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for AbRackPosition`

- <span id="abrackposition-partialeq-eq"></span>`fn eq(&self, other: &AbRackPosition) -> bool` — [`AbRackPosition`](#abrackposition)

### `DirectRackPosition`

```rust
enum DirectRackPosition {
    Centre,
    Up,
    Down,
}
```

A move of a directly connected rack (H3C, P3C), the `action` of `nozzle_holder_ctrl`.

BambuStudio's `DevNozzleRack::DirectRackPos`. The H2C's rack reads the same `action` numbers
differently: see [`AbRackPosition`](#abrackposition).

#### Variants

- **`Centre`**

  Centre (`0`), which is also this rack's home.

- **`Up`**

  Up (`1`).

- **`Down`**

  Down (`2`).

#### Trait Implementations

##### `impl Clone for DirectRackPosition`

- <span id="directrackposition-clone"></span>`fn clone(&self) -> DirectRackPosition` — [`DirectRackPosition`](#directrackposition)

##### `impl Copy for DirectRackPosition`

##### `impl Debug for DirectRackPosition`

- <span id="directrackposition-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for DirectRackPosition`

##### `impl Hash for DirectRackPosition`

- <span id="directrackposition-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for DirectRackPosition`

- <span id="directrackposition-partialeq-eq"></span>`fn eq(&self, other: &DirectRackPosition) -> bool` — [`DirectRackPosition`](#directrackposition)

### `RackPosition`

```rust
enum RackPosition {
    Toolhead,
    Dock(u8),
}
```

Where a hotend sits for [`NozzleExchangeRequest`](#nozzleexchangerequest): on the toolhead or in a rack dock.

#### Variants

- **`Toolhead`**

  The toolhead, wire value `0`.

- **`Dock`**

  Rack dock `n`, counted from `0`; its wire value is `0x10 + n`.

#### Implementations

- <span id="rackposition-wire"></span>`const fn wire(self) -> u8`

  Returns the wire value: `0` for the toolhead, `0x10 + n` for dock `n`.

  Saturates for a dock number past what a `u8` position holds. The client refuses those
  before it builds a request.

#### Trait Implementations

##### `impl Clone for RackPosition`

- <span id="rackposition-clone"></span>`fn clone(&self) -> RackPosition` — [`RackPosition`](#rackposition)

##### `impl Copy for RackPosition`

##### `impl Debug for RackPosition`

- <span id="rackposition-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for RackPosition`

##### `impl Hash for RackPosition`

- <span id="rackposition-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for RackPosition`

- <span id="rackposition-partialeq-eq"></span>`fn eq(&self, other: &RackPosition) -> bool` — [`RackPosition`](#rackposition)

### `HolderNozzleRefreshRequest`

```rust
type HolderNozzleRefreshRequest = super::Print<HolderNozzleRefreshPayload>;
```

Re-reads the information of one rack hotend or all of them.

### `NozzleExchangeRequest`

```rust
type NozzleExchangeRequest = super::Print<NozzleExchangePayload>;
```

Moves a hotend between the toolhead and a rack dock.

### `NozzleHolderCtrlRequest`

```rust
type NozzleHolderCtrlRequest = super::Print<NozzleHolderCtrlPayload>;
```

Moves the hotend rack holder.

### `NozzleInfoConfirmRequest`

```rust
type NozzleInfoConfirmRequest = super::Print<NozzleInfoConfirmPayload>;
```

Confirms the recorded information of one rack hotend or all of them.

