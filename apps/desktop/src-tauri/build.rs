//! With the `shell` feature: builds the Tauri context and the permissions of the app's own
//! commands, and refuses a release build whose updater key is still the placeholder. Without
//! it, nothing.

/// Each command gets an `allow-` permission, and a window may call only those its capability
/// names.
#[cfg(feature = "shell")]
const COMMANDS: &[&str] = &[
    "session",
    "sync_status",
    "authority_desk",
    "my_section",
    "open_source",
    "this_pc",
    "pin_authority",
    "readiness_detail",
    "final_polish",
    "decide_suggestion",
    "release_bid",
    "alerts_delivery",
    "pilot_metrics",
    "heritage_search",
    "update_requirement_status",
    "attach_evidence",
    "log_missing_item",
    "set_section_publishable",
];

#[cfg(feature = "shell")]
const PLACEHOLDER_UPDATER_KEY: &str = "REPLACE-WITH-THE-RELEASE-UPDATER-PUBLIC-KEY";
#[cfg(feature = "shell")]
const PLACEHOLDER_UPDATER_ENDPOINT: &str = "updates.kotev.invalid";

#[cfg(feature = "shell")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = std::fs::read_to_string("tauri.conf.json")?;
    if std::env::var("PROFILE").as_deref() == Ok("release") {
        if config.contains(PLACEHOLDER_UPDATER_KEY) {
            return Err("tauri.conf.json still holds the placeholder updater key: set the release key".into());
        }
        if config.contains(PLACEHOLDER_UPDATER_ENDPOINT) {
            return Err("tauri.conf.json still holds the placeholder updater endpoint: set the release URL".into());
        }
    }
    let manifest = tauri_build::AppManifest::new().commands(COMMANDS);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))?;
    Ok(())
}

#[cfg(not(feature = "shell"))]
fn main() {}
