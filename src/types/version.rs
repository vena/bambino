//! Firmware version information returned by the `get_version` command.

#[cfg(not(feature = "std"))]
use alloc::format;
#[cfg(not(feature = "std"))]
use alloc::string::String;
#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

use serde::Deserialize;

use crate::error::Error;

/// Name of the module carrying the printer's own controller firmware.
pub const OTA_MODULE_NAME: &str = "ota";

fn default_visible() -> bool {
    true
}

/// Hardware or firmware module entry from the printer's expansion bus version database.
#[derive(Debug, Clone, Deserialize)]
pub struct VersionModule {
    /// Marketing product name (e.g. "Bambu Lab X1 Carbon"). Empty if not reported.
    #[serde(default)]
    pub product_name: String,
    /// Internal module name (e.g. "ota", "esp32", "mc", "ams").
    #[serde(default)]
    pub name: String,
    /// Hardware revision string.
    #[serde(default)]
    pub hw_ver: String,
    /// Firmware version string (e.g. "01.09.00.00").
    #[serde(default)]
    pub sw_ver: String,
    /// Module serial number.
    #[serde(default)]
    pub sn: String,
    /// Whether this module shows in user-facing version lists. Defaults to true.
    #[serde(default = "default_visible")]
    pub visible: bool,
    /// Used by older firmware (P1P/P1S/A1) for printer type identification via esp32 module.
    #[serde(default)]
    pub project_name: Option<String>,
    /// Bootloader version.
    #[serde(default)]
    pub loader_ver: Option<String>,
    /// OTA update version.
    #[serde(default)]
    pub ota_ver: Option<String>,
    /// Module flags.
    #[serde(default)]
    pub flag: Option<i32>,
}

/// Typed response from a `get_version` command containing all expansion bus modules.
#[derive(Debug, Clone, Deserialize)]
pub struct VersionInfo {
    /// Command name echoed back (always "get_version").
    #[serde(default)]
    pub command: String,
    /// Sequence ID echoed back from the request.
    #[serde(default)]
    pub sequence_id: String,
    /// All hardware and firmware modules on the expansion bus.
    #[serde(default)]
    pub module: Vec<VersionModule>,
}

impl VersionInfo {
    /// Reads a `get_version` reply out of a report-topic payload.
    ///
    /// Reads the fields under `info`, falling back to the top level, which is where the reply
    /// sits on the wire. Works on the payload of a `TelemetryEvent::Command` message and of a
    /// `TelemetryEvent::Unknown` one (a reply to another client's request) alike.
    ///
    /// - `None`: the payload is not a `get_version` reply (another or no `command`, or not JSON).
    /// - `Some(Err(Error::Serialization(_)))`: it names `get_version` but doesn't parse.
    /// - `Some(Ok(_))`: parsed.
    ///
    /// The `sequence_id` is not checked; matching a reply to a request is the command handle's job.
    #[must_use]
    pub fn from_reply(payload: &[u8]) -> Option<Result<Self, Error>> {
        let value: serde_json::Value = serde_json::from_slice(payload).ok()?;
        let node = value.get("info").unwrap_or(&value);
        let command = crate::mqtt::GetVersionRequest::COMMAND;
        if node.get("command")?.as_str()? != command {
            return None;
        }
        Some(
            serde_json::from_value::<Self>(node.clone())
                .map_err(|e| Error::Serialization(format!("{command} response: {e}").into())),
        )
    }

    /// The module named `name` (e.g. [`OTA_MODULE_NAME`], `"esp32"`, `"mc"`), if reported.
    #[must_use]
    pub fn module(&self, name: &str) -> Option<&VersionModule> {
        self.module.iter().find(|m| m.name == name)
    }

