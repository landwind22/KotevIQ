//! The Compliance Rail against scripted tenders.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

use kotev_app::ports::ReadinessCalculator;
use kotev_domain::event::{
    BidRulesSet, CountingRuled, EventBody, MissingItemOpened, RequirementsExtracted, Superseded,
};
use kotev_domain::gates::MandatoryComponents;
use kotev_domain::ids::{MissingItemId, ReqId};
use kotev_domain::readiness::{
    Band, ItemCounts, ReleaseRule, ScoreChange, ScoreReason, Scored, TenderReadiness, Threshold, explain_change,
};
use kotev_domain::tender::{Counting, DocKind, Importance, RequirementStatus, Score, Supersession};
use kotev_readiness::{ActionKind, Rail, action_bucket, expiring_evidence};
use kotev_testkit::fixtures::{date, evidence, text, ts};
use kotev_testkit::{ReqSpec, World};

use RequirementStatus::{Met, NotFound, NotMet, PartlyMet};

fn rail(world: &World, at: &str) -> TenderReadiness {
    Rail.compute(&world.state(), ts(at))
}

fn answer_hse(world: &mut World, answers: Vec<(ReqId, RequirementStatus, bool)>) {
    let entries = answers
        .into_iter()
        .map(|(req, status, with_evidence)| {
            World::entry(req, status, if with_evidence { vec![evidence(1, None)] } else { vec![] })
        })
        .collect();
    world.answer(world.hse_lead, world.hse_section, entries).unwrap();
}

fn set_rules(world: &mut World, release: ReleaseRule, components: &[&str]) {
    let components = MandatoryComponents::new(components.iter().copied()).unwrap();
    world.write(world.authority, EventBody::BidRulesSet(BidRulesSet { release, components }));
}

#[test]
fn fr_41_blocks_go_when_gate_unmet() {
    // The gap the review found: 99 of 100 weighted items met is GO, yet one missing
    // pass/fail document can disqualify the bid on its own.
    let (mut w, reqs) = World::open_tender(|w| {
        let mut specs = vec![ReqSpec::weighted(w.hse_section, 1_000); 99];
        specs.push(ReqSpec::pass_fail(w.hse_section));
        specs
    });
    let mut answers: Vec<_> = reqs[..99].iter().map(|r| (*r, Met, true)).collect();
    answers.push((reqs[99], NotFound, false));
    answer_hse(&mut w, answers);

    let readiness = rail(&w, "2027-01-11T09:00:00Z");
    assert_eq!(readiness.score.all.basis_points(), Some(9_900));
    assert_eq!(readiness.band, Some(Band::Go));
    assert!(readiness.blocked, "an unmet pass/fail requirement blocks whatever the percentage");
    assert_eq!(readiness.sections.iter().map(|s| s.gate_open).sum::<u32>(), 1);
}

#[test]
fn fr_41_the_gate_opens_once_the_pass_fail_requirement_is_met_with_evidence() {
    let (mut w, reqs) = World::open_tender(|w| vec![ReqSpec::pass_fail(w.hse_section)]);
    answer_hse(&mut w, vec![(reqs[0], PartlyMet, true)]);
    assert!(rail(&w, "2027-01-11T09:00:00Z").blocked, "partly met is not met for a pass/fail requirement");

    answer_hse(&mut w, vec![(reqs[0], Met, true)]);
    let readiness = rail(&w, "2027-01-11T09:00:00Z");
    assert!(!readiness.blocked);
    assert_eq!(readiness.band, Some(Band::Go));
}

