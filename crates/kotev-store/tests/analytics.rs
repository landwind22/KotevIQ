//! Integration tests for enterprise analytics persistence, k-anonymous shred ROI rollups,
//! dual-connection WAL concurrency & FR-74 sealing, and incremental O(Δ) audit verification.
#![allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use common::{KEY, raw, service, temp_store};
use kotev_app::ports::{AuditLog as _, PortErrorKind, ReadinessCalculator as _, WorkPackStore as _};
use kotev_domain::audit::AuditEntry;
use kotev_domain::event::{
    EventBody, OutcomeRecorded, RequirementsExtracted, ShredReason, Superseded, TenderShredRequested,
};
use kotev_domain::ids::VersionId;
use kotev_domain::readiness::{Band, READINESS_MODEL, ScoreChange};
use kotev_domain::suggestion::{Checks, Origin, Suggestion, SuggestionSource};
use kotev_domain::tender::{DocKind, LeadDraft, LeadInput, Outcome, PageNo, RequirementStatus, Supersession};
use kotev_store::{
    AiTelemetryEvent, MIN_ROI_COHORT_TENDERS, NewMatchRating, StepKind, Store, StoredEvalRun, StoredEvaluatorScorecard,
    SuggestionDecision, SuggestionStep,
};
use kotev_testkit::fakes::FakeDigest;
use kotev_testkit::fixtures::{date, evidence, id, sha, text, ts};
use kotev_testkit::{ReqSpec, World};

fn audit_entry(n: u8) -> AuditEntry {
    AuditEntry {
        ts: ts("2027-02-01T10:00:00Z"),
        actor_key_id: id(1),
        event_type: text(&format!("Event{n}")),
        object_id: Some(format!("obj-{n}")),
        payload_hash: sha(n),
    }
}

fn change() -> AuditEntry {
    AuditEntry {
        ts: ts("2027-02-03T10:00:00Z"),
        actor_key_id: id(1),
        event_type: text("SuggestionChanged"),
        object_id: Some("suggestion".to_owned()),
        payload_hash: sha(7),
    }
}

fn step(kind: StepKind, at: &str) -> SuggestionStep {
    SuggestionStep {
        suggestion_id: id(210),
        kind,
        at: ts(at),
        by: Some(id(1)),
        reason: (kind == StepKind::Accepted).then(|| text("The draft names no certificate")),
        lead: Some(LeadInput {
            section_id: id(60),
            draft: Some(LeadDraft { version_id: VersionId::from_bytes([9; 32]), status: Some(RequirementStatus::Met) }),
        }),
    }
}

#[test]
fn incremental_audit_verification_checkpoints_and_catches_tamper() {
    let t = temp_store();
    for n in 1..=25u8 {
        t.store.append(audit_entry(n)).unwrap();
    }
    let first = t.store.verify_audit_chain_incremental(ts("2027-02-01T11:00:00Z")).unwrap();
    assert!(!first.from_checkpoint);
    assert_eq!((first.total_records, first.verified_delta), (25, 25));

    let second = t.store.verify_audit_chain_incremental(ts("2027-02-01T11:01:00Z")).unwrap();
    assert!(second.from_checkpoint);
    assert_eq!((second.total_records, second.verified_delta), (25, 0));

    for n in 26..=30u8 {
        t.store.append(audit_entry(n)).unwrap();
    }
    let third = t.store.verify_audit_chain_incremental(ts("2027-02-01T11:02:00Z")).unwrap();
    assert!(third.from_checkpoint);
    assert_eq!((third.total_records, third.verified_delta), (30, 5));

    for n in 31..=33u8 {
        t.store.append(audit_entry(n)).unwrap();
    }
    let raw = common::raw(&t.path);
    raw.execute_batch("DROP TRIGGER c07_audit_no_update;").unwrap();
    raw.execute("UPDATE audit_event SET event_type = 'TamperedDelta' WHERE seq = 32", []).unwrap();
    assert_eq!(
        t.store.verify_audit_chain_incremental(ts("2027-02-01T11:03:00Z")).unwrap_err().kind,
        PortErrorKind::Corrupt
    );
    raw.execute("UPDATE audit_event SET event_type = 'Event32' WHERE seq = 32", []).unwrap();
    raw.execute("UPDATE audit_event SET event_type = 'TamperedAnchor' WHERE seq = 30", []).unwrap();
    assert_eq!(
        t.store.verify_audit_chain_incremental(ts("2027-02-01T11:04:00Z")).unwrap_err().kind,
        PortErrorKind::Corrupt
    );
}

