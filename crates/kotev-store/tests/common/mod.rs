//! Shared set-up for the store's integration tests.
#![allow(dead_code, reason = "each test binary uses a different part of this module")]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kotev_app::ports::ReadinessCalculator;
use kotev_app::{Bus, Deps, WorkPackService};
use kotev_domain::audit::AuditEntry;
use kotev_domain::event::{
    CriticalFlagSet, EventBody, MilestoneSet, MissingItemOpened, MissingItemRequested, MissingItemResolved,
    MissingItemWaived, OutcomeRecorded, RequirementOverridden, RequirementReassigned, RequirementsExtracted,
    ReviewDecided, Superseded, TenderSubmitted,
};
use kotev_domain::ids::MissingItemId;
use kotev_domain::readiness::{ItemCounts, ScoreLine, ScoreReason, Scored, SectionReadiness, TenderReadiness};
use kotev_domain::state::TenderState;
use kotev_domain::tender::{
    Channel, DocKind, Outcome, OutputFile, OutputKind, Requirement, RequirementStatus, ReviewDecision, Score,
    Supersession,
};
use kotev_domain::time::{Deadline, UtcMillis};
use kotev_store::Store;
use kotev_testkit::fakes::{FakeDigest, FakeNames, ManualClock, MemoryPolicy, SeqIds};
use kotev_testkit::fixtures::{date, evidence, id, sha, text, ts, tz};
use kotev_testkit::{ReqSpec, World};
use rusqlite::Connection;
use tempfile::TempDir;

pub(crate) const KEY: [u8; 32] = [0x5a; 32];

/// The tables rebuilt from events. `readiness_snapshot` is history computed on the PC, so it is not here.
pub(crate) const READ_MODELS: [&str; 14] = [
    "tender",
    "removed_device",
    "tender_document",
    "deadline_change",
    "section",
    "section_version",
    "requirement",
    "requirement_share",
    "evidence_link",
    "missing_item",
    "milestone",
    "approval",
    "review_decision",
    "readiness_line",
];

pub(crate) struct TempStore {
    pub(crate) dir: TempDir,
    pub(crate) path: PathBuf,
    pub(crate) store: Arc<Store>,
}

pub(crate) fn temp_store() -> TempStore {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kotev.db");
    let store = Arc::new(Store::open(&path, &KEY, Arc::new(FakeDigest)).unwrap());
    TempStore { dir, path, store }
}

pub(crate) fn audit_entry(n: u8) -> AuditEntry {
    AuditEntry {
        ts: ts("2027-02-01T10:00:00Z"),
        actor_key_id: id(1),
        event_type: text(&format!("Event{n}")),
        object_id: Some(format!("obj-{n}")),
        payload_hash: sha(n),
    }
}

/// A second connection to the same file, as someone with the key and a SQLite shell would have.
pub(crate) fn raw(path: &Path) -> Connection {
    let conn = Connection::open(path).unwrap();
    let hex = KEY.iter().fold(String::new(), |mut hex, b| {
        write!(hex, "{b:02x}").unwrap();
        hex
    });
    conn.execute_batch(&format!("PRAGMA key = \"x'{hex}'\";")).unwrap();
    conn.pragma_update(None, "foreign_keys", true).unwrap();
    conn
}

/// Every row of every read model, as text, sorted, so two stores can be compared.
pub(crate) fn dump(conn: &Connection) -> BTreeMap<&'static str, Vec<String>> {
    READ_MODELS
        .iter()
        .map(|table| {
            let mut stmt = conn.prepare(&format!("SELECT * FROM {table}")).unwrap();
            let width = stmt.column_count();
            let mut rows: Vec<String> = stmt
                .query_map([], |row| {
                    let values: Vec<String> =
                        (0..width).map(|i| format!("{:?}", row.get::<_, rusqlite::types::Value>(i).unwrap())).collect();
                    Ok(values.join(" | "))
                })
                .unwrap()
                .map(Result::unwrap)
                .collect();
            rows.sort();
            (*table, rows)
        })
        .collect()
}

/// Every page of the database as someone who holds the store key reads it, free pages and
/// the free space inside used pages included.
pub(crate) fn decrypted_pages(path: &Path) -> Vec<u8> {
    let image = raw(path).serialize(rusqlite::MAIN_DB).unwrap().to_vec();
    assert!(image.starts_with(b"SQLite format 3\0") && image.len() > 40 * 1024, "the whole file, decrypted");
    image
}

pub(crate) fn wal_len(path: &Path) -> u64 {
    let wal = path.with_file_name(format!("{}-wal", path.file_name().unwrap().to_str().unwrap()));
    std::fs::metadata(wal).map_or(0, |meta| meta.len())
}

pub(crate) fn count(conn: &Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |row| row.get(0)).unwrap()
}

/// A Compliance Rail small enough to read: each section scores its own live requirements.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Rail;