#[test]
fn fr_40_section_readiness_is_the_weighted_average_of_its_mandatory_requirements() {
    let (mut w, reqs) = World::open_tender(|w| {
        vec![
            ReqSpec::weighted(w.hse_section, 3_000),
            ReqSpec::weighted(w.hse_section, 1_000),
            ReqSpec::weighted(w.hse_section, 1_000),
            ReqSpec::weighted(w.finance_section, 5_000),
        ]
    });
    answer_hse(&mut w, vec![(reqs[0], Met, true), (reqs[1], PartlyMet, true), (reqs[2], NotMet, false)]);

    let readiness = rail(&w, "2027-01-11T09:00:00Z");
    let hse = readiness.sections.iter().find(|s| s.section_id == w.hse_section).unwrap();
    let finance = readiness.sections.iter().find(|s| s.section_id == w.finance_section).unwrap();
    assert_eq!(hse.score.all.basis_points(), Some(7_000));
    assert_eq!(hse.band, Some(Band::Intermediate));
    assert_eq!(finance.score.all.basis_points(), Some(0));
    assert_eq!(finance.band, Some(Band::NoGo));
    assert_eq!(
        readiness.score.all.basis_points(),
        Some(3_500),
        "the tender weighs every requirement, not every section"
    );
    assert_eq!(readiness.band, Some(Band::NoGo));
    assert!(!readiness.blocked);
}

#[test]
fn fr_40_an_optional_requirement_does_not_move_the_score() {
    let (mut w, reqs) = World::open_tender(|w| {
        let optional = ReqSpec { mandatory: false, ..ReqSpec::weighted(w.hse_section, 9_000) };
        vec![ReqSpec::weighted(w.hse_section, 1_000), optional]
    });
    answer_hse(&mut w, vec![(reqs[0], Met, true), (reqs[1], NotMet, false)]);
    let readiness = rail(&w, "2027-01-11T09:00:00Z");
    assert_eq!(readiness.score.all.basis_points(), Some(10_000));
    assert_eq!(readiness.sections[0].lines.len(), 1);
}

#[test]
fn a_section_with_nothing_to_score_has_no_band() {
    let (w, _) = World::open_tender(|w| vec![ReqSpec::weighted(w.hse_section, 1_000)]);
    let readiness = rail(&w, "2027-01-11T09:00:00Z");
    let finance = readiness.sections.iter().find(|s| s.section_id == w.finance_section).unwrap();
    assert_eq!(finance.band, None, "an empty section must not show as GO");
    assert_eq!(readiness.band, Some(Band::NoGo));
}

#[test]
fn c_04_readiness_falls_when_a_certificate_expires() {
    let (mut w, reqs) = World::open_tender(|w| vec![ReqSpec::pass_fail(w.hse_section)]);
    let entry = World::entry(reqs[0], Met, vec![evidence(1, Some("2027-02-01"))]);
    w.answer(w.hse_lead, w.hse_section, vec![entry]).unwrap();

    let valid = rail(&w, "2027-02-01T09:00:00Z");
    assert_eq!((valid.score.all.basis_points(), valid.blocked, valid.is_ready()), (Some(10_000), false, true));

    let expired = rail(&w, "2027-02-02T09:00:00Z");
    assert_eq!((expired.score.all.basis_points(), expired.blocked, expired.is_ready()), (Some(5_000), true, false));
    assert_eq!(expired.sections[0].lines[0].reason, ScoreReason::MetButEvidenceExpired);
}

#[test]
fn readiness_uses_the_date_where_the_tender_is() {
    let (mut w, reqs) = World::open_tender(|w| vec![ReqSpec::pass_fail(w.hse_section)]);
    let entry = World::entry(reqs[0], Met, vec![evidence(1, Some("2027-02-01"))]);
    w.answer(w.hse_lead, w.hse_section, vec![entry]).unwrap();
    // 23:30 UTC on 1 February is already 2 February in Lagos, where the tender is.
    assert!(rail(&w, "2027-02-01T23:30:00Z").blocked);
    assert!(!rail(&w, "2027-02-01T22:30:00Z").blocked);
}

