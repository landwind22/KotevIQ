//! Local Final Polish suggestion storage (Authority PC only; never synced until Approve).
//!
//! SQLite trigger `t08_accept_needs_source` enforces rule C-09 directly at the database layer.

use std::collections::{BTreeMap, BTreeSet};

use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use kotev_domain::audit::AuditEntry;
use kotev_domain::ids::{KeyId, ReqId, SuggestionId, Uuid7, WorkpackId};
use kotev_domain::suggestion::{Checks, Origin, Suggestion, SuggestionSource};
use kotev_domain::tender::{LeadInput, NonEmptyText, PageNo};
use kotev_domain::time::{PlainDate, UtcMillis};
use rusqlite::{Connection, OptionalExtension as _, TransactionBehavior, params};

use crate::{Store, audit, db, encoding_error};

/// Decision state stored on a suggestion row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuggestionDecision {
    Proposed,
    Accepted,
    Rejected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepKind {
    Accepted,
    Rejected,
    TakenBack,
}

impl StepKind {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::Rejected => "rejected",
            Self::TakenBack => "taken_back",
        }
    }
}

/// One decision on a suggestion. The next one never changes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuggestionStep {
    pub suggestion_id: SuggestionId,
    pub kind: StepKind,
    pub at: UtcMillis,
    /// None for a decision from before the store kept it. Only the Authority could make one.
    pub by: Option<KeyId>,
    pub reason: Option<NonEmptyText>,
    /// What the lead had given when the decision was made.
    pub lead: Option<LeadInput>,
}

/// One persisted Final Polish suggestion with its cited sources.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredSuggestion {
    pub suggestion_id: SuggestionId,
    pub req_id: ReqId,
    pub round: u32,
    pub text: NonEmptyText,
    pub anchor: NonEmptyText,
    pub origin: Origin,
    pub checks: Checks,
    pub decision: SuggestionDecision,
    pub decided_at: Option<UtcMillis>,
    pub sources: Vec<SuggestionSource>,
}