impl ReadinessCalculator for Rail {
    fn compute(&self, state: &TenderState, at: UtcMillis) -> TenderReadiness {
        let today = state.today(at);
        let sections: Vec<SectionReadiness> = state
            .sections
            .values()
            .map(|section| {
                let lines: Vec<ScoreLine> = state
                    .requirements
                    .values()
                    .filter(|r| r.is_live() && r.section_id == section.section_id)
                    .map(|r| ScoreLine {
                        req_id: r.req_id,
                        weight: r.weight,
                        score: r.score(today),
                        reason: reason(r, today),
                        is_gate: r.is_gate(),
                        needs_document: r.needs_document(),
                        blocks_gate: r.blocks_gate(today),
                    })
                    .collect();
                let mut score = Scored::default();
                for line in &lines {
                    score.add(line.weight, line.score, state.requirements[&line.req_id].is_gate());
                }
                let gate_open = u32::try_from(lines.iter().filter(|l| l.blocks_gate).count()).unwrap();
                let band = state.rules.release.band(&score);
                SectionReadiness {
                    section_id: section.section_id,
                    score,
                    band,
                    gate_open,
                    counts: ItemCounts::default(),
                    lines,
                }
            })
            .collect();
        let score = sections.iter().fold(Scored::default(), |t, s| t.merged(s.score));
        TenderReadiness {
            score,
            band: state.rules.release.band(&score),
            blocked: !state.blocking_gaps(today).is_empty(),
            open_doubts: u32::try_from(state.open_doubts().count()).unwrap(),
            open_critical: 0,
            nearly_reached: state.rules.release.is_nearly_reached(&score),
            close_call: false,
            sections,
            computed_at: at,
        }
    }
}

fn reason(r: &Requirement, today: kotev_domain::time::PlainDate) -> ScoreReason {
    match (r.status, r.score(today)) {
        (RequirementStatus::Met, Score::Full) if r.override_reason.is_some() => ScoreReason::MetByAuthorityReason,
        (RequirementStatus::Met, Score::Full) => ScoreReason::MetWithEvidence,
        (RequirementStatus::Met, _) if r.evidence.is_empty() => ScoreReason::MetWithoutEvidence,
        (RequirementStatus::Met, _) => ScoreReason::MetButEvidenceExpired,
        (RequirementStatus::PartlyMet, Score::Half) => ScoreReason::PartlyMet,
        (RequirementStatus::PartlyMet, _) => ScoreReason::PartlyMetWithoutEvidence,
        (RequirementStatus::NotMet, _) => ScoreReason::NotMet,
        (RequirementStatus::NotFound, _) => ScoreReason::NotFound,
        _ => ScoreReason::NotAnsweredYet,
    }
}

/// A `WorkPackService` on top of `store`, for the key holders of `world`, with the clock at `now`.
pub(crate) fn service(store: Arc<Store>, now: UtcMillis) -> WorkPackService {
    let deps = Deps {
        store,
        clock: Arc::new(ManualClock::at(now)),
        ids: Arc::new(SeqIds::from(500_000)),
        names: Arc::new(FakeNames),
        digest: Arc::new(FakeDigest),
        readiness: Arc::new(Rail),
        policy: Arc::new(MemoryPolicy::default()),
        own_history: Arc::new(kotev_testkit::fakes::MemoryOwnHistory::default()),
    };
    WorkPackService::new(deps, Bus::default())
}