#[test]
fn fr_42_every_score_comes_with_its_reason() {
    let (mut w, reqs) = World::open_tender(|w| vec![ReqSpec::weighted(w.hse_section, 1_000); 10]);
    let ran_out = || vec![evidence(1, Some("2027-01-10"))];
    let entries = vec![
        World::entry(reqs[0], Met, vec![evidence(1, None)]),
        World::entry(reqs[1], Met, vec![]),
        World::entry(reqs[2], Met, ran_out()),
        World::entry(reqs[3], PartlyMet, vec![evidence(1, None)]),
        World::entry(reqs[4], PartlyMet, vec![]),
        World::entry(reqs[5], PartlyMet, ran_out()),
        World::entry(reqs[6], NotMet, vec![evidence(1, None)]),
        World::entry(reqs[7], NotFound, vec![]),
    ];
    w.answer(w.hse_lead, w.hse_section, entries).unwrap();
    w.write(
        w.authority,
        EventBody::RequirementOverridden(kotev_domain::event::RequirementOverridden {
            req_id: reqs[9],
            status: Met,
            reason: text("Confirmed directly by the registrar"),
        }),
    );
    let readiness = rail(&w, "2027-01-11T09:00:00Z");
    let reasons: Vec<_> = readiness.sections[0].lines.iter().map(|l| (l.score, l.reason)).collect();
    assert_eq!(
        reasons,
        [
            (Score::Full, ScoreReason::MetWithEvidence),
            (Score::Half, ScoreReason::MetWithoutEvidence),
            (Score::Half, ScoreReason::MetButEvidenceExpired),
            (Score::Half, ScoreReason::PartlyMet),
            (Score::Quarter, ScoreReason::PartlyMetWithoutEvidence),
            (Score::Quarter, ScoreReason::PartlyMetButEvidenceExpired),
            (Score::Zero, ScoreReason::NotMet),
            (Score::Zero, ScoreReason::NotFound),
            (Score::Zero, ScoreReason::NotAnsweredYet),
            (Score::Full, ScoreReason::MetByAuthorityReason),
        ]
    );
}

#[test]
fn c_16_a_superseded_requirement_neither_scores_nor_blocks() {
    let (mut w, reqs) =
        World::open_tender(|w| vec![ReqSpec::pass_fail(w.hse_section), ReqSpec::weighted(w.hse_section, 1_000)]);
    answer_hse(&mut w, vec![(reqs[1], Met, true)]);
    assert!(rail(&w, "2027-01-11T09:00:00Z").blocked);

    let addendum = w.add_document(DocKind::Addendum { addendum_no: 1 }, 2);
    let withdrawn = RequirementsExtracted {
        doc_id: addendum,
        requirements: vec![],
        superseded: vec![Superseded { req_id: reqs[0], by: Supersession::Withdrawn }],
    };
    w.write(w.bid_manager, EventBody::RequirementsExtracted(withdrawn));

    let readiness = rail(&w, "2027-01-11T09:00:00Z");
    assert!(!readiness.blocked);
    assert_eq!(readiness.band, Some(Band::Go));
    assert_eq!(readiness.sections.iter().map(|s| s.lines.len()).sum::<usize>(), 1);
}

#[test]
fn fr_95_the_authority_chooses_the_rule_and_the_gates_stand_under_either() {
    let (mut w, reqs) = World::open_tender(|w| {
        let mut specs = vec![ReqSpec::weighted(w.hse_section, 1_000); 5];
        specs.push(ReqSpec::pass_fail(w.hse_section));
        specs
    });
    // Four of the five others are met: 80%. With the open gate, four of six: 66%.
    answer_hse(&mut w, reqs[..4].iter().map(|req| (*req, Met, true)).collect());
    let at = "2027-01-11T09:00:00Z";
    set_rules(&mut w, ReleaseRule::Overall(Threshold::new(8_000).unwrap()), &[]);
    let whole = rail(&w, at);
    assert_eq!((whole.band, whole.score.all.basis_points()), (Some(Band::Intermediate), Some(6_666)));

    set_rules(&mut w, ReleaseRule::Others(Threshold::new(8_000).unwrap()), &[]);
    let others = rail(&w, at);
    assert_eq!((others.band, others.score.others.basis_points()), (Some(Band::Go), Some(8_000)));
    assert!(others.blocked && !others.is_ready(), "the open gate holds the bid whatever the others score");

    answer_hse(&mut w, reqs.iter().take(4).chain(reqs.last()).map(|req| (*req, Met, true)).collect());
    assert!(rail(&w, at).is_ready(), "every gate closed, and the others at 80%");
    set_rules(&mut w, ReleaseRule::Overall(Threshold::new(9_000).unwrap()), &[]);
    let overall = rail(&w, at);
    assert_eq!(overall.score.all.basis_points(), Some(8_333));
    assert!(!overall.blocked && !overall.is_ready(), "83% is short of 90%");
}

