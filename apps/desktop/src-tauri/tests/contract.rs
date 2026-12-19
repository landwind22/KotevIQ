//! The contract with the interface cannot drift: each view of a scripted tender is committed as
//! JSON in `apps/desktop/src/bindings/fixtures/`. This test rebuilds them from real `App`s and
//! fails on any difference; `src/bindings/fixtures.test.ts` parses the same files with the Zod
//! schemas. Run with `KOTEV_BLESS_FIXTURES=1` to rewrite them after a deliberate change.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{Pc, Team, answer, finance_section, gate, hse_section, open_tender, tender_id};
use kotev_desktop::reminders::{Addresses, Routes, WindowTick};
use kotev_desktop::views::SyncStatusView;
use kotev_desktop::{CommandError, ErrorCode};
use kotev_domain::event::{EventBody, ManifestEntry, ManifestPublished, MissingItemOpened};
use kotev_domain::ids::ReqId;
use kotev_domain::readiness::ScoreReason;
use kotev_domain::tender::RequirementStatus;
use kotev_testkit::fixtures::{date, evidence, id, text};
use serde::Serialize;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../src/bindings/fixtures").join(format!("{name}.json"))
}

const ERROR_CODES: [ErrorCode; 20] = [
    ErrorCode::NotEnrolled,
    ErrorCode::NotAllowed,
    ErrorCode::NotFound,
    ErrorCode::Shredded,
    ErrorCode::Refused,
    ErrorCode::Unavailable,
    ErrorCode::Corrupt,
    ErrorCode::Denied,
    ErrorCode::Conflict,
    ErrorCode::Invalid,
    ErrorCode::CodeMistyped,
    ErrorCode::CodeMismatch,
    ErrorCode::NotListed,
    ErrorCode::AlreadyPinned,
    ErrorCode::DirectoryRefused,
    ErrorCode::NotSyncedBeforeTheLoss,
    ErrorCode::TakeOverUnsealable,
    ErrorCode::KeyNotCommitted,
    ErrorCode::CreationDoesNotOpen,
    ErrorCode::RecoveryPullFailed,
];

fn pretty(view: &impl Serialize) -> String {
    serde_json::to_string_pretty(view).unwrap() + "\n"
}

fn after_one_window_pass(pc: &mut Pc) -> SyncStatusView {
    let app = Arc::new(pc.app.take().unwrap());
    let window = WindowTick::start(app.clone(), Duration::from_hours(1), Routes::new(), Addresses::new()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while app.sync_status().unwrap().last_pass.is_none() {
        assert!(Instant::now() < deadline, "the window never ran its first pass");
        std::thread::sleep(Duration::from_millis(10));
    }
    let status = app.sync_status().unwrap();
    window.stop();
    assert!(Arc::try_unwrap(app).is_ok(), "the tick still holds the app");
    pc.restart();
    status
}

/// The tender once the HSE lead has answered all but the pass/fail requirement, and the Bid
/// Manager has opened a missing item for Finance's.
fn scripted_views() -> Vec<(&'static str, String)> {
    let mut team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let hse_gate = gate(&team.hse_lead, hse_section());
    let others: Vec<ReqId> = common::requirements_of(&team.hse_lead, hse_section())
        .iter()
        .map(|r| r.req_id)
        .filter(|r| *r != hse_gate)
        .collect();
    team.set_clocks("2027-02-02T09:00:00Z");
    answer(&team.hse_lead, workpack_id, hse_section(), "HSE plan, version 1", &others);
    let missing = MissingItemOpened {
        item_id: id(800),
        req_id: gate(&team.finance_lead, finance_section()),
        brief: text("Bank-issued bid security, 2% of the tender price"),
        required_format: Some("PDF".into()),
        standard_ref: None,
        source_hint: Some("Ask the bank's trade finance desk".into()),
        owner_key_id: team.finance_lead.key_id,
        due_date: Some(date("2027-03-01")),
    };
    team.bid_manager.app().execute(workpack_id, EventBody::MissingItemOpened(missing)).unwrap();
    team.sync_all();
    team.set_clocks("2027-02-02T12:00:00Z");
    let sync_status = after_one_window_pass(&mut team.hse_lead);
    let lead = team.hse_lead.app();
    vec![
        ("session", pretty(&lead.session().unwrap())),
        ("sync_status", pretty(&sync_status)),
        ("authority_desk", pretty(&team.authority.app().authority_desk(tender_id()).unwrap())),
        ("my_section", pretty(&lead.my_section(tender_id()).unwrap())),
        ("this_pc", pretty(&lead.this_pc().unwrap())),
        ("errors", pretty(&ERROR_CODES.map(CommandError::new))),
    ]
}

#[test]
fn the_committed_fixtures_are_exactly_what_the_core_replies() {
    let bless = std::env::var_os("KOTEV_BLESS_FIXTURES").is_some();
    for (name, json) in scripted_views() {
        let path = fixture(name);
        if bless {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &json).unwrap();
        } else {
            let committed = std::fs::read_to_string(&path).unwrap_or_default();
            assert!(committed == json, "{name}.json drifted from the core's reply; rerun with KOTEV_BLESS_FIXTURES=1");
        }
    }
}