    /// The printer's own firmware version — `module[name == "ota"].sw_ver`.
    ///
    /// The `ota` module is the main controller firmware, which is what version-gated
    /// capabilities are expressed against; the other modules report their own independent
    /// versions (`mc`, `esp32`, per-AMS entries) and are not interchangeable with it. bambuddy
    /// reads the same module for the same purpose (`bambu_mqtt.py`, "Firmware version info
    /// (from info.module[name=\"ota\"].sw_ver)").
    ///
    /// `None` when no `ota` module is present in the response, or its `sw_ver` is empty or
    /// whitespace-only.
    ///
    /// A printer that is still starting can answer `get_version` with an `ota` module whose
    /// `sw_ver` is empty (ha-bambulab, `pybambu/utils.py` `get_sw_version`). Reporting that as a
    /// version would read as `00.00.00.00` in `firmware_at_least` and stop the next prime from
    /// asking again; bambuddy likewise keeps the `ota` version only when it is non-empty
    /// (`bambu_mqtt.py` `_handle_version_info`).
    #[must_use]
    pub fn firmware_version(&self) -> Option<&str> {
        self.module(OTA_MODULE_NAME)
            .map(|m| m.sw_ver.trim())
            .filter(|v| !v.is_empty())
    }
}

/// Wire-level JSON wrapper for the `get_version` response.
#[derive(Debug, Clone, Deserialize)]
#[cfg(test)]
pub(crate) struct GetVersionResponse {
    pub info: VersionInfo,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_version_info_deserialization() {
        let json = r#"{
            "info": {
                "command": "get_version",
                "sequence_id": "10002",
                "module": [
                    {
                        "product_name": "Bambu Lab X1 Carbon",
                        "name": "ota",
                        "hw_ver": "OTA",
                        "sw_ver": "01.09.00.00",
                        "sn": "00M000000000001",
                        "visible": true
                    },
                    {
                        "name": "esp32",
                        "sw_ver": "01.02.03.04",
                        "sn": "00M000000000002"
                    }
                ]
            }
        }"#;

        let resp: GetVersionResponse = serde_json::from_str(json).unwrap();
        let info = resp.info;

        assert_eq!(info.command, "get_version");
        assert_eq!(info.sequence_id, "10002");
        assert_eq!(info.module.len(), 2);

        assert_eq!(info.module[0].product_name, "Bambu Lab X1 Carbon");
        assert_eq!(info.module[0].name, OTA_MODULE_NAME);
        assert_eq!(info.firmware_version(), Some("01.09.00.00"));
        assert_eq!(
            info.module("esp32").map(|m| m.sw_ver.as_str()),
            Some("01.02.03.04")
        );
        assert!(info.module("mc").is_none());
        assert!(info.module[0].visible);

        // Second module uses defaults for missing fields
        assert_eq!(info.module[1].product_name, "");
        assert_eq!(info.module[1].hw_ver, "");
        assert!(info.module[1].visible, "visible should default to true");
    }

    #[test]
    fn test_firmware_version_empty_sw_ver_is_none() {
        // Empty, whitespace-only, and missing `sw_ver` on an `ota` module that is present.
        for json in [
            r#"{"module": [{"name": "ota", "sw_ver": ""}, {"name": "esp32", "sw_ver": "01.02.03.04"}]}"#,
            r#"{"module": [{"name": "ota", "sw_ver": "  "}]}"#,
            r#"{"module": [{"name": "ota"}]}"#,
        ] {
            let info: VersionInfo = serde_json::from_str(json).unwrap();
            assert!(info.module(OTA_MODULE_NAME).is_some());
            assert_eq!(info.firmware_version(), None, "{json}");
        }
    }

    #[test]
    fn test_version_info_empty_modules() {
        let json = r#"{
            "command": "get_version",
            "sequence_id": "10002"
        }"#;

        let info: VersionInfo = serde_json::from_str(json).unwrap();
        assert!(info.module.is_empty());
    }

    #[test]
    fn test_version_module_visible_false() {
        let json = r#"{
            "name": "internal",
            "sw_ver": "1.0.0",
            "visible": false
        }"#;

        let module: VersionModule = serde_json::from_str(json).unwrap();
        assert!(!module.visible);
    }
}