#[test]
fn fr_41_a_clause_that_names_a_listed_component_is_a_gate_whichever_came_first() {
    let (mut w, reqs) = World::open_tender(|w| vec![ReqSpec::weighted(w.hse_section, 1_000); 2]);
    let at = "2027-01-11T09:00:00Z";
    assert!(!rail(&w, at).blocked);
    let quote = w.state().requirements[&reqs[0]].quote.clone();
    set_rules(&mut w, ReleaseRule::default(), &[quote.as_str()]);
    let listed = w.state();
    assert_eq!(listed.requirements[&reqs[0]].listed_as.as_ref(), Some(&quote));
    assert!(rail(&w, at).blocked);
    let doc_id = w.add_document(DocKind::Annex, 1);
    let late = w.extract(doc_id, &[ReqSpec::weighted(w.hse_section, 1_000)]);
    assert!(w.state().requirements[&late[0]].is_gate(), "a document that comes after the list is held against it too");
    set_rules(&mut w, ReleaseRule::default(), &[]);
    assert!(!rail(&w, at).blocked, "a component that leaves the list takes its gates with it");
    assert_eq!(w.state().rule_changes.len(), 2, "and both changes stay on record");
}

#[test]
fn fr_33_the_action_bucket_groups_what_is_left_by_owner_with_blockers_first() {
    let (mut w, reqs) = World::open_tender(|w| {
        vec![
            ReqSpec::weighted(w.hse_section, 1_000),
            ReqSpec::pass_fail(w.hse_section),
            ReqSpec::weighted(w.hse_section, 1_000),
            ReqSpec::weighted(w.finance_section, 1_000),
        ]
    });
    answer_hse(&mut w, vec![(reqs[0], Met, true)]);
    let item_id: MissingItemId = w.fresh();
    let missing = MissingItemOpened {
        item_id,
        req_id: reqs[2],
        brief: text("Environmental management plan"),
        required_format: None,
        standard_ref: Some("ISO 14001".into()),
        source_hint: None,
        owner_key_id: w.bid_manager,
        due_date: Some(date("2027-02-01")),
    };
    w.write(w.hse_lead, EventBody::MissingItemOpened(missing));

    let bucket = action_bucket(&w.state(), date("2027-01-11"));
    let hse: Vec<_> = bucket[&w.hse_lead].iter().map(|i| (i.req_id, i.kind, i.holds_release)).collect();
    assert_eq!(hse, [(reqs[1], ActionKind::UnmetRequirement, true)], "the met and the handed-off items are not listed");
    let chased = &bucket[&w.bid_manager];
    assert_eq!(chased.len(), 1);
    assert_eq!(chased[0].kind, ActionKind::MissingDocument { item_id });
    assert_eq!(bucket[&w.finance_lead].len(), 1);
    assert!(!bucket.contains_key(&w.authority));

    // An addendum withdraws the clause, so nobody has to find its document any more.
    let withdrawn = RequirementsExtracted {
        doc_id: w.add_document(DocKind::Addendum { addendum_no: 1 }, 2),
        requirements: vec![],
        superseded: vec![Superseded { req_id: reqs[2], by: Supersession::Withdrawn }],
    };
    w.write(w.bid_manager, EventBody::RequirementsExtracted(withdrawn));
    assert!(!action_bucket(&w.state(), date("2027-01-11")).contains_key(&w.bid_manager));
}