#[test]
fn fr_74_seal_connection_seals_both_writer_and_reader_atomically() {
    let t = temp_store();
    t.store.append(audit_entry(1)).unwrap();
    assert_eq!(t.store.records().unwrap().len(), 1);

    t.store.seal_connection().unwrap();
    assert!(t.store.is_sealed());
    assert_eq!(t.store.records().unwrap_err().kind, PortErrorKind::Denied);
    assert_eq!(t.store.success_logs().unwrap_err().kind, PortErrorKind::Denied);

    t.store.reopen_connection(&KEY).unwrap();
    assert!(!t.store.is_sealed());
    assert_eq!(t.store.records().unwrap().len(), 1);
}

#[test]
fn ai_telemetry_ring_summarizes_percentiles_and_prunes_above_cap() {
    let t = temp_store();
    for i in 0..20u32 {
        t.store
            .record_ai_telemetry(&AiTelemetryEvent {
                ts: ts("2027-02-10T10:00:00Z"),
                operation_name: "generate_json".into(),
                model_name: "Qwen3-8B-Q4_K_M.gguf".into(),
                input_tokens: 400,
                output_tokens: 100,
                duration_ms: 1_000 + i * 100,
                ttft_ms: Some(120),
                error_type: (i == 19).then(|| "timeout".into()),
                rss_mib: Some(8_500 + i * 10),
            })
            .unwrap();
    }
    let summary = t.store.ai_telemetry_summary().unwrap();
    assert_eq!(summary.len(), 1);
    let row = &summary[0];
    assert_eq!(row.invocations, 20);
    assert_eq!(row.errors, 1);
    assert!(row.p95_duration_ms >= row.p50_duration_ms);
    assert!(row.median_tok_s_hundredths.is_some());
    assert_eq!(row.peak_rss_mib, Some(8_690));
}

#[test]
fn fr_100_scorecards_and_eval_run_ledger_round_trip() {
    let t = temp_store();
    let card = StoredEvaluatorScorecard {
        scorecard_id: id(101),
        tender_label: "Pilot Tender 01".into(),
        rail_basis_points: 9_920,
        rail_band: Band::Go,
        blind_evaluator_basis_points: 9_880,
        blind_evaluator_band: Band::Intermediate,
        gates_matched: true,
        imported_at: ts("2027-02-15T12:00:00Z"),
    };
    t.store.save_evaluator_scorecard(&card).unwrap();
    assert_eq!(t.store.evaluator_scorecards().unwrap(), vec![card]);

    let run = StoredEvalRun {
        run_id: id(102),
        fixture_id: "t01-t03 smoke".into(),
        dataset_kind: "synthetic".into(),
        mode: "Qwen3-8B Q4_K_M (CPU)".into(),
        requirements_scored: 108,
        confident_wrong_met: 0,
        decoy_passed: 23,
        decoy_total: 23,
        median_tok_s_hundredths: Some(543),
        peak_rss_mib: Some(9_070),
        brier_bp: Some(250),
        ece_bp: Some(180),
        macro_f1_bp: Some(9_850),
        measured_on: date("2026-12-20"),
        imported_at: ts("2027-02-15T12:05:00Z"),
    };
    t.store.save_eval_run(&run).unwrap();
    assert_eq!(t.store.eval_runs().unwrap(), vec![run]);
}

