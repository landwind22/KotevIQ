//! Destroying a tender across four PCs: after retention with a second PC's confirmation, and
//! early with the recovery kit.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use common::{Team, open_tender, tender_id};
use kotev_app::AppError;
use kotev_crypto::entropy::SeededEntropy;
use kotev_crypto::recovery::{self, RecoveryKey};
use kotev_desktop::ErrorCode;
use kotev_domain::DomainError;
use kotev_domain::event::{EventBody, OutcomeRecorded, ShredReason, TenderShredRequested};
use kotev_domain::fold::Rejection;
use kotev_domain::tender::Outcome;
use kotev_testkit::fixtures::ts;

/// The sequencer's clock says the tender closed a hundred days ago, so by its own word the
/// ninety days of retention are over. An honest PC counts retention from when it first held
/// the close, and confirms only once that time has passed on its own clock.
#[test]
fn a_back_dated_close_by_the_sequencer_does_not_get_this_pcs_confirmation() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let authority = team.authority.app();
    team.authority.set_clock(ts("2026-10-24T10:00:00Z"));
    let close = OutcomeRecorded { outcome: Outcome::Withdrawn, retention_days: 90 };
    authority.execute(workpack_id, EventBody::OutcomeRecorded(close)).unwrap();
    team.set_clocks("2027-02-01T11:00:00Z");
    authority.request_retention_shred(workpack_id).unwrap();
    team.sync_all();

    assert_eq!(
        team.bid_manager.app().confirm_shred(workpack_id),
        Err(AppError::Domain(DomainError::RetentionNotReached)),
        "retention counts from when this PC first held the close"
    );
    team.sync_all();
    for pc in team.pcs() {
        assert!(pc.app().holds_key(workpack_id, 1).unwrap(), "{:?} still holds the tender", pc.role);
    }

    // Ninety days after the team first held the close, the software confirms by itself.
    team.set_clocks("2027-05-03T09:00:00Z");
    team.sync_all();
    for pc in team.pcs() {
        assert!(!pc.app().holds_key(workpack_id, 1).unwrap(), "{:?} shredded the tender", pc.role);
    }
}

/// FR-88: the Authority destroys a closed tender before retention ends. Only two shares of the
/// recovery kit make the request final; then every PC purges the tender on its next sync.
#[test]
fn fr_88_an_early_shred_with_two_shares_purges_on_every_pc_and_one_without_them_purges_nowhere() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let authority = team.authority.app();
    let close = OutcomeRecorded { outcome: Outcome::Withdrawn, retention_days: 3650 };
    authority.execute(workpack_id, EventBody::OutcomeRecorded(close)).unwrap();

    // Without the kit: a request no recovery key attested, as a stolen Authority PC could write.
    let early = EventBody::TenderShredRequested(TenderShredRequested { reason: ShredReason::ClientRequested });
    let unattested = authority.execute(workpack_id, early).unwrap();
    authority.sync().unwrap();
    let report = team.bid_manager.app().sync().unwrap();
    let refused = Rejection { event_id: unattested, reason: DomainError::NotAttested };
    assert_eq!(report.pulled[&workpack_id].rejected, vec![refused], "and N-17 tells the team");
    sync_each(&team);
    for pc in team.pcs() {
        assert!(pc.app().holds_key(workpack_id, 1).unwrap(), "{:?} keeps the tender", pc.role);
    }
    // Two shares of another kit are refused before anything is written.
    let other_kit = RecoveryKey::generate(&SeededEntropy::new(7)).unwrap().split(&SeededEntropy::new(8)).unwrap();
    assert_eq!(
        authority.request_early_shred(workpack_id, &other_kit[0], &other_kit[1]),
        Err(AppError::Port(recovery::WRONG_FINGERPRINT))
    );

    // Two shares of the organisation's kit: this PC purges once the request is uploaded, and
    // every other PC on its next sync.
    authority.request_early_shred(workpack_id, &team.kit[2], &team.kit[0]).unwrap();
    assert!(!authority.holds_key(workpack_id, 1).unwrap(), "the Authority's PC purged at once");
    sync_each(&team);
    for pc in team.pcs() {
        assert!(!pc.app().holds_key(workpack_id, 1).unwrap(), "{:?} purged the tender", pc.role);
        assert_eq!(pc.app().my_section(tender_id()).map_err(|e| e.code), Err(ErrorCode::Shredded));
    }
}

/// Every PC syncs twice, without asserting that nothing was refused.
fn sync_each(team: &Team) {
    for pc in team.pcs().into_iter().chain(team.pcs()) {
        pc.app().sync().unwrap();
    }
}

/// A retry of the Authority's retention request writes no second request while one is
/// pending, so the set never holds two final requests, and two tombstone times, from one close.
#[test]
fn a_retried_retention_request_is_written_once() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let authority = team.authority.app();
    let close = OutcomeRecorded { outcome: Outcome::Withdrawn, retention_days: 0 };
    authority.execute(workpack_id, EventBody::OutcomeRecorded(close)).unwrap();
    authority.request_retention_shred(workpack_id).unwrap();
    authority.request_retention_shred(workpack_id).unwrap();
    let report = team.bid_manager.app().sync().unwrap();
    assert_eq!(report.pulled[&workpack_id].stored.len(), 2, "the close and one request: {report:?}");
}
