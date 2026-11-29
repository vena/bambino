//! Hotend rack control commands (`nozzle_exchange`, `nozzle_holder_ctrl`, `nozzle_info_confirm`,
//! `holder_nozzle_refresh`).
//!
//! **Single-source (BambuStudio, `DeviceCore/DevNozzleRackCtrl.cpp`) and unverified on hardware.**
//! No capture of any of these commands or of the printer's answer exists, so none is in
//! `ACK_CORRELATED_COMMANDS`: each settles on publish. These move the toolhead and the rack; the
//! client methods in `src/client/rack.rs` gate them, and the request constructors here do not.

use serde::Serialize;

use super::ClampedTaskId;
use crate::quirks::RACK_NOZZLE_ID_BASE;

/// The `id` that addresses every hotend in `nozzle_info_confirm` and `holder_nozzle_refresh`.
const ALL_HOTENDS_ID: u8 = 0xFF;
/// The `mode` BambuStudio sends with `holder_nozzle_refresh` for every hotend.
const REFRESH_ALL_MODE: u8 = 1;

/// Where a hotend sits for [`NozzleExchangeRequest`]: on the toolhead or in a rack dock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RackPosition {
    /// The toolhead, wire value `0`.
    Toolhead,
    /// Rack dock `n`, counted from `0`; its wire value is `0x10 + n`.
    Dock(u8),
}

impl RackPosition {
    /// Returns the wire value: `0` for the toolhead, `0x10 + n` for dock `n`.
    ///
    /// Saturates for a dock number past what a `u8` position holds. The client refuses those
    /// before it builds a request.
    #[must_use]
    pub const fn wire(self) -> u8 {
        match self {
            Self::Toolhead => 0,
            Self::Dock(n) => RACK_NOZZLE_ID_BASE.saturating_add(n),
        }
    }
}

/// A move of a directly connected rack (H3C, P3C), the `action` of `nozzle_holder_ctrl`.
///
/// BambuStudio's `DevNozzleRack::DirectRackPos`. The H2C's rack reads the same `action` numbers
/// differently: see [`AbRackPosition`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DirectRackPosition {
    /// Centre (`0`), which is also this rack's home.
    Centre = 0,
    /// Up (`1`).
    Up = 1,
    /// Down (`2`).
    Down = 2,
}

/// A move of the H2C's AB rack, the `action` of `nozzle_holder_ctrl`.
///
/// BambuStudio's `DevNozzleRack::RackABPos` plus `CtrlRackPosGoHome`. A directly connected rack
/// reads the same `action` numbers differently: see [`DirectRackPosition`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AbRackPosition {
    /// Home (`0`).
    Home = 0,
    /// Row A on top (`1`).
    ATop = 1,
    /// Row B on top (`2`).
    BTop = 2,
}

/// Swaps a hotend between the toolhead and a rack dock.
#[derive(Debug, Clone, Serialize)]
pub struct NozzleExchangePayload {
    /// Wire command name, always `"nozzle_exchange"`.
    pub command: &'static str,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
    /// Source position, see [`RackPosition::wire`].
    pub from: u8,
    /// Destination position, see [`RackPosition::wire`].
    pub to: u8,
    /// `Some(false)` skips the printer's chamber-temperature check; absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temper_check: Option<bool>,
}

/// Moves a hotend between the toolhead and a rack dock.
pub type NozzleExchangeRequest = super::Print<NozzleExchangePayload>;

