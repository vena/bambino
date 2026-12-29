//! # Client-Scoped Capabilities
//!
//! [`Capabilities`] answers "can this printer do X" with the client's own cached telemetry
//! already supplied.
//!
//! A [`ModelQuirks`] method that depends on what the machine
//! reported takes a [`QuirkContext`]. That is what keeps a single answer to each question — a
//! caller cannot get a stale reading by forgetting to compose the report, because the context is
//! required. The cost is that every such call needs a context built and threaded in, and the
//! obvious call (`client.quirks().foo(..)`) makes the caller assemble it.
//!
//! This view removes that cost: it holds the model's quirks alongside a context built from the
//! client's cache, so `client.telemetry().capabilities().supports_ams_remote_drying()` takes no arguments
//! and cannot be given the wrong ones.
//!
//! **Only context-taking quirks are forwarded here.** Everything a model answers on its own —
//! build volume, fan layout, camera protocol — stays on
//! [`PrinterClient::quirks()`](crate::client::PrinterClient::quirks), where no telemetry could change
//! the answer and a bare `&'static ModelQuirks` is the honest shape. The one exception is
//! [`external_storage_support`](Capabilities::external_storage_support), which takes no context
//! and is here as the pair of `internal_storage_support`, which does.
//!
//! The context is a snapshot taken when the view is created. It reflects what the client had
//! cached at that moment, so a `Capabilities` held across a
//! [`poll_telemetry()`](crate::client::PrinterClient::poll_telemetry) goes stale — build a fresh one per
//! question rather than storing it.

use crate::quirks::{ModelQuirks, QuirkContext, Support};
use crate::types::control::{LedNode, XcamModule};
use crate::types::telemetry::{bits, hex_bit};

/// Capability answers for one printer, with its cached telemetry already supplied.
///
/// Created by [`Telemetry::capabilities()`](crate::client::Telemetry::capabilities). See the
/// [module docs](self) for what is and isn't forwarded here.
#[derive(Clone, Copy)]
pub struct Capabilities<'a> {
    quirks: &'static ModelQuirks,
    context: QuirkContext<'a>,
}

impl<'a> Capabilities<'a> {
    /// Builds a view over a model's quirks and a context.
    pub(crate) fn new(quirks: &'static ModelQuirks, context: QuirkContext<'a>) -> Self {
        Self { quirks, context }
    }

