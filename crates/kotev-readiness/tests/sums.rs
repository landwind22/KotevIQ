//! The sums that people act on, against numbers worked out by hand: the forecast, the interval, the impact of an action,
//! the advice to bid and the history. Mutation tests showed that nobody would have noticed most changes to them (ADR-0088).
#![allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

use kotev_app::ports::ReadinessCalculator as _;
use kotev_domain::event::{CountingRuled, EventBody, MissingItemOpened};
use kotev_domain::ids::ReqId;
use kotev_domain::learning::LossReason;
use kotev_domain::tender::RequirementStatus::{Met, PartlyMet};
use kotev_domain::tender::{Counting, Importance};
use kotev_domain::time::UtcMillis;
use kotev_readiness::winning::{BidProfile, DecidedBid, Factor, Seen, winning_history};
use kotev_readiness::{
    ActionKind, AdvisoryDimensionCode as Code, AdvisoryDimensionStatus as Status, BidAdvisory, BidRecommendation,
    ForecastRisk, HistoricalOutcomeSample, Rail, ReadinessForecast, SnapshotSample, action_bucket, bid_advisory,
    expiring_evidence, forecast_readiness, wilson_ci_95_bp,
};
use kotev_testkit::fixtures::{date, evidence, text, ts};
use kotev_testkit::{ReqSpec, World};

const MINUTE: i64 = 60_000;
const DAY: i64 = 1_440 * MINUTE;

fn after(millis: i64) -> UtcMillis {
    UtcMillis::new(ts("2027-01-10T00:00:00Z").get() + millis).unwrap()
}

/// Snapshots at `(time, score)`, with a score now of `score` and `target` to reach.
fn forecast(points: &[(i64, u16)], score: u16, target: u16, deadline: Option<i64>) -> ReadinessForecast {
    let taken: Vec<_> = points
        .iter()
        .map(|(at, score_bp)| SnapshotSample { computed_at: after(*at), score_bp: *score_bp, blocked: false })
        .collect();
    let now = after(points.last().map_or(0, |(at, _)| *at));
    let deadline = deadline.map(|left| UtcMillis::new(now.get() + left).unwrap());
    forecast_readiness(&taken, Some(score), target, false, deadline, now)
}

#[test]
fn an_15_a_forecast_follows_the_line_that_fits_the_snapshots_best() {
    // By hand: the days average 4/3 and the scores 2,500, so the line climbs 5,500 / (14/3) = 1,178.57 a day.
    let points = [(0, 1_000), (DAY, 2_000), (3 * DAY, 4_500)];
    let two_days = forecast(&points, 4_500, 9_000, Some(2 * DAY));
    assert_eq!((two_days.snapshots_used, two_days.velocity_bp_per_day), (3, Some(1_179)));
    assert_eq!(two_days.estimated_days_to_go, Some(4), "4,500 / 1,178.57 = 3.8");
    assert_eq!((two_days.projected_bp_at_deadline, two_days.risk), (Some(6_857), ForecastRisk::AtRisk));

    let four_days = forecast(&points, 4_500, 9_000, Some(4 * DAY));
    assert_eq!((four_days.projected_bp_at_deadline, four_days.risk), (Some(9_214), ForecastRisk::OnTrack));
}

#[test]
fn an_15_a_forecast_that_ends_on_the_target_is_on_track_and_one_after_the_deadline_adds_nothing() {
    let points = [(0, 1_000), (DAY, 2_000), (2 * DAY, 3_000)];
    let just = forecast(&points, 3_000, 5_000, Some(2 * DAY));
    assert_eq!((just.projected_bp_at_deadline, just.risk), (Some(5_000), ForecastRisk::OnTrack));
    let late = forecast(&points, 3_000, 5_000, Some(-2 * DAY));
    assert_eq!((late.projected_bp_at_deadline, late.risk), (Some(3_000), ForecastRisk::AtRisk));
    let open = forecast(&points, 3_000, 5_000, None);
    assert_eq!((open.projected_bp_at_deadline, open.risk), (None, ForecastRisk::AtRisk));
}

