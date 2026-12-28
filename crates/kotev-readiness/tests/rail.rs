//! The Compliance Rail against scripted tenders.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

use kotev_app::ports::ReadinessCalculator;
use kotev_domain::event::{EventBody, MissingItemOpened, RequirementsExtracted, Superseded};
use kotev_domain::ids::{MissingItemId, ReqId};
use kotev_domain::readiness::{Band, BandThresholds, ScoreReason, TenderReadiness};
use kotev_domain::tender::{DocKind, RequirementStatus, Score, Supersession};
use kotev_readiness::{ActionKind, Rail, action_bucket};
use kotev_testkit::fixtures::{date, evidence, text, ts};
use kotev_testkit::{ReqSpec, World};

use RequirementStatus::{Met, NotFound, NotMet, PartlyMet};

fn rail(world: &World, at: &str) -> TenderReadiness {
    Rail.compute(&world.state(), BandThresholds::default(), ts(at))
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
    assert_eq!(readiness.tally.basis_points(), Some(9_900));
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
    answer_hse(&mut w, vec![(reqs[0], Met, true), (reqs[1], PartlyMet, false), (reqs[2], NotMet, false)]);

    let readiness = rail(&w, "2027-01-11T09:00:00Z");
    let hse = readiness.sections.iter().find(|s| s.section_id == w.hse_section).unwrap();
    let finance = readiness.sections.iter().find(|s| s.section_id == w.finance_section).unwrap();
    assert_eq!(hse.tally.basis_points(), Some(7_000));
    assert_eq!(hse.band, Some(Band::Intermediate));
    assert_eq!(finance.tally.basis_points(), Some(0));
    assert_eq!(finance.band, Some(Band::NoGo));
    assert_eq!(readiness.tally.basis_points(), Some(3_500), "the tender weighs every requirement, not every section");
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
    assert_eq!(readiness.tally.basis_points(), Some(10_000));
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
    assert_eq!((valid.band, valid.blocked), (Some(Band::Go), false));

    let expired = rail(&w, "2027-02-02T09:00:00Z");
    assert_eq!((expired.band, expired.blocked), (Some(Band::NoGo), true));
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
    let (mut w, reqs) = World::open_tender(|w| vec![ReqSpec::weighted(w.hse_section, 1_000); 5]);
    answer_hse(
        &mut w,
        vec![(reqs[0], Met, true), (reqs[1], PartlyMet, false), (reqs[2], NotMet, false), (reqs[3], NotFound, false)],
    );
    let readiness = rail(&w, "2027-01-11T09:00:00Z");
    let reasons: Vec<_> = readiness.sections[0].lines.iter().map(|l| (l.score, l.reason)).collect();
    assert_eq!(
        reasons,
        [
            (Score::Full, ScoreReason::MetWithEvidence),
            (Score::Half, ScoreReason::PartlyMet),
            (Score::Zero, ScoreReason::NotMet),
            (Score::Zero, ScoreReason::NotFound),
            (Score::Zero, ScoreReason::NotAnsweredYet),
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
fn fr_95_an_organisation_can_tighten_the_bands() {
    let (mut w, reqs) = World::open_tender(|w| vec![ReqSpec::weighted(w.hse_section, 1_000); 2]);
    answer_hse(&mut w, vec![(reqs[0], Met, true), (reqs[1], PartlyMet, false)]);
    let strict = BandThresholds::new(10_000, 8_000).unwrap();
    assert_eq!(Rail.compute(&w.state(), strict, ts("2027-01-11T09:00:00Z")).band, Some(Band::NoGo));
    assert_eq!(rail(&w, "2027-01-11T09:00:00Z").band, Some(Band::Intermediate));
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
    let hse: Vec<_> = bucket[&w.hse_lead].iter().map(|i| (i.req_id, i.kind, i.blocks_gate)).collect();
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
    assert!(hse[0].blocks_gate);
    assert_eq!(hse[1].req_id, reqs[1]);
    assert!(hse[1].score_impact_bp > 6_000);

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
    let suppressed =
        bid_advisory(&w.state(), &readiness, BandThresholds::default(), &small_history, ts("2027-01-11T09:00:00Z"));
    assert_eq!(suppressed.historical_win_rate_bp, None);
    assert_eq!(suppressed.recommendation, BidRecommendation::ConditionalBid);

    let full_history = vec![
        HistoricalOutcomeSample { score_bps: Some(9_900), won: true, decided: true },
        HistoricalOutcomeSample { score_bps: Some(9_950), won: true, decided: true },
        HistoricalOutcomeSample { score_bps: Some(9_900), won: true, decided: true },
        HistoricalOutcomeSample { score_bps: Some(9_200), won: false, decided: true },
        HistoricalOutcomeSample { score_bps: Some(9_910), won: true, decided: true },
    ];
    let advised =
        bid_advisory(&w.state(), &readiness, BandThresholds::default(), &full_history, ts("2027-01-11T09:00:00Z"));
    assert_eq!(advised.historical_win_rate_bp, Some(8_000));
    assert_eq!((advised.historical_win_ci_low_bp, advised.historical_win_ci_high_bp), {
        let (lo, hi) = wilson_ci_95_bp(4, 5);
        (Some(lo), Some(hi))
    });
    assert_ne!(advised.counterfactuals.len(), 0);
}