    /// The context these answers are resolved against.
    ///
    /// Useful for asking the same question of a different model, or for seeing which inputs were
    /// actually available — an answer resolved with `firmware: None` rests on a model rule
    /// rather than on anything the printer said.
    #[must_use]
    pub fn context(&self) -> &QuirkContext<'a> {
        &self.context
    }

    /// The underlying model quirks, for the capabilities that take no context.
    #[must_use]
    pub fn quirks(&self) -> &'static ModelQuirks {
        self.quirks
    }

    /// Whether this printer honors `ams_filament_drying` sent over MQTT.
    ///
    /// Resolves the printer's reported `fun2` bit 5 against the model's own rules — never
    /// supported on A1/A1 Mini, P1P/P1S and X1/X1C, firmware-gated on
    /// H2D/H2D Pro/H2S/H2C/H3C/P2S/P3C/X2D,
    /// always on A2L, assumed allowed elsewhere. See
    /// [`ModelQuirks::ams_remote_drying_support`]
    /// for the sourcing.
    ///
    /// **Gate UI on this rather than on a model check.** It is the same value
    /// [`DryingCycle::send`](crate::client::DryingCycle::send) tests, so a control offered on the
    /// strength of it will not then be refused.
    ///
    /// On a firmware-gated model an unread version does **not** deny the capability — it falls
    /// back to the model's answer, and only a version actually read and found older refuses.
    /// [`connect_mqtt()`](crate::client::PrinterClient::connect_mqtt) and
    /// [`connect_all()`](crate::client::PrinterClient::connect_all) fetch the version for you, so a
    /// normally-connected client has it; a caller relying on lazy connection gets the
    /// model-rule answer instead.
    #[must_use]
    pub fn supports_ams_remote_drying(&self) -> bool {
        self.quirks
            .ams_remote_drying_support(&self.context)
            .is_supported()
    }

    /// Remote-drying support with its provenance attached.
    ///
    /// The same answer as [`supports_ams_remote_drying`](Self::supports_ams_remote_drying), plus
    /// whether it came from the printer ([`Support::Reported`]), from its firmware version or a
    /// model rule ([`Support::Inferred`]), or is the default because nothing was known yet
    /// ([`Support::Assumed`]). Use it to tell "this printer can't" from "ask again once
    /// connected".
    #[must_use]
    pub fn ams_remote_drying_support(&self) -> Support {
        self.quirks.ams_remote_drying_support(&self.context)
    }

    /// Whether an AMS drying cycle can run while a print is in progress.
    ///
    /// Strictly narrower than [`supports_ams_remote_drying`](Self::supports_ams_remote_drying),
    /// and defaults to `false` when the firmware version is unknown — except on X2D and A2L,
    /// whose earliest firmware already has the feature, so they report `true` before
    /// `get_version()` completes. See
    /// [`ModelQuirks::ams_drying_while_printing_support`] for the sourcing.
    #[must_use]
    pub fn supports_ams_drying_while_printing(&self) -> bool {
        self.quirks
            .ams_drying_while_printing_support(&self.context)
            .is_supported()
    }

    /// Drying-while-printing support with its provenance attached.
    ///
    /// The same answer as
    /// [`supports_ams_drying_while_printing`](Self::supports_ams_drying_while_printing).
    #[must_use]
    pub fn ams_drying_while_printing_support(&self) -> Support {
        self.quirks.ams_drying_while_printing_support(&self.context)
    }

    /// Port-6000 file tunnel support — see [`ModelQuirks::file_tunnel_support`].
    ///
    /// Gate [`PrinterClient::file_tunnel`](crate::client::PrinterClient::file_tunnel) and anything
    /// built on it on this; an `Assumed(true)` printer may still fail the handshake, which is the
    /// signal to use FTPS instead.
    #[must_use]
    pub fn file_tunnel_support(&self) -> Support {
        self.quirks.file_tunnel_support(&self.context)
    }

    /// Whether the printer has the light `node` — see [`ModelQuirks::light_support`].
    ///
    /// `Assumed(true)` until a full status report has listed the printer's lights.
    #[must_use]
    pub fn light_support(&self, node: LedNode) -> Support {
        self.quirks.light_support(node, &self.context)
    }

    /// Prompt sound support — see [`ModelQuirks::prompt_sound_support`].
    #[must_use]
    pub fn prompt_sound_support(&self) -> Support {
        self.quirks.prompt_sound_support(&self.context)
    }

    /// Step-loss auto-recovery support — see [`ModelQuirks::auto_recovery_support`].
    #[must_use]
    pub fn auto_recovery_support(&self) -> Support {
        self.quirks.auto_recovery_support(&self.context)
    }

    /// AMS Filament Backup support — see [`ModelQuirks::filament_backup_support`].
    #[must_use]
    pub fn filament_backup_support(&self) -> Support {
        self.quirks.filament_backup_support(&self.context)
    }

    /// Filament tangle detection support — see [`ModelQuirks::filament_tangle_detect_support`].
    #[must_use]
    pub fn filament_tangle_detect_support(&self) -> Support {
        self.quirks.filament_tangle_detect_support(&self.context)
    }

    /// On/off nozzle blob detection support — see [`ModelQuirks::nozzle_blob_detect_support`].
    #[must_use]
    pub fn nozzle_blob_detect_support(&self) -> Support {
        self.quirks.nozzle_blob_detect_support(&self.context)
    }

    /// Smart nozzle blob detection support — see [`ModelQuirks::smart_nozzle_blob_detect_support`].
    #[must_use]
    pub fn smart_nozzle_blob_detect_support(&self) -> Support {
        self.quirks.smart_nozzle_blob_detect_support(&self.context)
    }

    /// Non-visual air-printing detection support — see [`ModelQuirks::air_print_detect_support`].
    #[must_use]
    pub fn air_print_detect_support(&self) -> Support {
        self.quirks.air_print_detect_support(&self.context)
    }

    /// End-of-print air purification support — see [`ModelQuirks::air_purification_support`].
    #[must_use]
    pub fn air_purification_support(&self) -> Support {
        self.quirks.air_purification_support(&self.context)
    }

    /// Door-open check support — see [`ModelQuirks::door_open_check_support`].
    #[must_use]
    pub fn door_open_check_support(&self) -> Support {
        self.quirks.door_open_check_support(&self.context)
    }

    /// Door-open check slow-down mode support — see [`ModelQuirks::door_open_check_slow_down_support`].
    #[must_use]
    pub fn door_open_check_slow_down_support(&self) -> Support {
        self.quirks.door_open_check_slow_down_support(&self.context)
    }

    /// Non-visual air-printing detection (`air_printing_detection`) support — see [`ModelQuirks::non_visual_air_print_detect_support`].
    #[must_use]
    pub fn non_visual_air_print_detect_support(&self) -> Support {
        self.quirks
            .non_visual_air_print_detect_support(&self.context)
    }

    /// Idle heating protection support — see [`ModelQuirks::idle_heating_protection_support`].
    #[must_use]
    pub fn idle_heating_protection_support(&self) -> Support {
        self.quirks.idle_heating_protection_support(&self.context)
    }

    /// Per-job flow dynamics (pressure advance) calibration support — see [`ModelQuirks::pa_calibration_support`].
    #[must_use]
    pub fn pa_calibration_support(&self) -> Support {
        self.quirks.pa_calibration_support(&self.context)
    }

    /// Auto mode for per-job flow dynamics calibration — see [`ModelQuirks::pa_calibration_auto_support`].
    #[must_use]
    pub fn pa_calibration_auto_support(&self) -> Support {
        self.quirks.pa_calibration_auto_support(&self.context)
    }

    /// Internal storage (`emmc`) — see [`ModelQuirks::internal_storage_support`].
    #[must_use]
    pub fn internal_storage_support(&self) -> Support {
        self.quirks.internal_storage_support(&self.context)
    }

    /// External storage — see [`ModelQuirks::external_storage_support`].
    #[must_use]
    pub fn external_storage_support(&self) -> Support {
        self.quirks.external_storage_support()
    }

    /// File-tunnel reads of internal-storage models — see [`ModelQuirks::internal_model_read_support`].
    #[must_use]
    pub fn internal_model_read_support(&self) -> Support {
        self.quirks.internal_model_read_support(&self.context)
    }

    /// Per-job PA profile mode support — see [`ModelQuirks::pa_mode_support`].
    #[must_use]
    pub fn pa_mode_support(&self) -> Support {
        self.quirks.pa_mode_support(&self.context)
    }

    /// Stored PA (K-value) profile selection for a loaded filament — see [`ModelQuirks::k_profile_selection_support`].
    #[must_use]
    pub fn k_profile_selection_support(&self) -> Support {
        self.quirks.k_profile_selection_support(&self.context)
    }

    /// Whether the printer reports its AMS refill groups as `print.RefillInfo`, with its provenance.
    ///
    /// Reported by `fun2` bit 25 only, BambuStudio's switch to `RefillVersion::RefillInfo`
    /// (`DeviceManager.cpp`, `parse_new_info`). No model rule exists, so nothing reported means
    /// `Assumed(false)`, always the case on P1 and A1, which send no `fun2`. Single-source.
    #[must_use]
    pub fn refill_info_support(&self) -> Support {
        match self.fun2_bit(bits::FUN2_REFILL_INFO_BIT) {
            Some(reported) => Support::Reported(reported),
            None => Support::Assumed(false),
        }
    }

    /// Whether the refill groups may be read through the `refill` command and edited, with its provenance.
    ///
    /// Reported by `fun2` bits 25 and 26 together: BambuStudio's `IsSupportManualEdit` is
    /// `RefillInfo` version (bit 25) and the manual-edit bit (26), and every `refill` command it
    /// sends, queries included, sits behind it. Nothing reported means `Assumed(false)`.
    /// This is what gates [`PrinterClient::refill_query`](crate::client::PrinterClient::refill_query)
    /// and the other `refill_*` methods.
    #[must_use]
    pub fn refill_manual_edit_support(&self) -> Support {
        match (
            self.fun2_bit(bits::FUN2_REFILL_INFO_BIT),
            self.fun2_bit(bits::FUN2_REFILL_MANUAL_EDIT_BIT),
        ) {
            (Some(info), Some(edit)) => Support::Reported(info && edit),
            _ => Support::Assumed(false),
        }
    }

    /// Whether the printer takes a slot's colour from `ams_filament_setting`'s `cols`/`ctype`, with its provenance.
    ///
    /// Reported by `fun2` bit 23 only (BambuStudio `is_support_filament_manual_multi_color`,
    /// bambuddy `manual_multi_color`). Such a printer keeps the slot's old colour when it gets
    /// `tray_color` alone, so
    /// [`PrinterClient::set_tray_filament`](crate::client::PrinterClient::set_tray_filament) adds
    /// the two fields when this is supported. Nothing reported means `Assumed(false)`.
    #[must_use]
    pub fn manual_multi_color_support(&self) -> Support {
        match self.fun2_bit(bits::FUN2_MANUAL_MULTI_COLOR_BIT) {
            Some(reported) => Support::Reported(reported),
            None => Support::Assumed(false),
        }
    }

    /// Whether the printer supports what BambuStudio calls timelapse memory, with its provenance.
    ///
    /// Reported by `fun2` bit 36, else by `flag3` bit 20: BambuStudio reads both into
    /// `is_support_timelapse_memory`, `fun2` last (`DeviceManager.cpp`). Its send dialog forces
    /// timelapse off on a bed-slinger (A1, A1 mini, A2L) without this. Nothing reported means
    /// `Assumed(false)`. Informational: `start_print` sends
    /// [`PrintJobConfig::timelapse`](crate::mqtt::commands::PrintJobConfig::timelapse) as given.
    #[must_use]
    pub fn timelapse_memory_support(&self) -> Support {
        self.fun2_bit(bits::FUN2_TIMELAPSE_MEMORY_BIT)
            .or_else(|| Some(self.context.flag3? & bits::FLAG3_TIMELAPSE_MEMORY != 0))
            .map_or(Support::Assumed(false), Support::Reported)
    }

    /// Whether filament settings can be edited while a print runs, with its provenance.
    ///
    /// Reported by `flag3` bit 3 only, BambuStudio's `is_support_filament_setting_inprinting`
    /// (`DeviceManager.cpp`). Without it, its material dialog is disabled for every slot, external
    /// spools included, while a print runs or is paused. No `flag3` reported means
    /// `Assumed(false)`, BambuStudio's default. Single-source.
    ///
    /// Informational: it doesn't predict the printer's answer for a given slot, and
    /// [`PrinterClient::set_tray_filament`](crate::client::PrinterClient::set_tray_filament)
    /// doesn't check it. The slot feeding the running print can still refuse a setting when this
    /// is supported, and `Assumed(false)` doesn't show that a setting would be refused. See
    /// `reference/05_materials_ams.md` ("When `ams_filament_setting` Is Refused").
    #[must_use]
    pub fn filament_setting_while_printing_support(&self) -> Support {
        match self.context.flag3 {
            Some(flag3) => {
                Support::Reported(flag3 & bits::FLAG3_FILAMENT_SETTING_WHILE_PRINTING != 0)
            }
            None => Support::Assumed(false),
        }
    }

    /// One `fun2` bit, `None` while the printer has reported no `fun2`.
    fn fun2_bit(&self, bit: u32) -> Option<bool> {
        hex_bit(self.context.fun2?, bit)
    }

    /// Camera detector support — see [`ModelQuirks::xcam_module_support`].
    #[must_use]
    pub fn xcam_module_support(&self, module: XcamModule) -> Support {
        self.quirks.xcam_module_support(module, &self.context)
    }
}