#[test]
fn an_15_a_forecast_names_no_day_for_a_score_that_hardly_moves_or_falls() {
    let days = |points: &[(i64, u16)]| forecast(points, 2, 9_000, None).estimated_days_to_go;
    assert_eq!(days(&[(0, 0), (DAY, 1), (2 * DAY, 2)]), None, "one point in a day says nothing");
    assert_eq!(days(&[(0, 0), (DAY, 2), (2 * DAY, 4)]), Some(3_650), "ten years is the most it names");
    let falling = forecast(&[(0, 3_000), (DAY, 2_000), (2 * DAY, 1_000)], 1_000, 9_000, Some(DAY));
    assert_eq!((falling.velocity_bp_per_day, falling.estimated_days_to_go), (Some(-1_000), None));
    assert_eq!(falling.projected_bp_at_deadline, Some(0));
}

#[test]
fn an_15_two_snapshots_or_less_than_an_hour_give_no_forecast() {
    let two = [(0, 1_000), (DAY, 9_000)];
    let short = [(0, 1_000), (30 * MINUTE, 5_000), (59 * MINUTE, 9_000)];
    for points in [&two[..], &short[..]] {
        for (score, days, risk) in [
            (8_999, None, ForecastRisk::InsufficientData),
            (9_000, Some(0), ForecastRisk::OnTrack),
            (9_001, Some(0), ForecastRisk::OnTrack),
        ] {
            let found = forecast(points, score, 9_000, Some(DAY));
            assert_eq!((found.velocity_bp_per_day, found.projected_bp_at_deadline), (None, None), "{score}");
            assert_eq!((found.estimated_days_to_go, found.risk), (days, risk), "{score}");
        }
        let taken: Vec<_> = points
            .iter()
            .map(|(at, _)| SnapshotSample { computed_at: after(*at), score_bp: 0, blocked: true })
            .collect();
        let held = forecast_readiness(&taken, Some(9_500), 9_000, true, None, after(DAY));
        assert_eq!((held.estimated_days_to_go, held.risk), (None, ForecastRisk::InsufficientData));
        let unscored = forecast_readiness(&taken, None, 9_000, false, None, after(DAY));
        assert_eq!((unscored.estimated_days_to_go, unscored.risk), (None, ForecastRisk::InsufficientData));
    }
    let an_hour = forecast(&[(0, 5_000), (30 * MINUTE, 5_000), (60 * MINUTE, 5_000)], 5_000, 9_000, None);
    assert_eq!((an_hour.velocity_bp_per_day, an_hour.risk), (Some(0), ForecastRisk::AtRisk));
}

/// Published values of the Wilson interval, rounded to a hundredth of a percent.
#[test]
fn an_15_the_interval_of_a_share_is_the_one_of_wilson() {
    for (won, of, interval) in [
        (4, 5, (3_755, 9_638)),
        (0, 10, (0, 2_775)),
        (10, 10, (7_225, 10_000)),
        (50, 100, (4_038, 5_962)),
        (0, 0, (0, 10_000)),
        (3, 2, (3_424, 10_000)),
    ] {
        assert_eq!(wilson_ci_95_bp(won, of), interval, "{won} of {of}");
    }
}

fn answer(world: &mut World, answers: &[(ReqId, kotev_domain::tender::RequirementStatus, Option<&str>)]) {
    let entries = (1..)
        .zip(answers)
        .map(|(n, (req, status, expires))| World::entry(*req, *status, vec![evidence(n, *expires)]))
        .collect();
    world.answer(world.hse_lead, world.hse_section, entries).unwrap();
}

fn look_for(world: &mut World, req_id: ReqId) {
    let item = MissingItemOpened {
        item_id: world.fresh(),
        req_id,
        brief: text("Method statement"),
        required_format: None,
        standard_ref: None,
        source_hint: None,
        owner_key_id: world.bid_manager,
        due_date: None,
    };
    world.write(world.hse_lead, EventBody::MissingItemOpened(item));
}

