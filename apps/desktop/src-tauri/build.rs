//! Validates `tauri.conf.json` (and any `TAURI_CONFIG` override) structurally on every build,
//! and with the `shell` feature builds the Tauri context, command permissions, and release
//! updater signing gate.

/// Each command gets an `allow-` permission, and a window may call only those its capability
/// names.
#[cfg(feature = "shell")]
const COMMANDS: &[&str] = &[
    "session",
    "sync_status",
    "authority_desk",
    "my_section",
    "open_source",
    "render_source_crop",
    "this_pc",
    "pin_authority",
    "first_recovery_kit",
    "start_organisation",
    "work_pack_place",
    "choose_work_pack_folder",
    "readiness_detail",
    "final_polish",
    "decide_suggestion",
    "change_trace",
    "draft_suggestion",
    "take_back_suggestion",
    "release_bid",
    "review_release",
    "save_bid_pack",
    "alerts_delivery",
    "notification_settings",
    "save_notification_settings",
    "pilot_metrics",
    "heritage_folders",
    "heritage_search",
    "offered_passages",
    "offer_passage",
    "withdraw_offer",
    "update_requirement_status",
    "attach_evidence",
    "log_missing_item",
    "request_missing_item",
    "waive_missing_item",
    "move_requirement",
    "set_milestone",
    "set_section_publishable",
    "operations_overview",
    "confirm_or_change_deadline",
    "interrogate_tender",
    "export_calendar_ics",
    "export_audit_log",
    "save_heritage_folder",
    "remove_heritage_folder",
    "run_heritage_index",
    "record_outcome",
    "toggle_critical_flag",
    "app_lock_action",
    "choose_tender_files",
    "ingest_tender_file",
    "with_authority_visible",
    "set_with_authority_visible",
    "organisation_names",
    "set_organisation_names",
    "draft_win_themes",
    "layout_check",
    "installed_library",
    "install_library_file",
    "check_library_update",
    "search_mail_archive",
    "submission_quality",
    "winning_history",
    "add_past_tender",
    "proven_set",
    "save_proven_set_item",
    "hand_over_proven_set",
    "proven_set_archive",
    "override_requirement",
    "set_bid_rules",
    "rule_on_gate",
    "rule_on_counting",
    "raise_doubt",
    "settle_doubt",
    "allow_reuse",
    "rate_heritage_match",
    "save_blind_pack",
    "read_blind_sheet",
    "import_eval_report",
    "export_analytics_bundle",
    "mode_b_status",
    "configure_mode_b",
    "preview_online_draft",
    "generate_online_draft",
    "list_workpacks",
    "sync_workpack",
    "publish_section_version",
    "download_section_version",
    "create_workpack",
    "section_owners",
    "set_section_owners",
    "join_workpack",
    "recover_keys",
    "next_recovery_kit",
    "change_recovery_kit",
    "rewrite_recovery_grants",
    "take_over_proposal",
    "take_over",
    "rotate_key",
    "hand_over",
    "my_in_app_alerts",
    "request_early_shred",
    "reanchor",
    "directory_view",
    "add_directory_device",
    "mark_directory_inactive",
    "sign_directory",
    "deliver_keys",
    "confirm_repin",
    "wipe_heritage_index",
    "pinned_authority_code",
    "key_ring_view",
    "revoke_key",
    "reassign_key",
    "rename_key",
    "destroy_local_data",
    "install_licence_file",
    "licence",
    "diagnostic_log",
    "check_for_update",
    "install_update",
    "replace_authority_pc",
    "sms_enabled",
    "set_sms_enabled",
    "standby_pc",
    "set_standby_pc",
    "notification_routes",
    "save_notification_routes",
    "test_notification_route",
    "check_sms_health",
];

#[cfg(feature = "shell")]
const PLACEHOLDER_UPDATER_KEY: &str = "REPLACE-WITH-THE-RELEASE-UPDATER-PUBLIC-KEY";
#[cfg(feature = "shell")]
const PLACEHOLDER_UPDATER_ENDPOINT: &str = "updates.kotev.invalid";

#[cfg(feature = "shell")]
fn updater_section(json: &serde_json::Value) -> Option<&serde_json::Value> {
    json.get("plugins")?.get("updater")
}

#[cfg(feature = "shell")]
fn effective_pubkey(base: &serde_json::Value, override_val: Option<&serde_json::Value>) -> Option<String> {
    override_val
        .and_then(updater_section)
        .and_then(|u| u.get("pubkey"))
        .or_else(|| updater_section(base).and_then(|u| u.get("pubkey")))
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

#[cfg(feature = "shell")]
fn effective_endpoints(base: &serde_json::Value, override_val: Option<&serde_json::Value>) -> Vec<String> {
    override_val
        .and_then(updater_section)
        .and_then(|u| u.get("endpoints"))
        .or_else(|| updater_section(base).and_then(|u| u.get("endpoints")))
        .and_then(serde_json::Value::as_array)
        .map_or_default(|arr| {
            arr.iter()
                .filter_map(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        })
}

#[cfg(feature = "shell")]
fn validate_release_updater(
    base: &serde_json::Value,
    override_val: Option<&serde_json::Value>,
) -> Result<(), Box<dyn std::error::Error>> {
    let pubkey = effective_pubkey(base, override_val);
    if pubkey.as_deref().is_none_or(|k| k.contains(PLACEHOLDER_UPDATER_KEY)) {
        return Err("release build requires a non-placeholder plugins.updater.pubkey".into());
    }
    let endpoints = effective_endpoints(base, override_val);
    let endpoints_valid = !endpoints.is_empty()
        && endpoints.iter().all(|url| url.starts_with("https://") && !url.contains(PLACEHOLDER_UPDATER_ENDPOINT));
    if !endpoints_valid {
        return Err("release build requires non-placeholder https:// plugins.updater.endpoints".into());
    }
    Ok(())
}

/// Without the vendor's key an installed app refuses every licence, and nothing on that PC can
/// put it right.
#[cfg(feature = "shell")]
fn validate_release_vendor_key() -> Result<(), Box<dyn std::error::Error>> {
    let key = std::env::var("KOTEV_LICENCE_VENDOR_PUBKEY").unwrap_or_default();
    if key.len() != 64 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("release build requires KOTEV_LICENCE_VENDOR_PUBKEY, the 64 hexadecimal characters \
                    that `kotev-licence public-key` prints"
            .into());
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-env-changed=KOTEV_LICENCE_VENDOR_PUBKEY");
    println!("cargo:rerun-if-changed=tauri.conf.json");
    println!("cargo:rerun-if-env-changed=TAURI_CONFIG");
    let config_raw = std::fs::read_to_string("tauri.conf.json")?;
    let base: serde_json::Value = serde_json::from_str(&config_raw)?;
    if !base.is_object() {
        return Err("tauri.conf.json must be a JSON object".into());
    }
    let override_val = match std::env::var("TAURI_CONFIG") {
        Ok(raw) if !raw.trim().is_empty() => Some(serde_json::from_str::<serde_json::Value>(&raw)?),
        _ => None,
    };
    if override_val.as_ref().is_some_and(|v| !v.is_object()) {
        return Err("TAURI_CONFIG must be a JSON object".into());
    }
    #[cfg(feature = "shell")]
    {
        if std::env::var("PROFILE").as_deref() == Ok("release") {
            validate_release_updater(&base, override_val.as_ref())?;
            validate_release_vendor_key()?;
        }
        let manifest = tauri_build::AppManifest::new().commands(COMMANDS);
        tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))?;
    }
    Ok(())
}