impl Store {
    /// Persists a Final Polish suggestion, its cited sources and the audit entry in one transaction. `proposed_at`
    /// feeds the review-latency telemetry.
    pub fn save_suggestion(
        &self,
        workpack_id: WorkpackId,
        suggestion: &Suggestion,
        proposed_at: Option<UtcMillis>,
        change: AuditEntry,
    ) -> PortResult<()> {
        let checks = suggestion.checks().unwrap_or(Checks {
            freshness: false,
            confidentiality: false,
            consistency: false,
            coverage: false,
        });
        let checks_json = serde_json::to_string(&checks).map_err(|_| encoding_error())?;
        let origin = match suggestion.origin {
            Origin::OwnRecord => "own_record",
            Origin::External => "external",
        };
        let (decision, decided_at) = match suggestion.decided() {
            Some(d) if d.accepted => ("accepted", Some(d.at.get())),
            Some(d) => ("rejected", Some(d.at.get())),
            None => ("proposed", None),
        };
        // Deduplicate by (source_ref, page) to match the primary key and reject path separators (C-19).
        let mut unique_sources: BTreeMap<SourceKey<'_>, SourceMeta<'_>> = BTreeMap::new();
        for source in &suggestion.sources {
            let src_ref = source.source_ref.as_str();
            if src_ref.contains('/') || src_ref.contains('\\') {
                return Err(PortError::new(PortErrorKind::Invalid, "a source reference cannot hold a path"));
            }
            let key = (src_ref, source.page.map(PageNo::get));
            let meta = unique_sources.entry(key).or_default();
            meta.title = meta.title.or(source.title.as_ref().map(NonEmptyText::as_str));
            meta.doc_date = meta.doc_date.or(source.doc_date);
            meta.stale |= source.stale;
            meta.offered_by = meta.offered_by.or(source.offered_by);
            let passage = source.passage.as_ref().map(NonEmptyText::as_str);
            meta.passages.extend(passage.filter(|text| !meta.passages.contains(text)));
        }
        let id = suggestion.suggestion_id.to_string();
        self.with_conn(|conn| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(db("begin saving suggestion"))?;
            tx.execute(
                "INSERT INTO suggestion (suggestion_id, tender_id, req_id, round, text, anchor, origin, checks, checks_passed, decision, decided_at, proposed_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![
                    id,
                    workpack_id.to_string(),
                    suggestion.req_id.to_string(),
                    i64::from(suggestion.round),
                    suggestion.text.as_str(),
                    suggestion.anchor.as_str(),
                    origin,
                    checks_json,
                    i64::from(checks.all_passed()),
                    decision,
                    decided_at,
                    proposed_at.map(UtcMillis::get),
                ],
            )
            .map_err(db("save a suggestion"))?;
            for ((src_ref, page), SourceMeta { title, doc_date, stale, passages, offered_by }) in unique_sources {
                let passage = (!passages.is_empty()).then(|| passages.join("\n\n"));
                tx.execute(
                    "INSERT INTO suggestion_source
                        (suggestion_id, source_ref, page, doc_date, stale, title, passage, offered_by, content)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, (SELECT sha256 FROM source_file WHERE file_id = ?2))",
                    params![
                        id,
                        src_ref,
                        page,
                        doc_date.map(|d| d.to_string()),
                        i64::from(stale),
                        title,
                        passage,
                        offered_by.map(|key| key.to_string()),
                    ],
                )
                .map_err(db("save a suggestion source"))?;
            }
            audit::append(&tx, self.digest.as_ref(), change)?;
            tx.commit().map_err(db("commit saving suggestion"))
        })
    }

    /// For each of `files` that a suggestion cites and that is no longer in the index, one with the same content that
    /// is: the file was moved, renamed or saved again, or there is a copy of it.
    pub fn moved_sources(&self, files: &BTreeSet<Uuid7>) -> PortResult<BTreeMap<Uuid7, Uuid7>> {
        let failed = || db("look for a file that was moved");
        self.with_read_conn(|conn| {
            let mut find = conn
                .prepare_cached(
                    "SELECT f.file_id FROM suggestion_source ss JOIN source_file f ON f.sha256 = ss.content
                     WHERE ss.source_ref = ?1 AND NOT EXISTS (SELECT 1 FROM source_file WHERE file_id = ?1)
                     ORDER BY f.file_id LIMIT 1",
                )
                .map_err(failed())?;
            let mut moved = BTreeMap::new();
            for file in files {
                let now = find.query_row([file.to_string()], |row| row.get::<_, String>(0)).optional();
                if let Some(now) = now.map_err(failed())? {
                    moved.insert(*file, now.parse().map_err(|_| corrupt())?);
                }
            }
            Ok(moved)
        })
    }

    /// Loads every persisted suggestion for a tender's requirements, oldest first.
    pub fn suggestions_for_tender(&self, workpack_id: WorkpackId) -> PortResult<Vec<StoredSuggestion>> {
        self.with_read_conn(|conn| suggestions_in(conn, workpack_id))
    }

    /// The suggestions of a tender with every decision on them, as of one moment. Read one after the other, a
    /// suggestion could stand there as accepted beside a decision that had been taken back.
    pub fn suggestion_record(
        &self,
        workpack_id: WorkpackId,
    ) -> PortResult<(Vec<StoredSuggestion>, Vec<SuggestionStep>)> {
        self.with_read_conn(|conn| {
            let one_moment = conn.unchecked_transaction().map_err(db("read the suggestions"))?;
            Ok((suggestions_in(&one_moment, workpack_id)?, steps_in(&one_moment, workpack_id)?))
        })
    }

    /// Records a decision with its reason and its audit entry, all or nothing. False when the suggestion does not wait
    /// for this one: only a `proposed` one is accepted or rejected, and only a decided one is taken back. Trigger
    /// `t08_accept_needs_source` refuses accepting any suggestion that lacks a source or failed checks.
    pub fn decide_suggestion(&self, made: &SuggestionStep, change: AuditEntry) -> PortResult<bool> {
        let id = made.suggestion_id.to_string();
        let step = made.kind.as_str();
        let lead = made.lead.as_ref().map(serde_json::to_string).transpose().map_err(|_| encoding_error())?;
        self.with_conn(|conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(db("begin a decision"))?;
            let changed = if made.kind == StepKind::TakenBack {
                tx.execute(
                    "UPDATE suggestion SET decision = 'proposed', decided_at = NULL
                     WHERE suggestion_id = ?1 AND decision <> 'proposed'",
                    [&id],
                )
            } else {
                tx.execute(
                    "UPDATE suggestion SET decision = ?2, decided_at = ?3
                     WHERE suggestion_id = ?1 AND decision = 'proposed'",
                    params![id, step, made.at.get()],
                )
            }
            .map_err(db("record a suggestion decision"))?;
            if changed != 1 {
                return Ok(false);
            }
            tx.execute(
                "INSERT INTO suggestion_decision (suggestion_id, decision, decided_at, decided_by, reason, lead)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    id,
                    step,
                    made.at.get(),
                    made.by.map(|key| key.to_string()),
                    made.reason.as_ref().map(NonEmptyText::as_str),
                    lead,
                ],
            )
            .map_err(db("record why a suggestion was decided"))?;
            audit::append(&tx, self.digest.as_ref(), change)?;
            tx.commit().map_err(db("commit a suggestion decision"))?;
            Ok(true)
        })
    }

    /// Every decision on the suggestions of a tender, the oldest first.
    pub fn suggestion_steps(&self, workpack_id: WorkpackId) -> PortResult<Vec<SuggestionStep>> {
        self.with_read_conn(|conn| steps_in(conn, workpack_id))
    }
}