#[test]
fn fr_33_the_impact_of_an_action_is_its_share_of_what_counts() {
    let (mut w, reqs) = World::open_tender(|w| {
        let optional = ReqSpec { mandatory: false, ..ReqSpec::weighted(w.hse_section, 9_000) };
        vec![
            ReqSpec::weighted(w.hse_section, 1_000),
            ReqSpec::weighted(w.hse_section, 3_000),
            ReqSpec::weighted(w.hse_section, 4_000),
            ReqSpec::weighted(w.hse_section, 9_000),
            optional,
        ]
    });
    let left_out = Counting { importance: Importance::Normal, needs_document: true, applies: false };
    let reason = text("The buyer answered question 7");
    w.write(w.authority, EventBody::CountingRuled(CountingRuled { req_id: reqs[3], counting: left_out, reason }));
    look_for(&mut w, reqs[1]);
    look_for(&mut w, reqs[4]);
    let of = |w: &World, key| -> Vec<_> {
        let bucket = action_bucket(&w.state(), date("2027-01-11"));
        bucket[&key].iter().map(|item| (item.req_id, item.score_impact_bp)).collect()
    };
    assert_eq!(of(&w, w.hse_lead), [(reqs[2], 5_000), (reqs[0], 1_250)], "shares of 8,000, and each action once");
    assert_eq!(of(&w, w.bid_manager), [(reqs[1], 3_750), (reqs[4], 0)], "an optional one adds nothing");
    let bucket = action_bucket(&w.state(), date("2027-01-11"));
    assert!(bucket[&w.bid_manager].iter().all(|item| matches!(item.kind, ActionKind::MissingDocument { .. })));

    answer(&mut w, &[(reqs[2], PartlyMet, None), (reqs[0], Met, None)]);
    assert_eq!(of(&w, w.hse_lead), [(reqs[2], 2_500)], "half of it is there");
}

#[test]
fn an_15_a_document_is_named_when_it_ends_soon_or_before_the_deadline() {
    let (mut w, reqs) = World::open_tender(|w| {
        let mut specs = vec![ReqSpec::weighted(w.hse_section, 1_000); 5];
        specs.push(ReqSpec::pass_fail(w.hse_section));
        specs
    });
    // The deadline is on 10 March 2027.
    let ends = ["2027-01-16", "2027-03-09", "2027-03-10", "2027-03-11", "2027-01-10", "2027-02-01"];
    let answers: Vec<_> = reqs.iter().zip(ends).map(|(req, end)| (*req, Met, Some(end))).collect();
    answer(&mut w, &answers);
    let named = |today: &str| -> Vec<_> {
        let alerts = expiring_evidence(&w.state(), date(today), 5);
        alerts
            .iter()
            .map(|a| {
                let which = reqs.iter().position(|req| *req == a.req_id).unwrap();
                (which, a.days_remaining, a.blocks_gate, a.expires_before_deadline)
            })
            .collect()
    };
    let early = [(5, 21, true, true), (4, -1, false, true), (0, 5, false, true), (1, 57, false, true)];
    assert_eq!(named("2027-01-11"), early, "the gate first, then the one that ends first");
    let late: Vec<_> = named("2027-03-05").into_iter().filter(|(which, ..)| [2, 3].contains(which)).collect();
    assert_eq!(late, [(2, 5, false, false)], "five days are within the five, and six are not");
}

fn status(advice: &BidAdvisory, code: Code) -> Status {
    advice.dimensions.iter().find(|dimension| dimension.code == code).unwrap().status
}

/// The advice `days` before the deadline.
fn advise(w: &World, days: i64, history: &[HistoricalOutcomeSample]) -> BidAdvisory {
    let now = UtcMillis::new(World::deadline().at.get() - days * DAY).unwrap();
    bid_advisory(&w.state(), &Rail.compute(&w.state(), now), history, now)
}

#[test]
fn an_15_the_advice_rests_on_the_days_that_are_left() {
    let (w, _) = World::open_tender(|w| vec![ReqSpec::weighted(w.hse_section, 1_000)]);
    let margin = |days| status(&advise(&w, days, &[]), Code::ScheduleMargin);
    assert_eq!([14, 13, 5, 4].map(margin), [Status::Strong, Status::Caution, Status::Caution, Status::Critical]);
    assert_eq!(advise(&w, 9, &[]).days_to_deadline, Some(9));
    let little = |days| advise(&w, days, &[]).recommendation;
    assert_eq!([5, 4].map(little), [BidRecommendation::ConditionalBid, BidRecommendation::NoBidWatch]);
}