/// A whole bid, from tender creation to a won outcome, touching every read model: answers
/// with evidence, missing items resolved, waived and open, an override, an addendum that moves
/// the deadline and supersedes two requirements, a reassignment, a release round, reviews,
/// submission and a key rotation.
#[expect(clippy::too_many_lines, reason = "one scripted bid reads best from top to bottom")]
pub(crate) fn scripted_tender() -> World {
    let (mut w, reqs) = World::open_tender(|w| {
        vec![
            ReqSpec::pass_fail(w.hse_section),
            ReqSpec::weighted(w.hse_section, 2_000),
            ReqSpec::weighted(w.finance_section, 1_000),
            ReqSpec::pass_fail(w.finance_section),
        ]
    });
    let (authority, bid_manager, hse, finance) = (w.authority, w.bid_manager, w.hse_lead, w.finance_lead);
    let (hse_section, finance_section) = (w.hse_section, w.finance_section);

    w.write(authority, EventBody::CriticalFlagSet(CriticalFlagSet { critical: true }));
    let milestone_id = w.fresh();
    w.write(
        authority,
        EventBody::MilestoneSet(MilestoneSet {
            milestone_id,
            name: text("Draft ready"),
            due_at: ts("2027-03-03T09:00:00Z"),
            channels: BTreeSet::from([Channel::Ics, Channel::Email]),
        }),
    );
    w.answer(
        hse,
        hse_section,
        vec![
            World::entry(reqs[0], RequirementStatus::Met, vec![evidence(1, None)]),
            World::entry(reqs[1], RequirementStatus::PartlyMet, vec![]),
        ],
    )
    .unwrap();

    let resolved: MissingItemId = w.fresh();
    w.write(bid_manager, missing_item(resolved, reqs[3], finance, "Audited accounts 2025"));
    w.write(bid_manager, EventBody::MissingItemRequested(MissingItemRequested { item_id: resolved }));
    w.write(
        finance,
        EventBody::MissingItemResolved(MissingItemResolved {
            item_id: resolved,
            evidence: evidence(2, Some("2027-06-30")),
        }),
    );
    let waived: MissingItemId = w.fresh();
    w.write(bid_manager, missing_item(waived, reqs[2], finance, "Bank reference"));
    w.write(
        authority,
        EventBody::MissingItemWaived(MissingItemWaived { item_id: waived, reason: text("A letter will do") }),
    );
    let still_open: MissingItemId = w.fresh();
    w.write(bid_manager, missing_item(still_open, reqs[2], finance, "Signed bank letter"));
    w.write(
        authority,
        EventBody::RequirementOverridden(RequirementOverridden {
            req_id: reqs[3],
            status: RequirementStatus::Met,
            reason: text("Registrar confirmed the renewal"),
        }),
    );

    let addendum = w.add_document(DocKind::Addendum { addendum_no: 1 }, 10);
    let change_id = w.fresh();
    w.write(
        authority,
        EventBody::DeadlineChanged(kotev_domain::event::DeadlineChanged {
            change_id,
            deadline: Deadline { at: ts("2027-03-17T15:00:00Z"), tz: tz("Africa/Lagos") },
            source_doc_id: Some(addendum),
        }),
    );
    let replacement = w.new_requirement(ReqSpec::weighted(hse_section, 2_000));
    let mut shared = w.new_requirement(ReqSpec::pass_fail(finance_section));
    shared.shared_with = BTreeSet::from([hse_section]);
    let (replacement_id, shared_id) = (replacement.req_id, shared.req_id);
    w.write(
        bid_manager,
        EventBody::RequirementsExtracted(RequirementsExtracted {
            doc_id: addendum,
            requirements: vec![replacement, shared],
            superseded: vec![
                Superseded { req_id: reqs[1], by: Supersession::ReplacedBy(replacement_id) },
                Superseded { req_id: reqs[2], by: Supersession::Withdrawn },
            ],
        }),
    );
    w.write(
        bid_manager,
        EventBody::RequirementReassigned(RequirementReassigned {
            req_id: replacement_id,
            to_section_id: finance_section,
        }),
    );

    w.answer(
        hse,
        hse_section,
        vec![World::entry(reqs[0], RequirementStatus::Met, vec![evidence(3, Some("2027-09-01")), evidence(4, None)])],
    )
    .unwrap();
    w.answer(
        finance,
        finance_section,
        vec![
            World::entry(replacement_id, RequirementStatus::NotFound, vec![]),
            World::entry(shared_id, RequirementStatus::Met, vec![evidence(5, None)]),
            World::entry(reqs[3], RequirementStatus::Met, vec![evidence(2, Some("2027-06-30"))]),
        ],
    )
    .unwrap();

    w.import_for_polish();
    let gaps = w.state().blocking_gaps(w.state().today(w.now));
    let mut approval = w.approval_body(gaps);
    approval.outputs = vec![OutputFile { kind: OutputKind::Pdf, sha256: sha(200) }];
    let approval_id = approval.approval_id;
    w.write(authority, EventBody::ApprovalReleased(approval));
    for (owner, section_id) in [(hse, hse_section), (finance, finance_section)] {
        w.write(
            owner,
            EventBody::ReviewDecided(ReviewDecided { approval_id, section_id, decision: ReviewDecision::Accepted }),
        );
    }
    w.write(authority, EventBody::TenderSubmitted(TenderSubmitted {}));
    w.write(
        authority,
        EventBody::OutcomeRecorded(OutcomeRecorded { because: None, outcome: Outcome::Won, retention_days: 90 }),
    );
    let rotation = World::rotation(2, [w.device(finance)]);
    w.write(authority, EventBody::KeyEpochRotated(rotation));
    w
}

fn missing_item(
    item_id: MissingItemId,
    req_id: kotev_domain::ids::ReqId,
    owner: kotev_domain::ids::KeyId,
    brief: &str,
) -> EventBody {
    EventBody::MissingItemOpened(MissingItemOpened {
        item_id,
        req_id,
        brief: text(brief),
        required_format: Some("PDF".into()),
        standard_ref: None,
        source_hint: Some("Finance share".into()),
        owner_key_id: owner,
        due_date: Some(date("2027-02-20")),
    })
}