impl core::fmt::Debug for Capabilities<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // `ModelQuirks` is not Debug, and the useful content is the resolved answers plus
        // the inputs they came from.
        f.debug_struct("Capabilities")
            .field("context", &self.context)
            .field(
                "ams_remote_drying_support",
                &self.ams_remote_drying_support(),
            )
            .field(
                "ams_drying_while_printing_support",
                &self.ams_drying_while_printing_support(),
            )
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::PrinterModel;

    fn caps(fun2: Option<&str>) -> Capabilities<'_> {
        Capabilities::new(
            PrinterModel::H2D.quirks(),
            QuirkContext::empty().with_fun2(fun2),
        )
    }

    /// `fun2` bit 25 alone: `1 << 25` is `0x2000000`.
    const BIT_25: &str = "2000000";
    /// `fun2` bits 25 and 26: `(1 << 25) | (1 << 26)` is `0x6000000`.
    const BITS_25_26: &str = "6000000";
    /// `fun2` bit 26 alone: `1 << 26` is `0x4000000`.
    const BIT_26: &str = "4000000";

    #[test]
    fn test_refill_support_is_assumed_off_without_fun2() {
        let caps = caps(None);
        assert_eq!(caps.refill_info_support(), Support::Assumed(false));
        assert_eq!(caps.refill_manual_edit_support(), Support::Assumed(false));
    }

    /// The `fun2` ha-bambulab's `MOCK-H3C.json` and `MOCK-P3C.json` carry; nibble 6 is `F`, so
    /// bits 24 to 27 are all set.
    #[test]
    fn test_refill_support_from_the_captured_fun2() {
        let caps = caps(Some("19F833B7F"));
        assert_eq!(caps.refill_info_support(), Support::Reported(true));
        assert_eq!(caps.refill_manual_edit_support(), Support::Reported(true));
    }

    #[test]
    fn test_manual_multi_color_support_reads_fun2_bit_23() {
        for (fun2, expected) in [
            (None, Support::Assumed(false)),
            (Some("800000"), Support::Reported(true)),
            (Some("400000"), Support::Reported(false)),
            // ha-bambulab's `MOCK-H3C.json` and `MOCK-P3C.json`.
            (Some("19F833B7F"), Support::Reported(true)),
        ] {
            assert_eq!(
                caps(fun2).manual_multi_color_support(),
                expected,
                "{fun2:?}"
            );
        }
    }

    /// `fun2` bit 36 wins over `flag3` bit 20, which answers only when `fun2` is absent.
    #[test]
    fn test_timelapse_memory_support_reads_fun2_then_flag3() {
        const FLAG3_BIT_20: u32 = 0x10_0000;
        for (fun2, flag3, expected) in [
            (None, None, Support::Assumed(false)),
            // open-bamboo-networking's X2D on 01.03.00.00, then on 01.02.00.00.
            (Some("10000B7B77"), None, Support::Reported(true)),
            (Some("B7B77"), None, Support::Reported(false)),
            (Some("B7B77"), Some(FLAG3_BIT_20), Support::Reported(false)),
            (None, Some(FLAG3_BIT_20), Support::Reported(true)),
            // `tests/mocks/P1S.json`.
            (None, Some(90767), Support::Reported(false)),
        ] {
            let caps = Capabilities::new(
                PrinterModel::X2D.quirks(),
                QuirkContext::empty().with_fun2(fun2).with_flag3(flag3),
            );
            assert_eq!(
                caps.timelapse_memory_support(),
                expected,
                "{fun2:?} {flag3:?}"
            );
        }
    }

    #[test]
    fn test_filament_setting_while_printing_support_reads_flag3_bit_3() {
        for (flag3, expected) in [
            (None, Support::Assumed(false)),
            // `tests/mocks/P1S.json`, then the same value with bit 3 clear.
            (Some(90767), Support::Reported(true)),
            (Some(90759), Support::Reported(false)),
            (Some(0x8), Support::Reported(true)),
        ] {
            let caps = Capabilities::new(
                PrinterModel::P1S.quirks(),
                QuirkContext::empty().with_flag3(flag3),
            );
            assert_eq!(
                caps.filament_setting_while_printing_support(),
                expected,
                "{flag3:?}"
            );
        }
    }

    #[test]
    fn test_refill_support_reads_fun2_bits_25_and_26() {
        let both = caps(Some(BITS_25_26));
        assert_eq!(both.refill_info_support(), Support::Reported(true));
        assert_eq!(both.refill_manual_edit_support(), Support::Reported(true));

        // BambuStudio's `IsSupportManualEdit` needs the RefillInfo version as well.
        let info_only = caps(Some(BIT_25));
        assert_eq!(info_only.refill_info_support(), Support::Reported(true));
        assert_eq!(
            info_only.refill_manual_edit_support(),
            Support::Reported(false)
        );
        let edit_only = caps(Some(BIT_26));
        assert_eq!(edit_only.refill_info_support(), Support::Reported(false));
        assert_eq!(
            edit_only.refill_manual_edit_support(),
            Support::Reported(false)
        );
        // Some other bit set, neither of these.
        let neither = caps(Some("20"));
        assert_eq!(neither.refill_info_support(), Support::Reported(false));
        assert_eq!(
            neither.refill_manual_edit_support(),
            Support::Reported(false)
        );
    }
}
