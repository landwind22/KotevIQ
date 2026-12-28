//! The two ways the app learns from past bids: what our submissions are weak in, whoever won (FR-108), and what the
//! bids that we won and lost have in common (FR-51, FR-109, ADR-0077).
#![allow(clippy::unwrap_used, clippy::panic, reason = "a panic in a test is a failed assertion")]

mod common;

use std::collections::BTreeMap;

use common::{Team, make_ready, open_tender};
use kotev_desktop::ErrorCode;
use kotev_desktop::learning::PastTender;
use kotev_desktop::reminders::Addresses;
use kotev_domain::ids::WorkpackId;
use kotev_domain::learning::{LossReason, SubmissionQuality};
use kotev_domain::org::Department;
use kotev_domain::tender::RequirementStatus;
use kotev_domain::time::UtcMillis;
use kotev_readiness::winning::Factor;
use kotev_store::{SuccessLogEntry, TenderOutcome};
use kotev_testkit::fixtures::{text, ts};

fn past(n: usize, outcome: TenderOutcome, buyer: &str, lost_because: Option<LossReason>, debrief: &str) -> PastTender {
    PastTender {
        corrects: None,
        title: format!("Tender {n}"),
        outcome,
        buyer: Some(buyer.to_owned()),
        contract_value_band: None,
        lost_because,
        debrief: debrief.to_owned(),
    }
}

/// A lost bid with nothing else in its line.
fn entry_of(tender_id: WorkpackId) -> SuccessLogEntry {
    SuccessLogEntry {
        tender_id,
        title: "Gas Pipeline EPC".to_owned(),
        outcome: TenderOutcome::Lost,
        score_bps: None,
        debrief: String::new(),
        pack_loaded_at: None,
        first_draft_at: None,
        go_reached_at: None,
        approved_at: None,
        submitted_at: None,
        baseline_hours: 0,
        actual_hours: 0,
        recorded_at: ts("2027-02-01T09:00:00Z"),
        buyer: None,
        jurisdiction: None,
        contract_value_band: None,
        currency: None,
        loss_reason_code: None,
        addendum_count: 0,
        deadline_revision_count: 0,
        override_count: 0,
        gate_blocks_at_submit: 0,
        dept_scores_json: None,
    }
}

fn pass(team: &Team, at: UtcMillis) {
    for pc in [&team.authority, &team.bid_manager, &team.hse_lead] {
        pc.app().deliver_due(&[], &Addresses::new(), at).unwrap();
    }
}

#[test]
fn fr_109_the_winning_history_compares_only_once_enough_bids_are_decided() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let authority = team.authority.app();
    let add = |n, outcome, buyer, reason| authority.add_past_tender_view(past(n, outcome, buyer, reason, "")).unwrap();
    for n in 0..3 {
        add(n, TenderOutcome::Won, "Delta Gas Ltd", None);
    }
    add(3, TenderOutcome::Lost, "Coastal Refining", Some(LossReason::Price));
    let four = authority.winning_history_view(wp).unwrap();
    assert_eq!((four.decided, four.won, four.share, four.patterns.len()), (4, 3, None, 0));
    add(4, TenderOutcome::Lost, " coastal  refining", Some(LossReason::Price));
    add(5, TenderOutcome::Lost, "Coastal Refining", Some(LossReason::LocalContent));

    let history = authority.winning_history_view(wp).unwrap();
    assert_eq!(history.share.map(|share| (share.won, share.bids, share.rate_bp)), Some((3, 6, 5_000)));
    let of_buyer = |name: &str| {
        let found = history.patterns.iter().find(|p| p.factor == Factor::Buyer { name: name.to_owned() });
        found.map(|p| (p.with.won, p.with.bids, p.without.won, p.without.bids, p.clear)).unwrap()
    };
    assert_eq!(of_buyer("Delta Gas Ltd"), (3, 3, 0, 3, false), "three against three is a hint and no rule");
    assert_eq!(history.lost_because[0].reason, LossReason::Price);
    assert_eq!(history.words, None, "nobody wrote a debrief");
}

