//! AMS refill groups: reading and editing the slot chains the printer backs up from.
//!
//! The `refill` command's reply carries an integer `result`, not the `"success"` string
//! [`CommandOutcome`](super::CommandOutcome) decodes, so the typed reply decides the verdict, not
//! the `CommandOutcome`. The inline methods wait for the reply themselves, matched by the
//! command handle's `sequence_id`, and return it decoded: a [`RefillResult`] for an edit, a
//! [`RefillQueryResult`] for a query. A refusal is an [`Error::ProtocolViolation`] naming the
//! code. Each has a `request_refill_*` form that returns the [`CommandHandle`](super::CommandHandle)
//! instead; its reply arrives as a `TelemetryEvent::Command` and is decoded with
//! [`RefillReply::from_reply`] and its verdict methods.
//!
//! **Single-source and unverified on hardware.** Everything here follows BambuStudio's
//! `DevFilaAutoRefillMgrCtrl.cpp`; no request, reply or populated `RefillInfo` was ever captured. Every
//! method refuses a printer that doesn't report `fun2` bits 25 and 26
//! ([`Capabilities::refill_manual_edit_support`](super::Capabilities::refill_manual_edit_support)),
//! which is the gate BambuStudio puts in front of each of them. Read the result back from
//! [`refill_info()`](PrinterClient::refill_info).

#[cfg(not(feature = "std"))]
use alloc::format;

use crate::ams::ids::{AMS_EXTERNAL_SPOOL_DEPUTY_ID, is_unit_slot, wire_ams_id};
use crate::error::Error;
use crate::io::{AsyncIo, RawStreamFactory, TimerProvider, TlsConnector};
use crate::mqtt::commands::{RefillQueryResult, RefillReply, RefillRequest, RefillResult};
use crate::types::telemetry::RefillSlot;