#[test]
fn shred_rolls_numeric_department_roi_without_identifying_data_and_freezes_analytics_stamp() {
    let mut world = common::scripted_tender();
    let t = temp_store();
    let pc = service(t.store.clone(), ts("2027-02-01T12:00:00Z"));
    pc.receive(world.workpack_id, world.events.clone()).unwrap();

    t.store
        .record_match_rating(&NewMatchRating {
            rating_id: id(201),
            tender_id: world.workpack_id,
            department: "hse",
            file_id: "hash-a",
            useful: true,
            forgotten: true,
            at: ts("2027-02-02T10:00:00Z"),
        })
        .unwrap();
    t.store
        .record_match_rating(&NewMatchRating {
            rating_id: id(202),
            tender_id: world.workpack_id,
            department: "hse",
            file_id: "hash-b",
            useful: false,
            forgotten: false,
            at: ts("2027-02-02T10:05:00Z"),
        })
        .unwrap();

    let state = world.fold().state;
    let first_req = *state.requirements.keys().next().unwrap();
    let mut s1 = Suggestion::propose(
        id(210),
        first_req,
        1,
        text("Update ISO 45001 reference."),
        text("Section 6.2"),
        Origin::OwnRecord,
        vec![SuggestionSource {
            source_ref: text("ISO-45001"),
            page: Some(PageNo::MIN),
            doc_date: Some(date("2027-01-01")),
            stale: false,
            title: None,
            passage: None,
            offered_by: None,
        }],
    );
    s1.record_checks(Checks { freshness: true, confidentiality: true, consistency: true, coverage: true }).unwrap();
    t.store.save_suggestion(world.workpack_id, &s1, Some(ts("2027-02-03T10:00:00Z")), change()).unwrap();
    assert!(t.store.decide_suggestion(&step(StepKind::Accepted, "2027-02-03T10:00:01Z"), change()).unwrap());

    let ops = t.store.operational_analytics(world.workpack_id).unwrap();
    assert_eq!(ops.polish_roi.accepted, 1);
    assert_eq!(ops.automation_hygiene.rapid_accept_count, 1);
    assert_eq!(ops.automation_hygiene.max_rapid_accept_streak, 1);

    let (mut no_bid_world, _) = kotev_testkit::World::open_tender(|_| vec![]);
    no_bid_world.write(
        no_bid_world.authority,
        EventBody::OutcomeRecorded(OutcomeRecorded { because: None, outcome: Outcome::NoBid, retention_days: 30 }),
    );
    let fold = no_bid_world.fold();
    assert_eq!(fold.state.tender.as_ref().unwrap().outcome, Some(Outcome::NoBid));
    let readiness = common::Rail.compute(&fold.state, ts("2027-02-04T12:00:00Z"));
    let mem = Store::open_in_memory(std::sync::Arc::new(FakeDigest)).unwrap();
    mem.commit(kotev_app::ports::Commit {
        workpack_id: no_bid_world.workpack_id,
        new_events: &no_bid_world.events,
        upload: false,
        fold: &fold,
        readiness: &readiness,
        change: None,
        audit: &[],
        held_at: ts("2027-02-04T12:00:00Z"),
        pages: None,
    })
    .unwrap();
    assert_eq!(mem.tender_readiness_snapshots(no_bid_world.workpack_id).unwrap().len(), 0);

    world.now = ts("2027-02-05T12:00:00Z");
    world.write_attested(
        world.authority,
        EventBody::TenderShredRequested(TenderShredRequested { reason: ShredReason::ClientRequested }),
    );
    let shredded = world.events.last().unwrap().clone();
    pc.receive(world.workpack_id, vec![shredded]).unwrap();
    assert_eq!(t.store.match_ratings(world.workpack_id).unwrap().len(), 0);
    let rollups = t.store.dept_roi_rollups().unwrap();
    assert_eq!(rollups.len(), 1);
    assert_eq!(rollups[0].department, "hse");
    assert_eq!(rollups[0].tender_count, 1);
    assert_eq!(rollups[0].useful_forgotten, 1);
    assert_eq!(rollups[0].not_useful, 1);
    assert!(rollups[0].tender_count < MIN_ROI_COHORT_TENDERS);
}

#[test]
fn fr_95_the_history_keeps_how_many_gates_were_open_and_the_score_without_them() {
    let (mut world, reqs) = World::open_tender(|w| {
        vec![
            ReqSpec::pass_fail(w.hse_section),
            ReqSpec::pass_fail(w.hse_section),
            ReqSpec::weighted(w.hse_section, 1_000),
            ReqSpec::weighted(w.hse_section, 1_000),
        ]
    });
    let met = |req| World::entry(req, RequirementStatus::Met, vec![evidence(1, None)]);
    world.answer(world.hse_lead, world.hse_section, vec![met(reqs[0]), met(reqs[2])]).unwrap();
    let t = temp_store();
    let pc = service(t.store.clone(), ts("2027-02-01T12:00:00Z"));
    pc.receive(world.workpack_id, world.events.clone()).unwrap();
    let snapshots = t.store.tender_readiness_snapshots(world.workpack_id).unwrap();
    let last = snapshots.last().unwrap();
    assert_eq!((last.score_bp, last.others_bp, last.open_gates, last.blocked), (5_000, Some(5_000), Some(1), true));

    // Closing the gate moves the score of everything and not the one without the gates.
    world.answer(world.hse_lead, world.hse_section, reqs[..3].iter().map(|req| met(*req)).collect()).unwrap();
    pc.receive(world.workpack_id, world.events.clone()).unwrap();
    let snapshots = t.store.tender_readiness_snapshots(world.workpack_id).unwrap();
    let last = snapshots.last().unwrap();
    assert_eq!((last.score_bp, last.others_bp, last.open_gates, last.blocked), (7_500, Some(5_000), Some(0), false));
}

