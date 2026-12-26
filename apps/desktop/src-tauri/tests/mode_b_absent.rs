//! The standard build has no Mode B: no client, no setting that turns it on (ADR-0022, decision 6).
#![cfg(not(feature = "mode-b"))]

#[expect(clippy::unwrap_used, reason = "shared test helpers outside #[test] bodies")]
mod common;

use common::{Team, gate, hse_section, open_tender};
use kotev_desktop::ErrorCode;
use kotev_desktop::mode_b::{ConfigureModeBInput, ModeBReadiness, OnlineDraftReason};

#[test]
fn c_13_a_standard_build_has_no_mode_b_and_nothing_turns_it_on() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let authority = team.authority.app();
    let req = gate(&team.hse_lead, hse_section());
    assert_eq!(authority.mode_b_status().unwrap().readiness, ModeBReadiness::NotInThisBuild);

    let verified_provider = ConfigureModeBInput {
        mode_a_lock: false,
        provider_name: Some("Verified Cloud Gateway"),
        base_url: Some("https://llm.example.com/v1"),
        model: Some("Qwen3-32B-Instruct"),
        api_key: Some("secret-key"),
        contract_verified: true,
    };
    assert_eq!(authority.configure_mode_b(verified_provider).unwrap_err().code, ErrorCode::Refused);
    let preview = authority.preview_online_draft(wp, req, OnlineDraftReason::InsufficientLocal, None, None);
    assert_eq!(preview.unwrap_err().code, ErrorCode::Refused);

    let after = authority.mode_b_status().unwrap();
    assert_eq!((after.readiness, after.has_api_key), (ModeBReadiness::NotInThisBuild, false));
    assert_eq!(after.provider_name, None);
}
