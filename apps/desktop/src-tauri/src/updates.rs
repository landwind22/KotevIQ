//! New versions of KotevIQ (ADR-0063): what the window is told, and the rules a release channel
//! and an update must meet. The shell asks the updater plugin and installs what it returns.

use serde::Serialize;

/// The update server's address in `tauri.conf.json` until a release names a real one.
const NO_SERVER: &str = "updates.kotev.invalid";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateState {
    /// This build names no update server. Whoever looks after the PC installs new versions.
    NoServer,
    UpToDate,
    Available,
    /// The new version is in place and runs from the next start.
    Installed,
}

/// The version that runs, and the one on offer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UpdateView {
    pub state: UpdateState,
    pub current_version: &'static str,
    pub version: Option<String>,
}

impl UpdateView {
    pub const fn without_an_offer(state: UpdateState) -> Self {
        Self { state, current_version: env!("CARGO_PKG_VERSION"), version: None }
    }

    pub const fn with(state: UpdateState, version: String) -> Self {
        Self { state, current_version: env!("CARGO_PKG_VERSION"), version: Some(version) }
    }
}

/// Whether the updater settings of this build name a server to ask.
pub fn names_a_server(updater_settings: Option<&serde_json::Value>) -> bool {
    let endpoints = updater_settings.and_then(|settings| settings.get("endpoints")).and_then(|list| list.as_array());
    endpoints.is_some_and(|list| {
        !list.is_empty() && list.iter().all(|url| url.as_str().is_some_and(|url| !url.contains(NO_SERVER)))
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn b8_a_build_with_the_placeholder_address_asks_no_server() {
        let committed: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert!(!names_a_server(committed.pointer("/plugins/updater")));
        assert!(!names_a_server(None));
        assert!(!names_a_server(Some(&json!({ "endpoints": [] }))));
        assert!(names_a_server(Some(&json!({ "endpoints": ["https://updates.example.org/{{target}}"] }))));
    }

    /// The server's reply is not signed. Without this setting it could give an old, genuine
    /// installer a new version number, and bring back a fault that was already fixed.
    #[test]
    fn b8_an_update_must_carry_a_signature_that_names_its_version() {
        let committed: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(committed.pointer("/plugins/updater/requireSignedVersion"), Some(&json!(true)));
        for danger in ["allowDowngrades", "dangerousInsecureTransportProtocol", "dangerousAcceptInvalidCerts"] {
            assert_eq!(committed.pointer(&format!("/plugins/updater/{danger}")), None, "{danger}");
        }
    }
}