#[test]
fn fr_42_each_saved_score_says_what_moved_it_and_which_formula_made_it() {
    let (mut world, reqs) =
        World::open_tender(|w| vec![ReqSpec::weighted(w.hse_section, 1_000), ReqSpec::weighted(w.hse_section, 1_000)]);
    let t = temp_store();
    let at = |now| service(t.store.clone(), ts(now));
    at("2027-02-01T12:00:00Z").receive(world.workpack_id, world.events.clone()).unwrap();
    let met = |req, expires| World::entry(req, RequirementStatus::Met, vec![evidence(1, expires)]);
    world.answer(world.hse_lead, world.hse_section, vec![met(reqs[0], Some("2027-02-10"))]).unwrap();
    at("2027-02-01T13:00:00Z").receive(world.workpack_id, world.events.clone()).unwrap();
    // The certificate of the first runs out, and the lead answers the second.
    let both = vec![met(reqs[0], Some("2027-02-10")), met(reqs[1], None)];
    world.answer(world.hse_lead, world.hse_section, both).unwrap();
    at("2027-02-11T12:00:00Z").receive(world.workpack_id, world.events.clone()).unwrap();
    let tender = world.workpack_id;
    let points = || t.store.tender_readiness_snapshots(tender).unwrap();
    let changes: Vec<_> = points().iter().map(|p| (p.others_bp, p.change, p.model)).collect();
    let moved = |expired_bp, work_bp| Some(ScoreChange { scope_bp: 0, expired_bp, work_bp });
    assert_eq!(
        changes,
        [
            (Some(0), None, READINESS_MODEL),
            (Some(5_000), moved(0, 5_000), READINESS_MODEL),
            (Some(7_500), moved(-2_500, 5_000), READINESS_MODEL),
        ]
    );

    // One certificate comes and the other runs out, so no figure moves and nothing is saved. The next score still says
    // the whole step that the chart shows.
    let steps = [
        ("2027-02-11T12:30:00Z", Some("2027-02-10"), Some("2027-02-12")),
        ("2027-02-13T12:00:00Z", None, Some("2027-02-12")),
        ("2027-02-13T13:00:00Z", None, None),
    ];
    for (now, first, second) in steps {
        world.answer(world.hse_lead, world.hse_section, vec![met(reqs[0], first), met(reqs[1], second)]).unwrap();
        at(now).receive(tender, world.events.clone()).unwrap();
    }
    let [.., before, last] = points()[..] else { panic!("no scores were saved") };
    assert_eq!((points().len(), before.others_bp, last.others_bp), (4, Some(7_500), Some(10_000)));
    assert_eq!(last.change, moved(0, 2_500));

    // A score of an older formula is no start for a comparison.
    raw(&t.path).execute_batch("UPDATE tender_readiness_snapshot SET model = 1").unwrap();
    assert_eq!(t.store.last_score(world.workpack_id).unwrap(), None);
    at("2027-02-13T14:00:00Z").rebuild(world.workpack_id).unwrap();
    let last = points().pop().unwrap();
    assert_eq!((points().len(), last.change, last.model), (5, None, READINESS_MODEL));
}

