//! Submission Quality Learning (FR-108) and Winning History Intelligence (FR-109), ADR-0077.
#![allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

use std::collections::{BTreeMap, BTreeSet};

use kotev_app::ports::ReadinessCalculator as _;
use kotev_domain::event::{CriticalFlagSet, DoubtRaised, DoubtSettled, EventBody};
use kotev_domain::ids::{DeviceId, DoubtId, WorkpackId};
use kotev_domain::learning::{DepartmentQuality, LossReason, SubmissionQuality, Weakness};
use kotev_domain::org::Department;
use kotev_domain::suggestion::{Insertion, Origin};
use kotev_domain::tender::RequirementStatus::{Met, NotMet};
use kotev_domain::tender::{AiOutput, Binding, DocKind, DoubtKind, DoubtOutcome};
use kotev_domain::time::UtcMillis;
use kotev_readiness::Rail;
use kotev_readiness::quality::{Trend, learn_quality, submission_quality};
use kotev_readiness::winning::{BidProfile, DecidedBid, Factor, Seen, winning_history};
use kotev_testkit::fixtures::{evidence, text};
use kotev_testkit::{ReqSpec, World};

const DAY: i64 = 86_400_000;

/// A release `n` days in, in which HSE had each of `weak` once.
fn released(n: u8, weak: &[Weakness]) -> SubmissionQuality {
    let hse = DepartmentQuality { requirements: 5, weak: weak.iter().map(|weakness| (*weakness, 1)).collect() };
    SubmissionQuality {
        tender_id: WorkpackId::from_bytes([n; 32]),
        round: 1,
        released_at: UtcMillis::new(i64::from(n) * DAY).unwrap(),
        departments: BTreeMap::from([(Department::Hse, hse)]),
    }
}

fn record(w: &World) -> Option<SubmissionQuality> {
    let fold = w.fold();
    submission_quality(&fold.as_released(&w.events)?, &fold.state)
}

#[test]
fn fr_108_the_record_of_a_release_holds_the_day_of_the_release() {
    let (mut w, reqs) = World::open_tender(|w| {
        vec![
            ReqSpec::weighted(w.hse_section, 1_000),
            ReqSpec::weighted(w.hse_section, 1_000),
            ReqSpec::weighted(w.finance_section, 1_000),
        ]
    });
    assert_eq!(record(&w), None, "nothing is released");
    let answers = vec![World::entry(reqs[0], Met, vec![evidence(1, None)]), World::entry(reqs[1], NotMet, vec![])];
    w.answer(w.hse_lead, w.hse_section, answers).unwrap();
    w.publish(w.finance_lead, w.finance_section);
    w.import_for_polish();
    let accepted_at = w.now;
    let mut approval = w.approval_body(BTreeSet::new());
    approval.insertions = vec![Insertion {
        req_id: reqs[2],
        text: text("Audited accounts are attached."),
        origin: Origin::External,
        reason: Some(text("From the annual report")),
        accepted_at,
        lead: None,
    }];
    w.write(w.authority, EventBody::ApprovalReleased(approval));
    let on_the_day = w.state();

    let quality = record(&w).unwrap();
    let hse = &quality.departments[&Department::Hse];
    assert_eq!((hse.requirements, &hse.weak), (2, &BTreeMap::from([(Weakness::NotMet, 1)])));
    let finance = &quality.departments[&Department::Finance];
    let both = BTreeMap::from([(Weakness::Unanswered, 1), (Weakness::ChangedAtTheEnd, 1)]);
    assert_eq!((finance.requirements, &finance.weak), (1, &both));

    let doubt_id: DoubtId = w.fresh();
    let about = AiOutput::InsertedText { accepted_at };
    let raised = DoubtRaised { doubt_id, req_id: reqs[2], about, kind: DoubtKind::NotInSource, note: text("No") };
    w.write(w.bid_manager, EventBody::DoubtRaised(raised));
    let settled = DoubtSettled { doubt_id, outcome: DoubtOutcome::Struck, reason: text("The report has none") };
    w.write(w.authority, EventBody::DoubtSettled(settled));

    // What comes after the release makes it neither weaker nor stronger.
    let addendum = w.add_document(DocKind::Addendum { addendum_no: 1 }, 4);
    w.extract(addendum, &[ReqSpec::weighted(w.hse_section, 1_000)]);
    let answers = vec![World::entry(reqs[1], Met, vec![evidence(2, None)])];
    w.answer(w.hse_lead, w.hse_section, answers).unwrap();
    assert_eq!(w.fold().as_released(&w.events), Some(on_the_day));
    let after = record(&w).unwrap();
    assert_eq!(after.departments[&Department::Hse], quality.departments[&Department::Hse]);
    assert_eq!(after.departments[&Department::Finance].weak.get(&Weakness::AiWasWrong), Some(&1), "but a flag counts");

    let doubt_id: DoubtId = w.fresh();
    let (about, kind) = (AiOutput::Reading, DoubtKind::WrongWords);
    let raised = DoubtRaised { doubt_id, req_id: reqs[0], about, kind, note: text("Page 4 says 5 years") };
    w.write(w.bid_manager, EventBody::DoubtRaised(raised));
    let (req_id, quote) = (w.fresh(), text("Hold a licence for 5 years"));
    let outcome = DoubtOutcome::Corrected { req_id, quote, binding: Binding::Required };
    w.write(w.authority, EventBody::DoubtSettled(DoubtSettled { doubt_id, outcome, reason: text("Read on page 4") }));
    let corrected = record(&w).unwrap().departments[&Department::Hse].clone();
    assert_eq!(corrected.weak, BTreeMap::from([(Weakness::NotMet, 1), (Weakness::AiWasWrong, 1)]));
}

