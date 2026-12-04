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