/// Four days are left. The advice reads the score that the rule asks for, as the band does.
#[test]
fn an_15_the_advice_follows_the_rule_of_the_bid() {
    use kotev_domain::time::UtcMillis;
    use kotev_readiness::{BidRecommendation, bid_advisory};

    let (mut w, reqs) = World::open_tender(|w| {
        vec![
            ReqSpec::pass_fail(w.hse_section),
            ReqSpec::weighted(w.hse_section, 1_000),
            ReqSpec::weighted(w.hse_section, 1_000),
        ]
    });
    let met = reqs[..2].iter().map(|req_id| World::entry(*req_id, Met, vec![evidence(1, None)])).collect();
    w.answer(w.hse_lead, w.hse_section, met).unwrap();
    let deadline = w.state().tender.as_ref().unwrap().confirmed.as_ref().unwrap().deadline.at;
    let now = UtcMillis::new(deadline.get() - 4 * 86_400_000).unwrap();
    let advice = |w: &World| {
        let readiness = Rail.compute(&w.state(), now);
        (readiness.band, bid_advisory(&w.state(), &readiness, &[], now).recommendation)
    };
    set_rules(&mut w, ReleaseRule::Overall(Threshold::new(9_000).unwrap()), &[]);
    assert_eq!(advice(&w), (Some(Band::Intermediate), BidRecommendation::ConditionalBid), "two of three");
    set_rules(&mut w, ReleaseRule::Others(Threshold::new(8_000).unwrap()), &[]);
    assert_eq!(advice(&w), (Some(Band::NoGo), BidRecommendation::NoBidWatch), "one of two beside the gate");
}