fn suggestions_in(conn: &Connection, workpack_id: WorkpackId) -> PortResult<Vec<StoredSuggestion>> {
    let tid = workpack_id.to_string();
    let mut stmt = conn
        .prepare_cached(
            "SELECT suggestion_id, req_id, round, text, anchor, origin, checks, decision, decided_at
             FROM suggestion
             WHERE tender_id = ?1
             ORDER BY round, suggestion_id",
        )
        .map_err(db("list suggestions"))?;
    let rows: Vec<SuggestionRow> = stmt
        .query_map([&tid], |row| {
            Ok(SuggestionRow {
                sid: row.get(0)?,
                req_id: row.get(1)?,
                round: row.get(2)?,
                text: row.get(3)?,
                anchor: row.get(4)?,
                origin: row.get(5)?,
                checks_json: row.get(6)?,
                decision: row.get(7)?,
                decided_at: row.get(8)?,
            })
        })
        .map_err(db("list suggestions"))?
        .collect::<Result<_, _>>()
        .map_err(db("read a suggestion"))?;
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let mut src_stmt = conn
        .prepare_cached(
            "SELECT ss.suggestion_id, ss.source_ref, ss.page, ss.doc_date, ss.stale, ss.title, ss.passage,
                    ss.offered_by
             FROM suggestion_source ss
             JOIN suggestion s ON s.suggestion_id = ss.suggestion_id
             WHERE s.tender_id = ?1
             ORDER BY ss.suggestion_id, ss.source_ref, ss.page",
        )
        .map_err(db("list suggestion sources"))?;
    let mut sources_by_id: BTreeMap<String, Vec<SuggestionSource>> = BTreeMap::new();
    let src_rows = src_stmt
        .query_map([&tid], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<u32>>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<String>>(7)?,
            ))
        })
        .map_err(db("list suggestion sources"))?;
    for src_row in src_rows {
        let (sid, source_ref, page, doc_date, stale, title, passage, offered_by) =
            src_row.map_err(db("read a suggestion source"))?;
        sources_by_id.entry(sid).or_default().push(SuggestionSource {
            source_ref: NonEmptyText::new(&source_ref).map_err(|_| corrupt())?,
            title: title.as_deref().map(NonEmptyText::new).transpose().map_err(|_| corrupt())?,
            page: page.and_then(PageNo::new),
            doc_date: doc_date.as_deref().map(str::parse::<PlainDate>).transpose().map_err(|_| corrupt())?,
            stale: stale != 0,
            passage: passage.as_deref().map(NonEmptyText::new).transpose().map_err(|_| corrupt())?,
            offered_by: offered_by.as_deref().map(str::parse).transpose().map_err(|_| corrupt())?,
        });
    }
    let mut out = Vec::with_capacity(rows.len());
    for SuggestionRow { sid, req_id, round, text, anchor, origin, checks_json, decision, decided_at } in rows {
        let sources = sources_by_id.remove(&sid).unwrap_or_default();
        out.push(StoredSuggestion {
            suggestion_id: sid.parse().map_err(|_| corrupt())?,
            req_id: req_id.parse().map_err(|_| corrupt())?,
            round: u32::try_from(round).map_err(|_| corrupt())?,
            text: NonEmptyText::new(&text).map_err(|_| corrupt())?,
            anchor: NonEmptyText::new(&anchor).map_err(|_| corrupt())?,
            origin: match origin.as_str() {
                "own_record" => Origin::OwnRecord,
                "external" => Origin::External,
                _ => return Err(corrupt()),
            },
            checks: serde_json::from_str(&checks_json).map_err(|_| corrupt())?,
            decision: match decision.as_str() {
                "proposed" => SuggestionDecision::Proposed,
                "accepted" => SuggestionDecision::Accepted,
                "rejected" => SuggestionDecision::Rejected,
                _ => return Err(corrupt()),
            },
            decided_at: decided_at.map(UtcMillis::new).transpose().map_err(|_| corrupt())?,
            sources,
        });
    }
    Ok(out)
}