impl NozzleExchangeRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "nozzle_exchange";

    /// Builds a `nozzle_exchange` request that leaves the printer's chamber-temperature check on.
    pub fn new(
        from: RackPosition,
        to: RackPosition,
        sequence_id: impl Into<ClampedTaskId>,
    ) -> Self {
        Self::build(from, to, None, sequence_id.into())
    }

    /// Builds a `nozzle_exchange` request carrying `temper_check: false`.
    ///
    /// That skips the printer's own check that the chamber is cool enough to take a hotend that
    /// still has filament at its inlet. BambuStudio sends it only after the user has confirmed
    /// past its own warning.
    pub fn new_skipping_temper_check(
        from: RackPosition,
        to: RackPosition,
        sequence_id: impl Into<ClampedTaskId>,
    ) -> Self {
        Self::build(from, to, Some(false), sequence_id.into())
    }

    fn build(
        from: RackPosition,
        to: RackPosition,
        temper_check: Option<bool>,
        sequence_id: ClampedTaskId,
    ) -> Self {
        Self {
            print: NozzleExchangePayload {
                command: Self::COMMAND,
                sequence_id,
                from: from.wire(),
                to: to.wire(),
                temper_check,
            },
        }
    }
}

/// Moves the hotend rack holder.
#[derive(Debug, Clone, Serialize)]
pub struct NozzleHolderCtrlPayload {
    /// Wire command name, always `"nozzle_holder_ctrl"`.
    pub command: &'static str,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
    /// The move; its meaning depends on the rack kind, see [`DirectRackPosition`] and [`AbRackPosition`].
    pub action: u8,
}

/// Moves the hotend rack holder.
pub type NozzleHolderCtrlRequest = super::Print<NozzleHolderCtrlPayload>;

impl NozzleHolderCtrlRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "nozzle_holder_ctrl";

    /// Builds a request to move a directly connected rack (H3C, P3C).
    pub fn direct(position: DirectRackPosition, sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self::build(position as u8, sequence_id.into())
    }

    /// Builds a request to move the H2C's AB rack.
    pub fn ab(position: AbRackPosition, sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self::build(position as u8, sequence_id.into())
    }

    fn build(action: u8, sequence_id: ClampedTaskId) -> Self {
        Self {
            print: NozzleHolderCtrlPayload {
                command: Self::COMMAND,
                sequence_id,
                action,
            },
        }
    }
}

/// Confirms what the printer has recorded for a rack hotend.
#[derive(Debug, Clone, Serialize)]
pub struct NozzleInfoConfirmPayload {
    /// Wire command name, always `"nozzle_info_confirm"`.
    pub command: &'static str,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
    /// `0x10 + dock`, or `0xFF` for every hotend.
    pub id: u8,
}

/// Confirms the recorded information of one rack hotend or all of them.
pub type NozzleInfoConfirmRequest = super::Print<NozzleInfoConfirmPayload>;

impl NozzleInfoConfirmRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "nozzle_info_confirm";

    /// Builds a request for rack dock `dock`, counted from `0`.
    pub fn dock(dock: u8, sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self::build(RackPosition::Dock(dock).wire(), sequence_id.into())
    }

    /// Builds a request for every hotend.
    pub fn all(sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self::build(ALL_HOTENDS_ID, sequence_id.into())
    }

    fn build(id: u8, sequence_id: ClampedTaskId) -> Self {
        Self {
            print: NozzleInfoConfirmPayload {
                command: Self::COMMAND,
                sequence_id,
                id,
            },
        }
    }
}

/// Makes the rack re-read the information of its hotends.
#[derive(Debug, Clone, Serialize)]
pub struct HolderNozzleRefreshPayload {
    /// Wire command name, always `"holder_nozzle_refresh"`.
    pub command: &'static str,
    /// Request sequence ID, serialized as a string on the wire.
    pub sequence_id: ClampedTaskId,
    /// `0x10 + dock`, or `0xFF` for every hotend.
    pub id: u8,
    /// `1` when reading every hotend; absent for one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<u8>,
}

/// Re-reads the information of one rack hotend or all of them.
pub type HolderNozzleRefreshRequest = super::Print<HolderNozzleRefreshPayload>;

impl HolderNozzleRefreshRequest {
    /// Wire command name.
    pub const COMMAND: &'static str = "holder_nozzle_refresh";

    /// Builds a request for rack dock `dock`, counted from `0`.
    pub fn dock(dock: u8, sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self::build(RackPosition::Dock(dock).wire(), None, sequence_id.into())
    }