#[test]
fn an_15_action_bucket_ranks_score_impact_and_computes_forecast_advisory_and_expiring_evidence() {
    use kotev_readiness::{
        BidRecommendation, ForecastRisk, HistoricalOutcomeSample, SnapshotSample, bid_advisory, expiring_evidence,
        forecast_readiness, wilson_ci_95_bp,
    };

    let (mut w, reqs) = World::open_tender(|w| {
        vec![
            ReqSpec::weighted(w.hse_section, 1_000),
            ReqSpec::weighted(w.hse_section, 4_000),
            ReqSpec::pass_fail(w.hse_section),
        ]
    });
    let entry = World::entry(reqs[0], Met, vec![evidence(1, Some("2027-01-20"))]);
    w.answer(w.hse_lead, w.hse_section, vec![entry]).unwrap();

    let bucket = action_bucket(&w.state(), date("2027-01-11"));
    let hse = &bucket[&w.hse_lead];
    let ranked: Vec<_> = hse.iter().map(|i| (i.req_id, i.holds_release)).collect();
    assert_eq!(ranked, [(reqs[1], true), (reqs[2], true)], "a critical one at zero and an open gate both hold the bid");
    assert!(hse[0].score_impact_bp > 6_000);

    let expiring = expiring_evidence(&w.state(), date("2027-01-11"), 30);
    assert_eq!(expiring.len(), 1);
    assert_eq!(expiring[0].days_remaining, 9);

    let insufficient = forecast_readiness(
        &[SnapshotSample { computed_at: ts("2027-01-11T09:00:00Z"), score_bp: 2_000, blocked: true }],
        Some(2_000),
        9_900,
        true,
        Some(ts("2027-02-01T09:00:00Z")),
        ts("2027-01-11T09:00:00Z"),
    );
    assert_eq!(insufficient.risk, ForecastRisk::InsufficientData);
    assert_eq!(insufficient.velocity_bp_per_day, None);

    let tracked = forecast_readiness(
        &[
            SnapshotSample { computed_at: ts("2027-01-10T09:00:00Z"), score_bp: 5_000, blocked: false },
            SnapshotSample { computed_at: ts("2027-01-12T09:00:00Z"), score_bp: 7_000, blocked: false },
            SnapshotSample { computed_at: ts("2027-01-14T09:00:00Z"), score_bp: 9_000, blocked: false },
        ],
        Some(9_000),
        9_900,
        false,
        Some(ts("2027-01-20T09:00:00Z")),
        ts("2027-01-14T09:00:00Z"),
    );
    assert_eq!(tracked.velocity_bp_per_day, Some(1_000));
    assert_eq!(tracked.estimated_days_to_go, Some(1));
    assert_eq!(tracked.risk, ForecastRisk::OnTrack);

    let readiness = rail(&w, "2027-01-11T09:00:00Z");
    let small_history = vec![HistoricalOutcomeSample { score_bps: Some(9_900), won: true, decided: true }; 4];
    let suppressed = bid_advisory(&w.state(), &readiness, &small_history, ts("2027-01-11T09:00:00Z"));
    assert_eq!(suppressed.historical_win_rate_bp, None);
    assert_eq!(suppressed.recommendation, BidRecommendation::ConditionalBid);

    let full_history = vec![
        HistoricalOutcomeSample { score_bps: Some(9_900), won: true, decided: true },
        HistoricalOutcomeSample { score_bps: Some(9_950), won: true, decided: true },
        HistoricalOutcomeSample { score_bps: Some(9_900), won: true, decided: true },
        HistoricalOutcomeSample { score_bps: Some(9_200), won: false, decided: true },
        HistoricalOutcomeSample { score_bps: Some(9_910), won: true, decided: true },
    ];
    let advised = bid_advisory(&w.state(), &readiness, &full_history, ts("2027-01-11T09:00:00Z"));
    assert_eq!(advised.historical_win_rate_bp, Some(8_000));
    assert_eq!((advised.historical_win_ci_low_bp, advised.historical_win_ci_high_bp), {
        let (lo, hi) = wilson_ci_95_bp(4, 5);
        (Some(lo), Some(hi))
    });
    assert_ne!(advised.counterfactuals.len(), 0);
}

#[test]
fn the_forecast_names_no_day_when_only_open_gates_hold_the_bid() {
    use kotev_readiness::{ForecastRisk, SnapshotSample, forecast_readiness};

    let now = ts("2027-01-14T09:00:00Z");
    let climbing = [("2027-01-10T09:00:00Z", 5_000), ("2027-01-12T09:00:00Z", 7_000), ("2027-01-14T09:00:00Z", 9_000)]
        .map(|(at, score_bp)| SnapshotSample { computed_at: ts(at), score_bp, blocked: true });
    let of =
        |blocked| forecast_readiness(&climbing, Some(9_000), 8_000, blocked, Some(ts("2027-01-20T09:00:00Z")), now);
    assert_eq!((of(true).estimated_days_to_go, of(true).risk), (None, ForecastRisk::AtRisk));
    assert_eq!((of(false).estimated_days_to_go, of(false).risk), (Some(0), ForecastRisk::OnTrack));
}

fn count(world: &mut World, req_id: ReqId, counting: Counting) {
    let ruled = CountingRuled { req_id, counting, reason: text("Read with the lead") };
    world.write(world.authority, EventBody::CountingRuled(ruled));
}

const AS_READ: Counting = Counting { importance: Importance::Normal, needs_document: true, applies: true };
const NOON: &str = "2027-01-11T09:00:00Z";