/// The Authority lost its PC. The new one takes over, cuts what the old one wrote last, and still names it in its links.
#[test]
fn fr_108_a_release_counts_after_a_new_pc_of_the_authority_cut_what_the_lost_one_wrote() {
    let (mut w, reqs) = World::open_tender(|w| vec![ReqSpec::weighted(w.hse_section, 1_000)]);
    w.answer(w.hse_lead, w.hse_section, vec![World::entry(reqs[0], NotMet, vec![])]).unwrap();
    let kept = w.write(w.authority, EventBody::CriticalFlagSet(CriticalFlagSet { critical: true }));
    let cut = w.write(w.authority, EventBody::CriticalFlagSet(CriticalFlagSet { critical: false }));
    let successor: DeviceId = w.fresh();
    let lost = w.replace_device(w.authority, successor).device_id;
    w.take_over(w.authority, lost, Some(kept));
    assert!(w.fold().removed.contains(&cut) && w.state().tender.unwrap().critical);

    w.import_for_polish();
    let approval = w.approval_body(BTreeSet::new());
    w.write(w.authority, EventBody::ApprovalReleased(approval));
    let on_the_day = w.state();
    w.add_document(DocKind::Addendum { addendum_no: 1 }, 4);
    assert_eq!(w.fold().as_released(&w.events), Some(on_the_day));
    assert_eq!(record(&w).unwrap().departments[&Department::Hse].weak, BTreeMap::from([(Weakness::NotMet, 1)]));
}