#[test]
fn an_15_a_high_score_with_an_open_gate_is_no_bid_in_the_last_two_days() {
    let (mut w, reqs) = World::open_tender(|w| {
        let mut specs = vec![ReqSpec::weighted(w.hse_section, 1_000); 9];
        specs.push(ReqSpec::pass_fail(w.hse_section));
        specs
    });
    let mut answers: Vec<_> = reqs[..9].iter().map(|req| (*req, Met, None)).collect();
    answer(&mut w, &answers);
    let advice = |w: &World, days| {
        let advice = advise(w, days, &[]);
        (advice.recommendation, status(&advice, Code::GateCompliance), advice.counterfactuals.len())
    };
    assert_eq!(advice(&w, 3), (BidRecommendation::ConditionalBid, Status::Critical, 1));
    assert_eq!(advice(&w, 2), (BidRecommendation::NoBidWatch, Status::Critical, 1));

    answers.push((reqs[9], Met, None));
    answer(&mut w, &answers);
    assert_eq!(advice(&w, 2), (BidRecommendation::GoBid, Status::Strong, 0));
}

#[test]
fn an_15_a_score_below_the_threshold_with_no_gate_open_is_a_condition_up_to_the_last_day() {
    for (met, days, said, score) in [
        (6, 1, BidRecommendation::ConditionalBid, Status::Caution),
        (5, 1, BidRecommendation::NoBidWatch, Status::Critical),
        (5, 5, BidRecommendation::ConditionalBid, Status::Critical),
        (9, 1, BidRecommendation::GoBid, Status::Strong),
    ] {
        let (mut w, reqs) = World::open_tender(|w| vec![ReqSpec::weighted(w.hse_section, 1_000); 10]);
        answer(&mut w, &reqs[..met].iter().map(|req| (*req, Met, None)).collect::<Vec<_>>());
        let advice = advise(&w, days, &[]);
        assert_eq!((advice.recommendation, status(&advice, Code::ReadinessScore)), (said, score), "{met} of 10");
    }
    let (w, _) = World::open_tender(|_| vec![]);
    let advice = advise(&w, 9, &[]);
    assert_eq!(advice.recommendation, BidRecommendation::InsufficientEvidence);
    assert_eq!(status(&advice, Code::ReadinessScore), Status::InsufficientData);
}

#[test]
fn an_15_the_three_actions_that_lift_the_bid_most_stand_there_with_a_gate_first() {
    let (mut w, reqs) = World::open_tender(|w| {
        let weighted = [2_000, 3_000, 1_000, 4_000, 9_000].map(|weight| ReqSpec::weighted(w.hse_section, weight));
        let optional = ReqSpec { mandatory: false, ..ReqSpec::weighted(w.hse_section, 9_000) };
        weighted.into_iter().chain([ReqSpec::pass_fail(w.hse_section), optional]).collect()
    });
    answer(&mut w, &[(reqs[4], Met, None)]);
    let lifts: Vec<_> =
        advise(&w, 9, &[]).counterfactuals.iter().map(|c| (c.req_id, c.blocks_gate, c.score_impact_bp)).collect();
    assert_eq!(lifts, [(reqs[5], true, 500), (reqs[3], false, 2_000), (reqs[1], false, 1_500)]);
}

#[test]
fn an_15_evidence_that_ends_is_a_caution_and_is_critical_for_a_gate_or_once_it_has_ended() {
    // The advice is asked on 1 March 2027.
    for (gate, ends, expected) in [
        (false, "2028-01-01", Status::Strong),
        (false, "2027-03-02", Status::Caution),
        (false, "2027-03-01", Status::Critical),
        (true, "2027-03-02", Status::Critical),
    ] {
        let spec = |section| if gate { ReqSpec::pass_fail(section) } else { ReqSpec::weighted(section, 1_000) };
        let (mut w, reqs) = World::open_tender(|w| vec![spec(w.hse_section)]);
        answer(&mut w, &[(reqs[0], Met, Some(ends))]);
        assert_eq!(status(&advise(&w, 9, &[]), Code::EvidenceFreshness), expected, "{gate} {ends}");
    }
}

#[test]
fn an_15_the_history_counts_decided_bids_only_and_from_the_fifth() {
    let (w, _) = World::open_tender(|w| vec![ReqSpec::weighted(w.hse_section, 1_000)]);
    let sample = |won, decided| HistoricalOutcomeSample { score_bps: None, won, decided };
    let history = |won: usize, lost: usize| {
        let mut bids = vec![sample(true, true); won];
        bids.extend(vec![sample(false, true); lost]);
        bids.extend([sample(false, false); 3]);
        let advice = advise(&w, 9, &bids);
        (advice.historical_sample_size, advice.historical_win_rate_bp, status(&advice, Code::HistoricalWinRate))
    };
    assert_eq!(history(4, 0), (4, None, Status::InsufficientData));
    assert_eq!(history(5, 0), (5, Some(10_000), Status::Strong));
    assert_eq!(history(4, 4), (8, Some(5_000), Status::Strong));
    assert_eq!(history(2, 6), (8, Some(2_500), Status::Caution));
    assert_eq!(history(1, 7), (8, Some(1_250), Status::Critical));
}