/// 29 requirements that are met, and one that counts three times: 29 of 32.
#[test]
fn fr_95_a_critical_requirement_at_zero_holds_the_bid_whatever_the_score() {
    let (mut w, reqs) = World::open_tender(|w| vec![ReqSpec::weighted(w.hse_section, 1_000); 30]);
    count(&mut w, reqs[29], Counting { importance: Importance::Critical, ..AS_READ });
    let met: Vec<_> = reqs[..29].iter().map(|r| (*r, Met, true)).collect();
    answer_hse(&mut w, met.clone());
    let held = rail(&w, NOON);
    assert_eq!((held.score.others.basis_points(), held.band), (Some(9_062), Some(Band::Go)));
    assert_eq!((held.open_critical, held.is_ready(), held.is_good()), (1, false, false));

    answer_hse(&mut w, met.into_iter().chain([(reqs[29], PartlyMet, false)]).collect());
    let begun = rail(&w, NOON);
    assert_eq!((begun.open_critical, begun.is_ready()), (0, true), "somebody has begun to meet it");
}

#[test]
fn fr_95_a_bid_is_good_from_80_and_may_go_out_from_90_percent() {
    for (met, good, ready, close_call) in
        [(7, false, false, false), (8, true, false, false), (9, false, true, true), (10, false, true, false)]
    {
        let (mut w, reqs) = World::open_tender(|w| vec![ReqSpec::weighted(w.hse_section, 1_000); 10]);
        answer_hse(&mut w, reqs[..met].iter().map(|r| (*r, Met, true)).collect());
        let readiness = rail(&w, NOON);
        let said = (readiness.is_good(), readiness.is_ready(), readiness.close_call);
        assert_eq!(said, (good, ready, close_call), "{met} of 10");
    }
}

#[test]
fn fr_95_a_score_two_points_from_the_least_one_is_a_close_call() {
    for (met, close_call) in [(43, false), (44, true), (46, true), (47, false)] {
        let (mut w, reqs) = World::open_tender(|w| vec![ReqSpec::weighted(w.hse_section, 1_000); 50]);
        answer_hse(&mut w, reqs[..met].iter().map(|r| (*r, Met, true)).collect());
        assert_eq!(rail(&w, NOON).close_call, close_call, "{met} of 50");
    }
}

/// It is first in the list of its owner, as an open gate is.
#[test]
fn fr_33_a_critical_requirement_at_zero_is_a_stopper() {
    let (mut w, reqs) = World::open_tender(|w| vec![ReqSpec::weighted(w.hse_section, 1_000); 2]);
    count(&mut w, reqs[1], Counting { importance: Importance::Critical, ..AS_READ });
    let stoppers = |w: &World| -> Vec<_> {
        action_bucket(&w.state(), date("2027-01-11"))[&w.hse_lead].iter().map(|i| (i.req_id, i.holds_release)).collect()
    };
    assert_eq!(stoppers(&w), [(reqs[1], true), (reqs[0], false)]);
    answer_hse(&mut w, vec![(reqs[1], PartlyMet, false)]);
    assert!(stoppers(&w).iter().all(|(_, holds)| !holds));
}

#[test]
fn an_15_nobody_is_warned_of_a_document_that_the_bid_does_not_ask_for() {
    let (mut w, reqs) = World::open_tender(|w| vec![ReqSpec::pass_fail(w.hse_section); 3]);
    let entries = (1..).zip(&reqs).map(|(n, r)| World::entry(*r, Met, vec![evidence(n, Some("2027-01-20"))])).collect();
    w.answer(w.hse_lead, w.hse_section, entries).unwrap();
    let eased = [Counting { applies: false, ..AS_READ }, Counting { needs_document: false, ..AS_READ }];
    for (req_id, counting) in reqs.iter().zip(eased) {
        let reason = text("The buyer answered question 7");
        w.write(w.authority, EventBody::CountingRuled(CountingRuled { req_id: *req_id, counting, reason }));
    }
    let warned: Vec<_> = expiring_evidence(&w.state(), date("2027-01-11"), 30).iter().map(|a| a.req_id).collect();
    assert_eq!(warned, [reqs[2]]);
}