/// The work of the team can be more than the whole scale, and the store still takes it: refused, the tender would stop
/// syncing on this PC.
#[test]
fn fr_42_work_that_makes_up_for_a_clause_that_went_is_saved_in_full() {
    let (mut world, reqs) =
        World::open_tender(|w| vec![ReqSpec::weighted(w.hse_section, 1_000), ReqSpec::weighted(w.hse_section, 1_000)]);
    let t = temp_store();
    let tender = world.workpack_id;
    let receive = |world: &World, now| service(t.store.clone(), ts(now)).receive(tender, world.events.clone()).unwrap();
    let met = |req, evidence| World::entry(req, RequirementStatus::Met, evidence);
    world.answer(world.hse_lead, world.hse_section, vec![met(reqs[0], vec![])]).unwrap();
    receive(&world, "2027-02-01T12:00:00Z");
    // This certificate ran out before it reached this PC, so no figure moves and nothing is saved.
    world.answer(world.hse_lead, world.hse_section, vec![met(reqs[0], vec![evidence(1, Some("2027-02-05"))])]).unwrap();
    receive(&world, "2027-02-10T12:00:00Z");

    let doc_id = world.add_document(DocKind::Addendum { addendum_no: 1 }, 6);
    let superseded = vec![Superseded { req_id: reqs[0], by: Supersession::Withdrawn }];
    let extracted = RequirementsExtracted { doc_id, requirements: vec![], superseded };
    world.write(world.bid_manager, EventBody::RequirementsExtracted(extracted));
    world.answer(world.hse_lead, world.hse_section, vec![met(reqs[1], vec![evidence(2, None)])]).unwrap();
    receive(&world, "2027-02-11T12:00:00Z");

    let points = t.store.tender_readiness_snapshots(tender).unwrap();
    let scores: Vec<_> = points.iter().map(|point| point.others_bp).collect();
    assert_eq!(scores, [Some(2_500), Some(10_000)]);
    let change = points[1].change.unwrap();
    assert_eq!(change, ScoreChange { scope_bp: -5_000, expired_bp: 0, work_bp: 12_500 });
}

#[test]
fn reminder_sla_excludes_failed_attempts_from_delivered_and_on_time() {
    let world = common::scripted_tender();
    let t = temp_store();
    let pc = service(t.store.clone(), ts("2027-02-01T12:00:00Z"));
    pc.receive(world.workpack_id, world.events.clone()).unwrap();

    let raw = common::raw(&t.path);
    let tid = world.workpack_id.to_string();
    let now = ts("2027-02-02T10:00:00Z").get();
    for (nid, dedupe) in [("n1", "d1"), ("n2", "d2"), ("n3", "d3")] {
        raw.execute(
            "INSERT INTO notification (
                notification_id, tender_id, milestone_id, code, channel, recipient_key,
                deadline_at, scheduled_at, generation, status, claimed_at, retry_at, dedupe_key
             ) VALUES (?1, ?2, NULL, 'N-01', 'email', 'k1', ?3, ?3, 0, 'sent', NULL, NULL, ?4)",
            rusqlite::params![nid, tid, now, dedupe],
        )
        .unwrap();
    }
    raw.execute(
        "INSERT INTO reminder_log (attempt_id, notification_id, attempt_no, sent_at, delivered_at, late, route, error)
         VALUES ('a1', 'n1', 1, ?1, NULL, 0, 'email', 'timeout')",
        [now],
    )
    .unwrap();
    raw.execute(
        "INSERT INTO reminder_log (attempt_id, notification_id, attempt_no, sent_at, delivered_at, late, route, error)
         VALUES ('a2', 'n2', 1, ?1, ?1, 0, 'email', NULL)",
        [now],
    )
    .unwrap();
    raw.execute(
        "INSERT INTO reminder_log (attempt_id, notification_id, attempt_no, sent_at, delivered_at, late, route, error)
         VALUES ('a3', 'n3', 1, ?1, NULL, 1, 'email', 'smtp_500')",
        [now],
    )
    .unwrap();
    drop(raw);

    let sla = t.store.operational_analytics(world.workpack_id).unwrap().reminder_sla;
    assert_eq!(sla.total_attempts, 3);
    assert_eq!(sla.delivered_on_time, 1);
    assert_eq!(sla.late_deliveries, 0);
    assert_eq!(sla.failed_attempts, 2);
    assert_eq!(sla.channels[0].delivered, 1);
    assert_eq!(sla.channels[0].failed, 2);
}

