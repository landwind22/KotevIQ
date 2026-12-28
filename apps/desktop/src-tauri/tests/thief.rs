//! What a thief holding only the Authority's PC can make honest PCs do (ADR-0031, decision 2).
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use common::{Team, open_tender};
use kotev_domain::event::{EventBody, OutcomeRecorded};
use kotev_domain::tender::Outcome;

/// The thief withdraws an open tender with a retention of zero days and asks for the
/// retention shred at once. The honest PCs only sync, as they do by themselves. No share is
/// used, so per ADR-0031 decision 2 no PC may lose the tender.
#[test]
fn fr_88_a_stolen_authority_pc_alone_cannot_destroy_an_open_tender_with_a_zero_day_close() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let thief = team.authority.app();
    let close = OutcomeRecorded { because: None, outcome: Outcome::Withdrawn, retention_days: 0 };
    thief.execute(workpack_id, EventBody::OutcomeRecorded(close)).unwrap();
    thief.request_retention_shred(workpack_id).unwrap();
    for pc in team.pcs().into_iter().chain(team.pcs()) {
        pc.app().sync().unwrap();
    }
    let lost: Vec<_> = team
        .pcs()
        .iter()
        .filter(|pc| !pc.app().holds_key(workpack_id, 1).unwrap())
        .map(|pc| pc.data_dir.file_name().unwrap().to_owned())
        .collect();
    assert!(lost.is_empty(), "these PCs purged the tender with no share used: {lost:?}");
}