#[test]
fn fr_108_a_weakness_counts_from_the_second_time_and_a_direction_from_the_fourth_release() {
    use Weakness::{ExpiredEvidence, NoEvidence, NotMet as Missed};
    let (w, _) = World::open_tender(|w| vec![ReqSpec::weighted(w.hse_section, 1_000)]);
    let readiness = Rail.compute(&w.state(), w.now);
    let learn = |past: &[SubmissionQuality]| learn_quality(past, &w.state(), &readiness);
    let mut past = vec![released(1, &[Missed]), released(2, &[ExpiredEvidence]), released(3, &[ExpiredEvidence])];
    let three = learn(&past);
    assert_eq!(three.submissions, 3);
    let found: Vec<_> = three.recurring.iter().map(|r| (r.weakness, r.submissions, r.of, r.trend)).collect();
    assert_eq!(found, [(ExpiredEvidence, 2, 3, Trend::Unknown)], "once is an accident");

    past.push(released(4, &[ExpiredEvidence, Missed]));
    past.reverse();
    let trends: BTreeMap<_, _> = learn(&past).recurring.iter().map(|r| (r.weakness, r.trend)).collect();
    assert_eq!(trends, BTreeMap::from([(ExpiredEvidence, Trend::MoreOften), (Missed, Trend::Same)]));

    // Ten releases later the old habits are gone from the list.
    let newer: Vec<_> = (5..15).map(|n| released(n, &[NoEvidence])).chain(past).collect();
    let now = learn(&newer);
    assert_eq!((now.submissions, now.recurring.len(), now.recurring[0].weakness), (10, 1, NoEvidence));
}

#[test]
fn fr_108_what_the_open_bid_has_now_comes_first_and_the_bid_is_no_example_for_itself() {
    use Weakness::{ExpiredEvidence, Unanswered};
    let (w, _) = World::open_tender(|w| vec![ReqSpec::weighted(w.hse_section, 1_000)]);
    let readiness = Rail.compute(&w.state(), w.now);
    let own =
        SubmissionQuality { tender_id: w.state().tender.as_ref().unwrap().tender_id, ..released(9, &[Unanswered]) };
    let past = [
        released(1, &[ExpiredEvidence, Unanswered]),
        released(2, &[ExpiredEvidence, Unanswered]),
        released(3, &[ExpiredEvidence]),
        own,
    ];
    let learned = learn_quality(&past, &w.state(), &readiness);
    assert_eq!(learned.submissions, 3);
    let order: Vec<_> = learned.recurring.iter().map(|r| (r.weakness, r.in_this_bid)).collect();
    assert_eq!(order, [(Unanswered, 1), (ExpiredEvidence, 0)], "the more frequent one stands second");
}

#[test]
fn fr_108_a_section_with_no_applicable_requirements_is_omitted_from_quality() {
    let (mut w, reqs) = World::open_tender(|w| vec![ReqSpec::weighted(w.hse_section, 1_000)]);
    w.answer(w.hse_lead, w.hse_section, vec![World::entry(reqs[0], Met, vec![evidence(1, None)])]).unwrap();
    w.publish(w.finance_lead, w.finance_section);
    w.import_for_polish();
    let approval = w.approval_body(BTreeSet::new());
    w.write(w.authority, EventBody::ApprovalReleased(approval));
    let quality = record(&w).unwrap();
    assert!(quality.departments.contains_key(&Department::Hse));
    assert!(!quality.departments.contains_key(&Department::Finance));
}

#[test]
fn fr_108_recurring_weaknesses_without_hits_here_sort_by_share_not_raw_count() {
    use Weakness::{ExpiredEvidence, NoEvidence, NotMet as Missed};
    let (w, _) = World::open_tender(|_| vec![]);
    let readiness = Rail.compute(&w.state(), w.now);
    let release = |n: u8, entries: &[(Department, &[Weakness])]| SubmissionQuality {
        tender_id: WorkpackId::from_bytes([n; 32]),
        round: 1,
        released_at: UtcMillis::new(i64::from(n) * DAY).unwrap(),
        departments: entries
            .iter()
            .map(|(dept, weak)| {
                (*dept, DepartmentQuality { requirements: 5, weak: weak.iter().map(|w| (*w, 1)).collect() })
            })
            .collect(),
    };
    let past = [
        release(
            1,
            &[
                (Department::Hse, &[ExpiredEvidence]),
                (Department::Finance, &[NoEvidence]),
                (Department::QaQc, &[Missed]),
            ],
        ),
        release(
            2,
            &[
                (Department::Hse, &[ExpiredEvidence]),
                (Department::Finance, &[NoEvidence]),
                (Department::QaQc, &[Missed]),
            ],
        ),
        release(3, &[(Department::Finance, &[NoEvidence]), (Department::QaQc, &[])]),
        release(4, &[(Department::Finance, &[])]),
    ];
    let learned = learn_quality(&past, &w.state(), &readiness);
    let order: Vec<_> = learned.recurring.iter().map(|r| (r.department, r.weakness, r.submissions, r.of)).collect();
    assert_eq!(
        order,
        [
            (Department::Hse, ExpiredEvidence, 2, 2),
            (Department::Finance, NoEvidence, 3, 4),
            (Department::QaQc, Missed, 2, 3),
        ]
    );
}