    /// Builds a request for every hotend, with `mode: 1`.
    pub fn all(sequence_id: impl Into<ClampedTaskId>) -> Self {
        Self::build(ALL_HOTENDS_ID, Some(REFRESH_ALL_MODE), sequence_id.into())
    }

    fn build(id: u8, mode: Option<u8>, sequence_id: ClampedTaskId) -> Self {
        Self {
            print: HolderNozzleRefreshPayload {
                command: Self::COMMAND,
                sequence_id,
                id,
                mode,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(request: &impl Serialize) -> String {
        String::from_utf8(serde_json::to_vec(request).unwrap()).unwrap()
    }

    #[test]
    fn test_nozzle_exchange_payload() {
        let take = NozzleExchangeRequest::new(RackPosition::Dock(2), RackPosition::Toolhead, 7u64);
        assert_eq!(
            json(&take),
            r#"{"print":{"command":"nozzle_exchange","sequence_id":"7","from":18,"to":0}}"#
        );
        let place = NozzleExchangeRequest::new(RackPosition::Toolhead, RackPosition::Dock(0), 8u64);
        assert_eq!(
            json(&place),
            r#"{"print":{"command":"nozzle_exchange","sequence_id":"8","from":0,"to":16}}"#
        );
    }

    #[test]
    fn test_nozzle_exchange_temper_check_only_when_skipped() {
        let skipped = NozzleExchangeRequest::new_skipping_temper_check(
            RackPosition::Dock(1),
            RackPosition::Toolhead,
            9u64,
        );
        assert_eq!(
            json(&skipped),
            r#"{"print":{"command":"nozzle_exchange","sequence_id":"9","from":17,"to":0,"temper_check":false}}"#
        );
    }

    #[test]
    fn test_nozzle_holder_ctrl_payloads() {
        let cases = [
            (
                NozzleHolderCtrlRequest::direct(DirectRackPosition::Centre, 1u64),
                0,
            ),
            (
                NozzleHolderCtrlRequest::direct(DirectRackPosition::Up, 1u64),
                1,
            ),
            (
                NozzleHolderCtrlRequest::direct(DirectRackPosition::Down, 1u64),
                2,
            ),
            (NozzleHolderCtrlRequest::ab(AbRackPosition::Home, 1u64), 0),
            (NozzleHolderCtrlRequest::ab(AbRackPosition::ATop, 1u64), 1),
            (NozzleHolderCtrlRequest::ab(AbRackPosition::BTop, 1u64), 2),
        ];
        for (request, action) in cases {
            assert_eq!(
                json(&request),
                format!(
                    r#"{{"print":{{"command":"nozzle_holder_ctrl","sequence_id":"1","action":{action}}}}}"#
                )
            );
        }
    }

    #[test]
    fn test_nozzle_info_confirm_payloads() {
        assert_eq!(
            json(&NozzleInfoConfirmRequest::dock(3, 4u64)),
            r#"{"print":{"command":"nozzle_info_confirm","sequence_id":"4","id":19}}"#
        );
        assert_eq!(
            json(&NozzleInfoConfirmRequest::all(5u64)),
            r#"{"print":{"command":"nozzle_info_confirm","sequence_id":"5","id":255}}"#
        );
    }

    #[test]
    fn test_holder_nozzle_refresh_payloads() {
        assert_eq!(
            json(&HolderNozzleRefreshRequest::dock(8, 6u64)),
            r#"{"print":{"command":"holder_nozzle_refresh","sequence_id":"6","id":24}}"#
        );
        assert_eq!(
            json(&HolderNozzleRefreshRequest::all(7u64)),
            r#"{"print":{"command":"holder_nozzle_refresh","sequence_id":"7","id":255,"mode":1}}"#
        );
    }

    #[test]
    fn test_rack_position_wire_saturates() {
        assert_eq!(RackPosition::Toolhead.wire(), 0);
        assert_eq!(RackPosition::Dock(0).wire(), 16);
        assert_eq!(RackPosition::Dock(u8::MAX).wire(), u8::MAX);
    }
}