fn steps_in(conn: &Connection, workpack_id: WorkpackId) -> PortResult<Vec<SuggestionStep>> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT d.suggestion_id, d.decision, d.decided_at, d.decided_by, d.reason, d.lead
             FROM suggestion_decision d
             JOIN suggestion s ON s.suggestion_id = d.suggestion_id
             WHERE s.tender_id = ?1
             ORDER BY d.decision_no",
        )
        .map_err(db("list suggestion decisions"))?;
    let rows = stmt
        .query_map([workpack_id.to_string()], |row| {
            Ok(StepRow {
                sid: row.get(0)?,
                decision: row.get(1)?,
                decided_at: row.get(2)?,
                decided_by: row.get(3)?,
                reason: row.get(4)?,
                lead: row.get(5)?,
            })
        })
        .map_err(db("list suggestion decisions"))?;
    rows.map(|row| step_of(&row.map_err(db("read a suggestion decision"))?)).collect()
}

type SourceKey<'a> = (&'a str, Option<u32>);

/// What the passages from one page of one file have in common, and the passages.
#[derive(Default)]
struct SourceMeta<'a> {
    title: Option<&'a str>,
    doc_date: Option<PlainDate>,
    stale: bool,
    passages: Vec<&'a str>,
    offered_by: Option<KeyId>,
}

struct SuggestionRow {
    sid: String,
    req_id: String,
    round: i64,
    text: String,
    anchor: String,
    origin: String,
    checks_json: String,
    decision: String,
    decided_at: Option<i64>,
}

struct StepRow {
    sid: String,
    decision: String,
    decided_at: i64,
    decided_by: Option<String>,
    reason: Option<String>,
    lead: Option<String>,
}

fn step_of(row: &StepRow) -> PortResult<SuggestionStep> {
    let kinds = [StepKind::Accepted, StepKind::Rejected, StepKind::TakenBack];
    Ok(SuggestionStep {
        suggestion_id: row.sid.parse().map_err(|_| corrupt())?,
        kind: kinds.into_iter().find(|kind| kind.as_str() == row.decision).ok_or_else(corrupt)?,
        at: UtcMillis::new(row.decided_at).map_err(|_| corrupt())?,
        by: row.decided_by.as_deref().map(str::parse).transpose().map_err(|_| corrupt())?,
        reason: row.reason.as_deref().map(NonEmptyText::new).transpose().map_err(|_| corrupt())?,
        lead: row.lead.as_deref().map(serde_json::from_str).transpose().map_err(|_| corrupt())?,
    })
}

fn corrupt() -> PortError {
    PortError::new(PortErrorKind::Corrupt, "a stored suggestion does not parse")
}