#[test]
fn fr_40_what_does_not_apply_leaves_the_score_and_is_counted_by_name() {
    let (mut w, reqs) = World::open_tender(|w| vec![ReqSpec::weighted(w.hse_section, 1_000); 5]);
    answer_hse(&mut w, vec![(reqs[0], Met, true), (reqs[1], Met, false), (reqs[2], PartlyMet, false)]);
    count(&mut w, reqs[1], Counting { needs_document: false, ..AS_READ });
    count(&mut w, reqs[3], Counting { applies: false, ..AS_READ });
    let readiness = rail(&w, NOON);
    // 1 + 1 + 1/4 of 4.
    assert_eq!(readiness.score.others.basis_points(), Some(5_625));
    let counts = ItemCounts {
        answered: 2,
        partly_answered: 1,
        unanswered: 1,
        with_document: 1,
        document_missing: 2,
        not_applicable: 1,
    };
    assert_eq!(readiness.counts(), counts);
    let hse = readiness.sections.iter().find(|s| s.section_id == w.hse_section).unwrap();
    assert_eq!(hse.lines[1].reason, ScoreReason::MetWithoutNeedOfEvidence);
}

/// The whole is the sum of its parts, and nobody has to believe the app: the lines alone give the same score.
#[test]
fn fr_42_the_lines_of_the_sections_add_up_to_the_score_of_the_bid() {
    let (mut w, reqs) = World::open_tender(|w| {
        let mut specs = vec![ReqSpec::weighted(w.hse_section, 1_000); 4];
        specs.extend([ReqSpec::pass_fail(w.finance_section), ReqSpec::weighted(w.finance_section, 3_000)]);
        specs
    });
    answer_hse(&mut w, vec![(reqs[0], Met, true), (reqs[1], Met, false), (reqs[2], PartlyMet, false)]);
    let readiness = rail(&w, NOON);
    let mut again = Scored::default();
    for line in readiness.sections.iter().flat_map(|s| &s.lines) {
        again.add(line.weight, line.score, line.is_gate);
    }
    assert_eq!(again, readiness.score);
    assert_eq!(readiness.sections.iter().fold(Scored::default(), |sum, s| sum.merged(s.score)), readiness.score);
}

#[test]
fn fr_42_a_move_of_the_score_splits_into_scope_expiry_and_work() {
    let rule = ReleaseRule::default();
    let (mut w, reqs) = World::open_tender(|w| vec![ReqSpec::weighted(w.hse_section, 1_000); 4]);
    let entries = vec![
        World::entry(reqs[0], Met, vec![evidence(1, Some("2027-01-20"))]),
        World::entry(reqs[1], Met, vec![evidence(2, None)]),
    ];
    w.answer(w.hse_lead, w.hse_section, entries.clone()).unwrap();
    let before = rail(&w, NOON);
    assert_eq!(before.score.others.basis_points(), Some(5_000));

    let later = rail(&w, "2027-01-21T09:00:00Z");
    let expired = ScoreChange { scope_bp: 0, expired_bp: -1_250, work_bp: 0 };
    assert_eq!(explain_change((&before, rule), (&later, rule)), Some(expired), "nobody did anything");

    count(&mut w, reqs[3], Counting { applies: false, ..AS_READ });
    let more = entries.into_iter().chain([World::entry(reqs[2], PartlyMet, vec![evidence(3, None)])]).collect();
    w.answer(w.hse_lead, w.hse_section, more).unwrap();
    let after = rail(&w, "2027-01-21T09:00:00Z");
    let change = explain_change((&before, rule), (&after, rule)).unwrap();
    // 2 of 3 without the one that does not apply, then half of the certificate, then half an answer more.
    assert_eq!(change, ScoreChange { scope_bp: 1_666, expired_bp: -1_666, work_bp: 1_666 });
    let moved = i32::from(after.score.others.basis_points().unwrap()) - 5_000;
    assert_eq!(change.total(), moved);
}