#[test]
fn fr_109_a_correction_replaces_the_whole_entry_and_a_second_tender_of_the_name_replaces_none() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let authority = team.authority.app();
    let lost = || past(5, TenderOutcome::Lost, "Coastal Refining", Some(LossReason::LocalContent), "Too few partners");
    authority.add_past_tender_view(lost()).unwrap();
    let entry = || authority.operations_overview(wp).unwrap().success_log.remove(0);
    let first = entry();

    // This year's tender can carry the name of last year's.
    let same_name = PastTender { title: " tender  5".to_owned(), debrief: String::new(), ..lost() };
    assert_eq!(authority.add_past_tender_view(same_name).unwrap_err().code, ErrorCode::Conflict);
    assert_eq!(entry(), first);

    let corrects = Some(first.tender_id);
    let renamed = PastTender { corrects, title: "Tender 5, 2025".to_owned(), buyer: None, ..lost() };
    authority.add_past_tender_view(renamed).unwrap();
    let kept = entry();
    assert_eq!((kept.title.as_str(), kept.buyer, kept.debrief), ("Tender 5, 2025", None, first.debrief));
    assert_eq!(authority.winning_history_view(wp).unwrap().decided, 1);
    authority.add_past_tender_view(lost()).unwrap();
    assert_eq!(authority.winning_history_view(wp).unwrap().decided, 2, "the old name is free again");

    // The app writes the line of its own tenders. Another one of the name would count the bid twice.
    authority.record_outcome_detailed_view(wp, "withdrawn", "", 0, 0, None, None, None).unwrap();
    let title = authority.operations_overview(wp).unwrap().success_log.remove(0).title;
    let twice = PastTender { title: title.to_uppercase(), outcome: TenderOutcome::Won, ..lost() };
    assert_eq!(authority.add_past_tender_view(twice).unwrap_err().code, ErrorCode::Conflict);

    let of_the_app = PastTender { corrects: Some(wp), title: "Another".to_owned(), ..lost() };
    assert_eq!(authority.add_past_tender_view(of_the_app).unwrap_err().code, ErrorCode::NotFound);
}

/// The buyer can take months to decide, and certificates run out meanwhile.
#[test]
fn fr_109_a_bid_counts_as_it_was_released_and_not_as_it_stood_on_the_day_of_the_verdict() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let authority = team.authority.app();
    make_ready(&team, wp);
    let by_reason = authority.authority_desk(wp).unwrap().requirements.len();
    authority.release_bid(wp).unwrap();
    let score = || authority.authority_desk(wp).unwrap().readiness.basis_points;
    let at_release = score();
    let gate = common::gate(&team.hse_lead, common::hse_section());
    authority.override_requirement_view(wp, gate, RequirementStatus::NotMet, text("It ran out in April")).unwrap();
    assert_ne!(score(), at_release);

    let reason = Some(LossReason::Price);
    authority.record_outcome_detailed_view(wp, "lost", "", 0, 0, None, None, reason).unwrap();
    let kept = authority.operations_overview(wp).unwrap().success_log.remove(0);
    assert_eq!((kept.gate_blocks_at_submit, kept.score_bps), (0, at_release));
    assert_eq!(kept.override_count as usize, by_reason);
}

/// A sync can bring another end of the tender, and an earlier version of the app counted another day.
#[test]
fn fr_109_the_line_in_the_archive_follows_the_history_and_keeps_what_the_authority_typed() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let (authority, store) = (team.authority.app(), team.authority.store());
    let line = || store.success_log(wp).unwrap();
    make_ready(&team, wp);
    let stray = SuccessLogEntry { pack_loaded_at: None, ..entry_of(wp) };
    store.record_success_log(&stray).unwrap();
    let quality =
        SubmissionQuality { tender_id: wp, round: 1, released_at: stray.recorded_at, departments: BTreeMap::new() };
    store.keep_submission_quality(&quality).unwrap();
    pass(&team, ts("2027-02-02T09:00:00Z"));
    assert_eq!((line(), authority.kept_quality().unwrap()), (None, Vec::new()), "the tender is open and not released");

    authority.release_bid(wp).unwrap();
    authority
        .record_outcome_detailed_view(wp, "won", "Early kickoff", 80, 60, Some("1m-5m"), Some("USD"), None)
        .unwrap();
    let kept = line().unwrap();
    let old = SuccessLogEntry {
        outcome: TenderOutcome::Lost,
        loss_reason_code: Some("price".to_owned()),
        score_bps: Some(1),
        gate_blocks_at_submit: 7,
        override_count: 9,
        ..kept.clone()
    };
    store.record_success_log(&old).unwrap();
    pass(&team, ts("2027-08-02T09:00:00Z"));
    assert_eq!(line(), Some(kept));
}