#[test]
fn c_05_a_lead_sees_their_section_scored_exactly_as_the_desk_scores_it() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let hse_gate = gate(&team.hse_lead, hse_section());
    let lead = team.hse_lead.app();
    team.set_clocks("2027-02-02T09:00:00Z");
    lead.set_section_publishable(hse_section(), true).unwrap();
    let version_id = lead.publish_version(workpack_id, hse_section(), b"HSE plan").unwrap();
    let certificate = ManifestEntry {
        req_id: hse_gate,
        status: RequirementStatus::Met,
        evidence: vec![evidence(1, Some("2027-02-10"))],
    };
    let manifest = ManifestPublished { version_id, entries: vec![certificate] };
    lead.execute(workpack_id, EventBody::ManifestPublished(manifest)).unwrap();
    team.sync_all();
    team.set_clocks("2027-02-26T09:00:00Z");

    let desk = team.authority.app().authority_desk(tender_id()).unwrap();
    let mine = lead.my_section(tender_id()).unwrap();
    let on_desk = desk.readiness.sections.iter().find(|s| s.section_id == hse_section()).unwrap();
    assert_eq!(&mine.readiness, on_desk);
    assert_eq!(mine.thresholds, desk.readiness.thresholds);
    let line = mine.readiness.lines.iter().find(|l| l.req_id == hse_gate).unwrap();
    assert_eq!((line.reason, line.blocks_gate), (ScoreReason::MetButEvidenceExpired, true));
}

#[test]
fn the_scripted_views_are_the_same_on_every_run() {
    assert_eq!(scripted_views(), scripted_views());
}