fn decided(won: bool, profile: BidProfile) -> DecidedBid {
    DecidedBid { won, profile, lost_because: None, debrief: String::new() }
}

const NOTHING: Seen = Seen { score_bp: None, open_gates: 0, overrides: 0, addenda: 0, deadline_changes: 0 };

/// Three bids that have something and were won, and three without it that were lost.
fn split(with: &BidProfile, without: &BidProfile) -> Vec<DecidedBid> {
    [(true, with), (false, without)].iter().flat_map(|(won, own)| vec![decided(*won, (*own).clone()); 3]).collect()
}

#[test]
fn fr_109_each_thing_that_the_app_saw_is_compared_on_its_own() {
    let seen = |seen| BidProfile { seen: Some(seen), ..BidProfile::default() };
    let score = |score_bp| Seen { score_bp: Some(score_bp), ..NOTHING };
    for (with, without, factor) in [
        (score(9_000), score(8_999), Factor::ReadyAtRelease),
        (Seen { open_gates: 1, ..NOTHING }, NOTHING, Factor::OpenGate),
        (Seen { overrides: 1, ..NOTHING }, NOTHING, Factor::MetByReason),
        (Seen { addenda: 1, ..NOTHING }, NOTHING, Factor::Addenda),
        (Seen { deadline_changes: 1, ..NOTHING }, NOTHING, Factor::DeadlineMoved),
    ] {
        let history = winning_history(&split(&seen(with), &seen(without)), &seen(with));
        let [pattern] = history.patterns.as_slice() else { unreachable!("{factor:?}: {history:?}") };
        assert_eq!((&pattern.factor, pattern.in_this_bid), (&factor, true));
        assert_eq!((pattern.with.rate_bp, pattern.without.rate_bp), (10_000, 0), "{factor:?}");
    }
}

#[test]
fn fr_109_one_buyer_under_two_spellings_is_one_buyer_and_an_empty_name_is_none() {
    let buyer = |name: &str| BidProfile { buyer: Some(name.to_owned()), ..BidProfile::default() };
    let mut bids = split(&buyer("Delta Gas  Ltd"), &buyer("Coast Rail"));
    bids[1].profile = buyer(" delta gas ltd ");
    bids.extend([decided(true, buyer(" ")), decided(false, buyer(""))]);
    let history = winning_history(&bids, &buyer("DELTA GAS LTD"));
    let found: Vec<_> = history
        .patterns
        .iter()
        .map(|p| (p.factor.clone(), p.with.won, p.with.bids, p.without.won, p.without.bids, p.in_this_bid))
        .collect();
    let named = |name: &str| Factor::Buyer { name: name.to_owned() };
    assert_eq!(found, [(named("Delta Gas  Ltd"), 3, 3, 0, 3, true), (named("Coast Rail"), 0, 3, 3, 3, false)]);
}

#[test]
fn fr_109_the_shares_and_the_reasons_of_lost_bids_add_up() {
    let mut bids = split(&BidProfile::default(), &BidProfile::default());
    bids.push(decided(false, BidProfile::default()));
    for (bid, reason) in
        [(0, LossReason::Other), (3, LossReason::Other), (4, LossReason::Price), (5, LossReason::Price)]
    {
        bids[bid].lost_because = Some(reason);
    }
    let history = winning_history(&bids, &BidProfile::default());
    let share = history.share.unwrap();
    assert_eq!((history.decided, history.won, share.rate_bp), (7, 3, 4_285));
    assert_eq!((share.low_bp, share.high_bp), wilson_ci_95_bp(3, 7));
    let reasons: Vec<_> = history.lost_because.iter().map(|lost| (lost.reason, lost.bids)).collect();
    assert_eq!(reasons, [(LossReason::Price, 2), (LossReason::Other, 1)], "a won bid has no reason to be lost");
}