#[test]
fn fr_108_what_the_ai_got_wrong_in_the_open_bid_counts_as_something_it_has_now() {
    let (mut w, reqs) = World::open_tender(|w| vec![ReqSpec::weighted(w.hse_section, 1_000)]);
    let past = [released(1, &[Weakness::AiWasWrong]), released(2, &[Weakness::AiWasWrong])];
    let now = |w: &World| {
        let learned = learn_quality(&past, &w.state(), &Rail.compute(&w.state(), w.now));
        learned.recurring.iter().map(|r| (r.weakness, r.in_this_bid)).collect::<Vec<_>>()
    };
    assert_eq!(now(&w), [(Weakness::AiWasWrong, 0)]);
    let doubt_id: DoubtId = w.fresh();
    let (about, kind) = (AiOutput::Reading, DoubtKind::NotInSource);
    let raised = DoubtRaised { doubt_id, req_id: reqs[0], about, kind, note: text("It is an example") };
    w.write(w.bid_manager, EventBody::DoubtRaised(raised));
    let settled = DoubtSettled { doubt_id, outcome: DoubtOutcome::Struck, reason: text("The tender asks for none") };
    w.write(w.authority, EventBody::DoubtSettled(settled));
    assert_eq!(now(&w), [(Weakness::AiWasWrong, 1)]);
}

fn bid(won: bool, seen: Option<Seen>) -> DecidedBid {
    DecidedBid {
        won,
        profile: BidProfile { seen, ..BidProfile::default() },
        lost_because: None,
        debrief: String::new(),
    }
}

#[test]
fn fr_109_a_difference_is_clear_only_when_chance_can_hardly_explain_it() {
    let seen = |addenda| Some(Seen { score_bp: None, open_gates: 0, overrides: 0, addenda, deadline_changes: 0 });
    let bids = |each: usize| {
        let with = std::iter::repeat_n(bid(true, seen(2)), each);
        with.chain(std::iter::repeat_n(bid(false, seen(0)), each)).collect::<Vec<_>>()
    };
    let open = BidProfile { seen: seen(1), ..BidProfile::default() };
    let pattern = |each| {
        let history = winning_history(&bids(each), &open);
        let [pattern] = history.patterns.as_slice() else { unreachable!("{history:?}") };
        (pattern.factor.clone(), pattern.clear, pattern.in_this_bid)
    };
    assert_eq!(pattern(3), (Factor::Addenda, false, true));
    assert_eq!(pattern(10), (Factor::Addenda, true, true));
}

#[test]
fn fr_109_a_bid_that_the_app_never_saw_stands_on_neither_side() {
    let seen = Some(Seen { score_bp: Some(9_500), open_gates: 0, overrides: 0, addenda: 0, deadline_changes: 0 });
    let mut bids: Vec<_> = (0..4).map(|_| bid(true, seen)).chain((0..4).map(|_| bid(false, None))).collect();
    bids[7].lost_because = Some(LossReason::Other);
    let history = winning_history(&bids, &BidProfile::default());
    assert_eq!((history.decided, history.patterns.len()), (8, 0), "unknown is not the same as no");
    assert_eq!(history.lost_because.len(), 1);
}