#[test]
fn extended_desktop_commands_enforce_authority_scope_c_04_c_10_c_11_c_19_and_fr_41() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let authority = team.authority.app();
    let lead = team.hse_lead.app();

    // Readiness detail, Final Polish, Alerts, and Pilot Metrics succeed for Authority and fail for Department Lead.
    let detail = authority.readiness_detail(workpack_id).unwrap();
    assert_ne!(detail.documents.len(), 0);
    assert!(
        detail.documents.iter().all(|d| !d.file_name.as_str().contains('/') && !d.file_name.as_str().contains('\\'))
    );
    assert_eq!(lead.readiness_detail(workpack_id).unwrap_err().code, ErrorCode::NotAllowed);

    let polish = authority.final_polish(workpack_id).unwrap();
    assert!(polish.blocked && polish.open_gates > 0);
    assert_eq!(authority.release_bid(workpack_id).unwrap_err().code, ErrorCode::Refused);
    assert_eq!(lead.final_polish(workpack_id).unwrap_err().code, ErrorCode::NotAllowed);
    assert_eq!(lead.release_bid(workpack_id).unwrap_err().code, ErrorCode::NotAllowed);

    let alerts = authority.alerts_delivery(workpack_id).unwrap();
    assert_ne!(alerts.schedule.len(), 0);
    assert_eq!(lead.alerts_delivery(workpack_id).unwrap_err().code, ErrorCode::NotAllowed);

    let pilot = authority.pilot_metrics(workpack_id).unwrap();
    assert_eq!(pilot.dataset_kind, "synthetic");
    assert!(pilot.models.iter().any(|m| m.name.as_str() == "bge-m3-q8_0.gguf" && m.pin_state == "pinned"));
    assert_eq!(lead.pilot_metrics(workpack_id).unwrap_err().code, ErrorCode::NotAllowed);

    // Source page returns display name only (C-19), clauses on the requested page, and blocks
    // another department's page from a department lead (C-11).
    let hse_gate = gate(&team.hse_lead, hse_section());
    let finance_gate = gate(&team.finance_lead, finance_section());
    let mine = lead.my_section(workpack_id).unwrap();
    let gate_req = mine.requirements.iter().find(|r| r.req_id == hse_gate).unwrap();
    let finance_ws = team.finance_lead.app().my_section(workpack_id).unwrap();
    let finance_req = finance_ws.requirements.iter().find(|r| r.req_id == finance_gate).unwrap();
    let page = lead.source_page(gate_req.doc_id, gate_req.page).unwrap();
    assert!(!page.file_name.as_str().contains('/') && !page.file_name.as_str().contains('\\'));
    assert!(page.clauses.iter().any(|c| c.req_id == hse_gate));
    assert!(page.clauses.iter().all(|c| c.req_id != finance_gate));
    assert_ne!(finance_req.page, gate_req.page);
    assert_eq!(lead.source_page(finance_req.doc_id, finance_req.page).unwrap_err().code, ErrorCode::NotAllowed);

    // FR-86 publish switch publishes a section version, then C-04 refuses Met without evidence,
    // while attach_evidence with unexpired evidence marks it Met and resolves the missing item.
    let published = lead.set_section_publishable_view(workpack_id, true).unwrap();
    assert_eq!(published.section.status, kotev_domain::tender::SectionStatus::Published);
    let search = lead.heritage_search(workpack_id, "ISO 45001").unwrap();
    assert_eq!(search.query, "ISO 45001");
    assert_eq!(
        lead.update_requirement_status(workpack_id, hse_gate, RequirementStatus::Met).unwrap_err().code,
        ErrorCode::Refused
    );
    lead.log_missing_item(workpack_id, hse_gate, text("Renewed ISO 45001 PDF"), None).unwrap();
    let after_attach = lead
        .attach_evidence(kotev_desktop::views::AttachEvidenceInput {
            tender_id: workpack_id,
            req_id: hse_gate,
            content_hash: kotev_testkit::fixtures::sha(42),
            form: kotev_domain::tender::EvidenceForm::WholeFile,
            doc_date: Some(date("2027-02-15")),
            expires_on: Some(date("2030-02-14")),
        })
        .unwrap();
    assert_eq!(after_attach.readiness.gate_open, 0);
    // Sync to Authority and verify the logged missing item was resolved.
    team.sync_all();
    let desk_after = authority.authority_desk(workpack_id).unwrap();
    assert!(desk_after.missing_items.iter().all(|m| m.req_id != hse_gate || !m.status.is_open()));
    // Toggling publishable off must persist across subsequent `my_section` reads.
    let toggled_private = lead.set_section_publishable_view(workpack_id, false).unwrap();
    assert_eq!(toggled_private.section.status, kotev_domain::tender::SectionStatus::Drafting);
    assert_eq!(lead.my_section(workpack_id).unwrap().section.status, kotev_domain::tender::SectionStatus::Drafting);
}