#[test]
fn fr_109_a_requirement_that_the_authority_marked_down_is_not_met_by_a_reason() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let authority = team.authority.app();
    let gate = common::gate(&team.hse_lead, common::hse_section());
    authority.override_requirement_view(wp, gate, RequirementStatus::NotMet, text("The copy is out of date")).unwrap();
    authority.record_outcome_detailed_view(wp, "withdrawn", "", 0, 0, None, None, None).unwrap();
    let kept = authority.operations_overview(wp).unwrap().success_log.remove(0);
    assert_eq!(kept.override_count, 0);
}

#[test]
fn fr_51_the_words_of_the_debriefs_are_compared_from_the_tenth_on() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let authority = team.authority.app();
    for n in 0..10 {
        assert_eq!(authority.winning_history_view(wp).unwrap().words, None);
        let bid = if n < 6 {
            past(n, TenderOutcome::Won, "A", None, "Early kickoff and named owners of the pricing")
        } else {
            // One bid was lost although its owners were named.
            let owners = if n == 6 { ", with named owners" } else { "" };
            past(n, TenderOutcome::Lost, "B", None, &format!("Late pricing and a missing annex{owners}"))
        };
        authority.add_past_tender_view(bid).unwrap();
    }
    let words = authority.winning_history_view(wp).unwrap().words.unwrap();
    assert!(words.won.contains(&"kickoff".to_owned()) && words.lost.contains(&"annex".to_owned()), "{words:?}");
    for both in ["pricing", "owners"] {
        assert!(!words.won.contains(&both.to_owned()), "a word of both sides tells nothing apart: {words:?}");
    }
}

#[test]
fn fr_109_only_those_who_run_the_bid_read_the_history_and_only_the_authority_adds_to_it() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let entry = || past(1, TenderOutcome::Won, "A", None, "");
    for pc in [&team.bid_manager, &team.hse_lead] {
        assert_eq!(pc.app().add_past_tender_view(entry()).unwrap_err().code, ErrorCode::NotAllowed);
    }
    team.sync_all();
    let lead = team.hse_lead.app();
    assert_eq!(lead.winning_history_view(wp).unwrap_err().code, ErrorCode::NotAllowed);
    assert_eq!(lead.submission_quality_view(wp).unwrap_err().code, ErrorCode::NotAllowed);
    let nothing = PastTender { title: "  ".to_owned(), ..entry() };
    let undecided = PastTender { outcome: TenderOutcome::NoBid, ..entry() };
    for wrong in [nothing, undecided] {
        assert_eq!(team.authority.app().add_past_tender_view(wrong).unwrap_err().code, ErrorCode::Invalid);
    }
}

#[test]
fn fr_109_the_bid_manager_learns_from_the_outcome_too_and_it_outlives_the_tender() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let (authority, bid_manager) = (team.authority.app(), team.bid_manager.app());
    make_ready(&team, wp);
    authority.release_bid(wp).unwrap();
    let reason = Some(LossReason::Price);
    authority.record_outcome_detailed_view(wp, "lost", "Second on price", 80, 60, None, None, reason).unwrap();
    team.sync_all();
    pass(&team, ts("2027-02-03T09:00:00Z"));

    let next = bid_manager.open_work_pack(common::tender(authority.device_id())).unwrap();
    for app in [authority, bid_manager] {
        team.sync_all();
        let history = app.winning_history_view(next).unwrap();
        assert_eq!((history.decided, history.won, history.lost_because.len()), (1, 0, 1));
        assert_eq!(history.lost_because[0].reason, LossReason::Price);
        assert_eq!(app.submission_quality_view(next).unwrap().submissions, 1);
    }
    let kept = authority.operations_overview(next).unwrap().success_log.remove(0);
    assert_eq!((kept.debrief.as_str(), kept.actual_hours), ("Second on price", 60), "the pass changes no typed word");
    let theirs = bid_manager.operations_overview(next).unwrap().success_log.remove(0);
    assert_eq!((theirs.debrief.as_str(), theirs.score_bps), ("", kept.score_bps), "the debrief stays with its author");
}

#[test]
fn fr_108_a_lead_keeps_only_what_the_own_department_was_weak_in() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    make_ready(&team, wp);
    team.authority.app().release_bid(wp).unwrap();
    team.sync_all();
    pass(&team, ts("2027-02-03T09:00:00Z"));
    let departments = |pc: &common::Pc| pc.app().kept_quality().unwrap().remove(0).departments;
    assert_eq!(departments(&team.hse_lead).into_keys().collect::<Vec<_>>(), [Department::Hse]);
    assert!(departments(&team.bid_manager).len() > 1);
}