/// The primary key of a source is its file and page, and two passages of the index can share both.
#[test]
fn uc_08_a_suggestion_keeps_every_passage_it_was_checked_against_and_its_decision_can_be_taken_back() {
    let world = common::scripted_tender();
    let t = temp_store();
    let pc = service(t.store.clone(), ts("2027-02-01T12:00:00Z"));
    pc.receive(world.workpack_id, world.events.clone()).unwrap();
    let source = |file: &str, passage: &str| SuggestionSource {
        source_ref: text(file),
        page: Some(PageNo::MIN),
        doc_date: Some(date("2027-01-01")),
        stale: false,
        title: Some(text("welding.pdf")),
        passage: Some(text(passage)),
        offered_by: None,
    };
    let mut suggestion = Suggestion::propose(
        id(210),
        *world.fold().state.requirements.keys().next().unwrap(),
        1,
        text("We employ 48 coded welders."),
        text("Clause 5.1"),
        Origin::OwnRecord,
        vec![source("a", "First passage."), source("a", "Second passage."), source("b", "Other file.")],
    );
    suggestion
        .record_checks(Checks { freshness: true, confidentiality: true, consistency: true, coverage: true })
        .unwrap();
    t.store.save_suggestion(world.workpack_id, &suggestion, Some(ts("2027-02-03T10:00:00Z")), change()).unwrap();
    let stored = || t.store.suggestions_for_tender(world.workpack_id).unwrap().remove(0);
    let passages: Vec<_> = stored().sources.into_iter().map(|s| (s.title.unwrap(), s.passage.unwrap())).collect();
    let title = || text("welding.pdf");
    assert_eq!(passages, [(title(), text("First passage.\n\nSecond passage.")), (title(), text("Other file."))]);

    let back = step(StepKind::TakenBack, "2027-02-03T11:30:00Z");
    assert!(!t.store.decide_suggestion(&back, change()).unwrap(), "no decision was made");
    let before = t.store.records().unwrap().len();
    let mut made = Vec::new();
    for kind in [StepKind::Accepted, StepKind::Rejected] {
        let decided = step(kind, "2027-02-03T11:00:00Z");
        assert!(t.store.decide_suggestion(&decided, change()).unwrap());
        assert!(!t.store.decide_suggestion(&decided, change()).unwrap(), "one decision at a time");
        assert!(t.store.decide_suggestion(&back, change()).unwrap());
        let now = stored();
        assert_eq!((now.decision, now.decided_at), (SuggestionDecision::Proposed, None));
        made.extend([decided, back.clone()]);
    }
    assert_eq!(t.store.suggestion_steps(world.workpack_id).unwrap(), made, "what was taken back stays on record");
    assert_eq!(t.store.records().unwrap().len(), before + 4, "a refused decision leaves no audit entry");

    t.store.wipe_heritage_index().unwrap();
    let left: Vec<_> = stored().sources.into_iter().map(|s| (s.title, s.passage)).collect();
    assert_eq!(left, [(None, None), (None, None)], "a wipe leaves no words of an indexed file");
    assert!(
        t.store.decide_suggestion(&step(StepKind::Accepted, "2027-02-03T12:00:00Z"), change()).unwrap(),
        "the suggestion stays"
    );

    // One thread changes its mind over and over. Whatever the other reads is of one moment.
    let is_done = AtomicBool::new(false);
    thread::scope(|scope| {
        scope.spawn(|| {
            while !is_done.load(Ordering::Relaxed) {
                for made in [&back, &step(StepKind::Accepted, "2027-02-03T12:30:00Z")] {
                    assert!(t.store.decide_suggestion(made, change()).unwrap());
                }
            }
        });
        let is_torn = || {
            let (stored, steps) = t.store.suggestion_record(world.workpack_id).unwrap();
            let is_accepted = steps.last().unwrap().kind == StepKind::Accepted;
            (stored[0].decision == SuggestionDecision::Accepted) != is_accepted
        };
        let torn = (0..400).filter(|_| is_torn()).count();
        is_done.store(true, Ordering::Relaxed);
        assert_eq!(torn, 0, "an accepted suggestion beside a decision that was taken back, or the other way round");
    });

    raw(&t.path)
        .execute_batch("CREATE TRIGGER full BEFORE INSERT ON audit_event BEGIN SELECT RAISE(ABORT, 'full'); END;")
        .unwrap();
    let steps = || t.store.suggestion_steps(world.workpack_id).unwrap().len();
    let before = steps();
    t.store.decide_suggestion(&back, change()).unwrap_err();
    assert_eq!((stored().decision, steps()), (SuggestionDecision::Accepted, before), "no decision without its entry");
}
