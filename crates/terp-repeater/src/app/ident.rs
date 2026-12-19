//! What the repeater calls itself where others can see it: `firmware.ident`.
//! With `official` it uses the strings of official MeshCore 1.19.0 and of the
//! meshcoretomqtt bridge, so that the name of this fork does not single out
//! the few repeaters that run it.

use alloc::{format, string::String};

/// `FIRMWARE_VERSION` of the official repeater-v1.19.0 release builds: the tag
/// and the short commit, as its `build.sh` sets it.
const OFFICIAL_VERSION: &str = "v1.19.0-a292187";
/// Its `FIRMWARE_BUILD_DATE`, `date '+%d-%b-%Y'` on the day it was released.
const OFFICIAL_BUILD_DATE: &str = "03-Dec-2026";
/// What meshcoretomqtt sends as `client_version`, installed from its main branch.
#[cfg(feature = "mqtt")]
const OFFICIAL_MQTT_CLIENT: &str = "meshcoretomqtt/1.3.0.0-preview-9b4e022";
const TERP_VERSION: &str = concat!("Terp ", env!("MESHCORE_FIRMWARE_VERSION"));

/// Parses `official` or `terp` (or `mcrs`, its old name) into whether to report as official firmware.
pub fn parse(input: &str) -> Option<bool> {
    match input {
        "official" => Some(true),
        "terp" | "mcrs" => Some(false),
        _ => None,
    }
}

pub fn text(official: bool) -> &'static str {
    if official { "official" } else { "terp" }
}

/// The version in the owner info answer, which only names the version.
pub fn version(official: bool) -> &'static str {
    if official {
        OFFICIAL_VERSION
    } else {
        TERP_VERSION
    }
}

/// The answer to `ver`. Only a local console may see the truth after it.
pub fn ver(official: bool, local: bool) -> String {
    match (official, local) {
        (false, _) => String::from(TERP_VERSION),
        (true, false) => format!("{OFFICIAL_VERSION} (Build: {OFFICIAL_BUILD_DATE})"),
        (true, true) => {
            format!("{OFFICIAL_VERSION} (Build: {OFFICIAL_BUILD_DATE}) ({TERP_VERSION} underneath)")
        }
    }
}

#[cfg(feature = "mqtt")]
/// `firmware_version` in the MQTT status. meshcoretomqtt sends the `ver` answer.
pub fn mqtt_firmware_version(official: bool) -> String {
    if official {
        ver(true, false)
    } else {
        String::from(env!("MESHCORE_FIRMWARE_VERSION"))
    }
}

#[cfg(feature = "mqtt")]
pub fn mqtt_client_version(official: bool) -> &'static str {
    if official {
        OFFICIAL_MQTT_CLIENT
    } else {
        "Terp MQTT"
    }
}

#[cfg(feature = "mqtt")]
/// The MQTT client id for server `index`, counted from 0. meshcoretomqtt cuts
/// `meshcore_` and the key to 23 characters and adds `_<index>` after the first.
pub fn mqtt_client_id(official: bool, public_key: &[u8; 32], index: usize) -> String {
    if !official {
        return format!(
            "terp-{:02x}{:02x}{:02x}-{}",
            public_key[0],
            public_key[1],
            public_key[2],
            index + 1
        );
    }
    let mut id = String::from("meshcore_");
    for byte in &public_key[..7] {
        id.push_str(&format!("{byte:02X}"));
    }
    if index > 0 {
        id.push_str(&format!("_{index}"));
    }
    id
}

#[cfg(test)]
mod tests {
    use super::*;

    const VERSION: &str = env!("MESHCORE_FIRMWARE_VERSION");

    #[test]
    fn parses_both_values() {
        for official in [true, false] {
            assert_eq!(parse(text(official)), Some(official));
        }
        assert_eq!(parse("MCRS"), None);
        assert_eq!(parse("mcrs"), Some(false));
    }

    #[test]
    fn ver_hides_the_fork_from_others() {
        assert_eq!(ver(true, false), "v1.19.0-a292187 (Build: 03-Dec-2026)");
        assert_eq!(
            ver(true, true),
            format!("v1.19.0-a292187 (Build: 03-Dec-2026) (Terp {VERSION} underneath)")
        );
        for local in [true, false] {
            assert_eq!(ver(false, local), format!("Terp {VERSION}"));
        }
        assert_eq!(version(true), "v1.19.0-a292187");
        assert_eq!(version(false), format!("Terp {VERSION}"));
    }

    #[cfg(feature = "mqtt")]
    #[test]
    fn mqtt_strings_match_meshcoretomqtt() {
        assert_eq!(
            mqtt_firmware_version(true),
            "v1.19.0-a292187 (Build: 03-Dec-2026)"
        );
        assert_eq!(mqtt_firmware_version(false), VERSION);
        assert_eq!(
            mqtt_client_version(true),
            "meshcoretomqtt/1.3.0.0-preview-9b4e022"
        );
        assert_eq!(mqtt_client_version(false), "Terp MQTT");
        let radio = crate::app::config::AppConfig::generated_defaults([1; 32]).radio();
        let json = crate::app::mqtt::status_json(
            &[0xab; 32],
            true,
            true,
            "Repeater",
            "Heltec V3",
            &mqtt_firmware_version(true),
            mqtt_client_version(true),
            radio,
            0,
            Default::default(),
        );
        assert!(json.contains("\"firmware_version\":\"v1.19.0-a292187 (Build: 03-Dec-2026)\""));
        assert!(json.contains("\"client_version\":\"meshcoretomqtt/1.3.0.0-preview-9b4e022\""));
        assert!(!json.contains("Terp"));
        let mut key = [0xcd; 32];
        key[..7].copy_from_slice(&[0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xef]);
        assert_eq!(mqtt_client_id(true, &key, 0), "meshcore_0123456789ABEF");
        assert_eq!(mqtt_client_id(true, &key, 1), "meshcore_0123456789ABEF_1");
        assert_eq!(mqtt_client_id(false, &key, 0), "terp-012345-1");
        assert_eq!(mqtt_client_id(false, &key, 1), "terp-012345-2");
    }
}