use super::hardware::require;
use super::{CommandHandle, PrinterClient};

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
    /// Asks which slots may start a refill group.
    ///
    /// Only slots the printer reports as blocked are listed in the result; see
    /// [`RefillQueryResult`].
    ///
    /// # Errors
    ///
    /// [`Error::ModelMismatch`] without `fun2` bits 25 and 26; [`Error::Timeout`] when no reply
    /// arrives; [`Error::ProtocolViolation`] for a refusal or a reply that isn't a query result;
    /// [`Error::Serialization`] for a reply to this request that doesn't parse.
    pub async fn refill_query(&mut self) -> Result<RefillQueryResult, Error> {
        let handle = self.request_refill_query().await?;
        self.refill_reply(&handle).await?.query_verdict()
    }

    /// Sends the [`refill_query`](Self::refill_query) request without waiting, returning the handle that names it.
    ///
    /// The reply arrives from [`poll_telemetry()`](Self::poll_telemetry) as
    /// [`TelemetryEvent::Command`](super::TelemetryEvent::Command) carrying this handle and the
    /// message. Decode the message with [`RefillReply::from_reply`], then
    /// [`query_verdict()`](RefillReply::query_verdict). The event's
    /// [`CommandOutcome`](super::CommandOutcome) is not the verdict: the reply carries an integer
    /// `result`, which the outcome decoder doesn't read.
    ///
    /// # Errors
    ///
    /// [`Error::ModelMismatch`] without `fun2` bits 25 and 26.
    pub async fn request_refill_query(&mut self) -> Result<CommandHandle, Error> {
        self.require_refill()?;
        self.dispatch(RefillRequest::query).await
    }

    /// Asks which slots may still join a refill group once `to` has been picked.
    ///
    /// # Errors
    ///
    /// As [`refill_query`](Self::refill_query), plus [`Error::InvalidArgument`] for a slot that
    /// isn't an AMS slot or external spool; nothing is published then.
    pub async fn refill_query_next(&mut self, to: RefillSlot) -> Result<RefillQueryResult, Error> {
        let handle = self.request_refill_query_next(to).await?;
        self.refill_reply(&handle).await?.query_verdict()
    }

    /// Sends the [`refill_query_next`](Self::refill_query_next) request without waiting, returning the handle that names it.
    ///
    /// Decode the reply as [`request_refill_query`](Self::request_refill_query) says.
    ///
    /// # Errors
    ///
    /// [`Error::ModelMismatch`] without `fun2` bits 25 and 26, [`Error::InvalidArgument`] for a
    /// slot that isn't an AMS slot or external spool.
    pub async fn request_refill_query_next(
        &mut self,
        to: RefillSlot,
    ) -> Result<CommandHandle, Error> {
        self.require_refill()?;
        let to = self.refill_wire_slot(to)?;
        self.dispatch(|seq| RefillRequest::query_next(to, seq))
            .await
    }

    /// Links `slot` to `to_slot`, making `slot` the chain's head when `as_head`.
    ///
    /// BambuStudio's conventions: `slot == to_slot` with `as_head` opens a new chain on that slot
    /// (see [`refill_create_group`](Self::refill_create_group)), `slot == to_slot` without it
    /// unlinks the slot ([`refill_remove`](Self::refill_remove)), and two slots with `as_head`
    /// false append `to_slot` after `slot`.
    ///
    /// Returns [`RefillResult::Success`] or [`RefillResult::SuccessWithWarning`].
    ///
    /// # Errors
    ///
    /// As [`refill_query_next`](Self::refill_query_next).
    pub async fn refill_edit(
        &mut self,
        slot: RefillSlot,
        to_slot: RefillSlot,
        as_head: bool,
    ) -> Result<RefillResult, Error> {
        let handle = self.request_refill_edit(slot, to_slot, as_head).await?;
        self.refill_reply(&handle).await?.verdict()
    }

    /// Sends the [`refill_edit`](Self::refill_edit) request without waiting, returning the handle that names it.
    ///
    /// The reply arrives from [`poll_telemetry()`](Self::poll_telemetry) as
    /// [`TelemetryEvent::Command`](super::TelemetryEvent::Command) carrying this handle and the
    /// message. Decode the message with [`RefillReply::from_reply`], then
    /// [`verdict()`](RefillReply::verdict). The event's
    /// [`CommandOutcome`](super::CommandOutcome) is not the verdict: the reply carries an integer
    /// `result`, which the outcome decoder doesn't read.
    ///
    /// # Errors
    ///
    /// As [`request_refill_query_next`](Self::request_refill_query_next).
    pub async fn request_refill_edit(
        &mut self,
        slot: RefillSlot,
        to_slot: RefillSlot,
        as_head: bool,
    ) -> Result<CommandHandle, Error> {
        self.require_refill()?;
        let slot = self.refill_wire_slot(slot)?;
        let to_slot = self.refill_wire_slot(to_slot)?;
        self.dispatch(|seq| RefillRequest::edit(slot, to_slot, as_head, seq))
            .await
    }

    /// Creates a refill group headed by `head`, with `members` after it.
    ///
    /// With no members this is the single-slot edit BambuStudio's `CtrlCreateGroup` sends; with
    /// members, the version 1 edit that creates the whole group in one shot.
    ///
    /// # Errors
    ///
    /// As [`refill_edit`](Self::refill_edit).
    pub async fn refill_create_group(
        &mut self,
        head: RefillSlot,
        members: &[RefillSlot],
    ) -> Result<RefillResult, Error> {
        let handle = self.request_refill_create_group(head, members).await?;
        self.refill_reply(&handle).await?.verdict()
    }

    /// Sends the [`refill_create_group`](Self::refill_create_group) request without waiting, returning the handle that names it.
    ///
    /// Decode the reply as [`request_refill_edit`](Self::request_refill_edit) says.
    ///
    /// # Errors
    ///
    /// As [`request_refill_edit`](Self::request_refill_edit).
    pub async fn request_refill_create_group(
        &mut self,
        head: RefillSlot,
        members: &[RefillSlot],
    ) -> Result<CommandHandle, Error> {
        self.require_refill()?;
        if members.is_empty() {
            return self.request_refill_edit(head, head, true).await;
        }
        let head = self.refill_wire_slot(head)?;
        let members = members
            .iter()
            .map(|slot| self.refill_wire_slot(*slot))
            .collect::<Result<alloc_vec::Vec<_>, _>>()?;
        self.dispatch(|seq| RefillRequest::edit_by_queue(head, &members, seq))
            .await
    }

    /// Unlinks `slot` from its refill group.
    ///
    /// # Errors
    ///
    /// As [`refill_edit`](Self::refill_edit).
    pub async fn refill_remove(&mut self, slot: RefillSlot) -> Result<RefillResult, Error> {
        self.refill_edit(slot, slot, false).await
    }

    /// Sends the [`refill_remove`](Self::refill_remove) request without waiting, returning the handle that names it.
    ///
    /// Decode the reply as [`request_refill_edit`](Self::request_refill_edit) says.
    ///
    /// # Errors
    ///
    /// As [`request_refill_edit`](Self::request_refill_edit).
    pub async fn request_refill_remove(
        &mut self,
        slot: RefillSlot,
    ) -> Result<CommandHandle, Error> {
        self.request_refill_edit(slot, slot, false).await
    }

    /// Resets the group whose `RefillInfo` `tag` is `group_tag`.
    ///
    /// BambuStudio's comment says a reset drops the manually added members only. Find the tag in
    /// [`refill_info()`](Self::refill_info) via
    /// [`RefillGroup::tag`](crate::types::RefillGroup::tag).
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] for an empty `group_tag` (BambuStudio refuses it too); otherwise as
    /// [`refill_query`](Self::refill_query).
    pub async fn refill_reset(&mut self, group_tag: &str) -> Result<RefillResult, Error> {
        let handle = self.request_refill_reset(group_tag).await?;
        self.refill_reply(&handle).await?.verdict()
    }

    /// Sends the [`refill_reset`](Self::refill_reset) request without waiting, returning the handle that names it.
    ///
    /// Decode the reply as [`request_refill_edit`](Self::request_refill_edit) says.
    ///
    /// # Errors
    ///
    /// [`Error::ModelMismatch`] without `fun2` bits 25 and 26, [`Error::InvalidArgument`] for an
    /// empty `group_tag`.
    pub async fn request_refill_reset(&mut self, group_tag: &str) -> Result<CommandHandle, Error> {
        self.require_refill()?;
        if group_tag.is_empty() {
            return Err(Error::InvalidArgument(
                "refill_reset: group_tag is empty".into(),
            ));
        }
        self.dispatch(|seq| RefillRequest::reset(group_tag, seq))
            .await
    }

    /// Waits for `handle`'s reply and reads it, a reply that matches but doesn't parse being an [`Error::Serialization`].
    async fn refill_reply(&mut self, handle: &CommandHandle) -> Result<RefillReply, Error> {
        let msg = self.await_reply(handle).await?;
        RefillReply::from_reply(&msg.payload).ok_or_else(|| {
            Error::ProtocolViolation("refill reply did not read as a refill reply".into())
        })?
    }

    /// Refuses unless `fun2` bits 25 and 26 are reported.
    fn require_refill(&self) -> Result<(), Error> {
        let support = self.capabilities().refill_manual_edit_support();
        require(support.is_supported(), || {
            format!("refill groups are not editable on this printer ({support:?})")
        })
    }

    /// Checks `slot` addresses an AMS slot or external spool and spells the A2L-attached AMS Lite as the wire does.
    ///
    /// The A2L-attached AMS Lite's translation to `16` follows the rule for every per-unit
    /// command (`.claude/rules/ams-lite-on-a2l-unit-id.md`); BambuStudio's own id for that unit
    /// in `pos` is unconfirmed.
    fn refill_wire_slot(&self, slot: RefillSlot) -> Result<RefillSlot, Error> {
        let valid = if self.quirks().is_external_spool_id(slot.ams_id) {
            slot.slot_id == 0
                && (slot.ams_id != AMS_EXTERNAL_SPOOL_DEPUTY_ID
                    || self.quirks().physical_nozzle_count() > 1)
        } else {
            is_unit_slot(slot.ams_id, slot.slot_id)
        };
        if !valid {
            return Err(Error::InvalidArgument(
                format!(
                    "refill: ams_id {} slot_id {} is not an AMS slot (ams_id 0..=3, 6 or 16, \
                     32, 33, 128..=135; or an external spool, slot 0)",
                    slot.ams_id, slot.slot_id
                )
                .into(),
            ));
        }
        Ok(RefillSlot::new(wire_ams_id(slot.ams_id), slot.slot_id))
    }
}

#[cfg(not(feature = "std"))]
use alloc::vec as alloc_vec;
#[cfg(feature = "std")]
use std::vec as alloc_vec;