#[test]
fn fr_51_the_words_of_ten_debriefs_are_the_ones_that_come_back_on_one_side_only() {
    let mut bids = split(&BidProfile::default(), &BidProfile::default());
    bids.extend((0..4).map(|n| decided(n % 2 == 0, BidProfile::default())));
    for bid in &mut bids {
        // "team" has four letters, "clear" stands on both sides, and each number stands in one debrief.
        bid.debrief =
            if bid.won { "Clear method, strong team. Method!" } else { "Clear offer: price price" }.to_owned();
    }
    bids[0].debrief.push_str(" Unique remark");
    let words = winning_history(&bids, &BidProfile::default()).words.unwrap();
    assert_eq!(
        (words.won, words.lost),
        (vec!["method".to_owned(), "strong".into()], vec!["offer".into(), "price".into()])
    );

    bids[9].debrief = "  ".to_owned();
    assert_eq!(winning_history(&bids, &BidProfile::default()).words, None, "nine are too few");
}

#[test]
fn fr_109_clear_patterns_sort_before_unclear_ones_and_touching_intervals_stay_unclear() {
    let seen = |addenda| BidProfile { seen: Some(Seen { addenda, ..NOTHING }), ..BidProfile::default() };
    let of_count = |won: usize, total: usize, addenda: u32| -> Vec<DecidedBid> {
        (0..total).map(|i| decided(i < won, seen(addenda))).collect()
    };
    let mut reverse_clear = of_count(0, 10, 1);
    reverse_clear.extend(of_count(10, 10, 0));
    let rev_history = winning_history(&reverse_clear, &BidProfile::default());
    let [rev] = rev_history.patterns.as_slice() else { panic!("expected one pattern") };
    assert_eq!((rev.clear, rev.with.high_bp < rev.without.low_bp), (true, true));

    let mut tie_forward = of_count(4, 10, 1);
    tie_forward.extend(of_count(0, 19, 0));
    let forward_history = winning_history(&tie_forward, &BidProfile::default());
    let [pat_forward] = forward_history.patterns.as_slice() else { panic!("expected one pattern") };
    assert_eq!(pat_forward.with.low_bp, pat_forward.without.high_bp);
    assert!(!pat_forward.clear);

    let mut tie_reverse = of_count(0, 19, 1);
    tie_reverse.extend(of_count(4, 10, 0));
    let reverse_history = winning_history(&tie_reverse, &BidProfile::default());
    let [pat_reverse] = reverse_history.patterns.as_slice() else { panic!("expected one pattern") };
    assert_eq!(pat_reverse.without.low_bp, pat_reverse.with.high_bp);
    assert!(!pat_reverse.clear);

    let mut rank_bids = Vec::new();
    for i in 0..11 {
        rank_bids.push(DecidedBid {
            won: i < 10,
            profile: BidProfile { buyer: Some("ClearBuyer".into()), ..BidProfile::default() },
            lost_because: None,
            debrief: String::new(),
        });
    }
    for i in 0..11 {
        rank_bids.push(DecidedBid {
            won: i == 0,
            profile: BidProfile { buyer: Some("OtherClear".into()), ..BidProfile::default() },
            lost_because: None,
            debrief: String::new(),
        });
    }
    for _ in 0..3 {
        rank_bids.push(DecidedBid {
            won: true,
            profile: BidProfile { country: Some("UnclearA".into()), ..BidProfile::default() },
            lost_because: None,
            debrief: String::new(),
        });
        rank_bids.push(DecidedBid {
            won: false,
            profile: BidProfile { country: Some("UnclearB".into()), ..BidProfile::default() },
            lost_because: None,
            debrief: String::new(),
        });
    }
    let ranked = winning_history(&rank_bids, &BidProfile::default()).patterns;
    assert!(ranked.iter().all(|p| !p.in_this_bid));
    let clear_pos = ranked.iter().position(|p| p.clear).unwrap();
    let unclear_pos = ranked.iter().position(|p| !p.clear).unwrap();
    assert!(clear_pos < unclear_pos, "clear pattern must sort ahead of unclear pattern: {ranked:?}");
    assert!(
        ranked[unclear_pos].with.rate_bp.abs_diff(ranked[unclear_pos].without.rate_bp)
            > ranked[clear_pos].with.rate_bp.abs_diff(ranked[clear_pos].without.rate_bp)
    );
}
