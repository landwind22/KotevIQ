//! The contract with the interface cannot drift: each view of a scripted tender is committed as
//! JSON in `apps/desktop/src/bindings/fixtures/`. This test rebuilds them from real `App`s and
//! fails on any difference; `src/bindings/fixtures.test.ts` parses the same files with the Zod
//! schemas. Run with `KOTEV_BLESS_FIXTURES=1` to rewrite them after a deliberate change.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::path::PathBuf;

use common::{Team, answer, finance_section, gate, hse_section, open_tender, tender_id};
use kotev_domain::event::{EventBody, MissingItemOpened};
use kotev_domain::ids::ReqId;
use kotev_testkit::fixtures::{date, id, text};
use serde::Serialize;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../src/bindings/fixtures").join(format!("{name}.json"))
}

fn pretty(view: &impl Serialize) -> String {
    serde_json::to_string_pretty(view).unwrap() + "\n"
}

/// The tender once the HSE lead has answered all but the pass/fail requirement, and the Bid
/// Manager has opened a missing item for Finance's.
fn scripted_views() -> Vec<(&'static str, String)> {
    let team = Team::enrolled();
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
    let lead = team.hse_lead.app();
    vec![
        ("session", pretty(&lead.session().unwrap())),
        ("sync_status", pretty(&lead.sync_status().unwrap())),
        ("authority_desk", pretty(&team.authority.app().authority_desk(tender_id()).unwrap())),
        ("my_section", pretty(&lead.my_section(tender_id()).unwrap())),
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
fn the_scripted_views_are_the_same_on_every_run() {
    assert_eq!(scripted_views(), scripted_views());
}
