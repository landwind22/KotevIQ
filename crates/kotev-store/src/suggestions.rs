//! Local Final Polish suggestion storage (Authority PC only; never synced until Approve).
//!
//! SQLite trigger `t08_accept_needs_source` enforces rule C-09 directly at the database layer.

use std::collections::BTreeMap;

use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use kotev_domain::ids::{ReqId, SuggestionId, WorkpackId};
use kotev_domain::suggestion::{Checks, Origin, Suggestion, SuggestionSource};
use kotev_domain::tender::{NonEmptyText, PageNo};
use kotev_domain::time::{PlainDate, UtcMillis};
use rusqlite::{TransactionBehavior, params};

use crate::{Store, db, encoding_error};

/// Decision state stored on a suggestion row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuggestionDecision {
    Proposed,
    Accepted,
    Rejected,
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
    /// Persists a Final Polish suggestion and its cited sources in one transaction.
    pub fn save_suggestion(&self, workpack_id: WorkpackId, suggestion: &Suggestion) -> PortResult<()> {
        self.save_suggestion_at(workpack_id, suggestion, None)
    }

    /// Persists a Final Polish suggestion with an explicit proposal timestamp for review-latency telemetry.
    pub fn save_suggestion_at(
        &self,
        workpack_id: WorkpackId,
        suggestion: &Suggestion,
        proposed_at: Option<UtcMillis>,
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
            for ((src_ref, page), SourceMeta { title, doc_date, stale, passages }) in unique_sources {
                let passage = (!passages.is_empty()).then(|| passages.join("\n\n"));
                tx.execute(
                    "INSERT INTO suggestion_source (suggestion_id, source_ref, page, doc_date, stale, title, passage)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![id, src_ref, page, doc_date.map(|d| d.to_string()), i64::from(stale), title, passage],
                )
                .map_err(db("save a suggestion source"))?;
            }
            tx.commit().map_err(db("commit saving suggestion"))
        })
    }

    /// Loads every persisted suggestion for a tender's requirements, oldest first.
    pub fn suggestions_for_tender(&self, workpack_id: WorkpackId) -> PortResult<Vec<StoredSuggestion>> {
        let tid = workpack_id.to_string();
        self.with_read_conn(|conn| {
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
                    "SELECT ss.suggestion_id, ss.source_ref, ss.page, ss.doc_date, ss.stale, ss.title, ss.passage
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
                    ))
                })
                .map_err(db("list suggestion sources"))?;
            for src_row in src_rows {
                let (sid, source_ref, page, doc_date, stale, title, passage) =
                    src_row.map_err(db("read a suggestion source"))?;
                sources_by_id.entry(sid).or_default().push(SuggestionSource {
                    source_ref: NonEmptyText::new(&source_ref).map_err(|_| corrupt())?,
                    title: title.as_deref().map(NonEmptyText::new).transpose().map_err(|_| corrupt())?,
                    page: page.and_then(PageNo::new),
                    doc_date: doc_date.as_deref().map(str::parse::<PlainDate>).transpose().map_err(|_| corrupt())?,
                    stale: stale != 0,
                    passage: passage.as_deref().map(NonEmptyText::new).transpose().map_err(|_| corrupt())?,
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
        })
    }

    /// Records the Authority's decision on a `proposed` suggestion. Trigger `t08_accept_needs_source`
    /// refuses accepting any suggestion that lacks a source or failed checks.
    pub fn decide_suggestion(&self, suggestion_id: SuggestionId, accepted: bool, at: UtcMillis) -> PortResult<bool> {
        let decision = if accepted { "accepted" } else { "rejected" };
        self.with_conn(|conn| {
            let changed = conn
                .execute(
                    "UPDATE suggestion SET decision = ?2, decided_at = ?3
                     WHERE suggestion_id = ?1 AND decision = 'proposed'",
                    params![suggestion_id.to_string(), decision, at.get()],
                )
                .map_err(db("record a suggestion decision"))?;
            Ok(changed == 1)
        })
    }

    /// Takes the Authority's decision back, so the suggestion waits for one again. False when none was made.
    pub fn take_back_suggestion_decision(&self, suggestion_id: SuggestionId) -> PortResult<bool> {
        self.with_conn(|conn| {
            let changed = conn
                .execute(
                    "UPDATE suggestion SET decision = 'proposed', decided_at = NULL
                     WHERE suggestion_id = ?1 AND decision <> 'proposed'",
                    [suggestion_id.to_string()],
                )
                .map_err(db("take back a suggestion decision"))?;
            Ok(changed == 1)
        })
    }
}

type SourceKey<'a> = (&'a str, Option<u32>);

/// What the passages from one page of one file have in common, and the passages.
#[derive(Default)]
struct SourceMeta<'a> {
    title: Option<&'a str>,
    doc_date: Option<PlainDate>,
    stale: bool,
    passages: Vec<&'a str>,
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

fn corrupt() -> PortError {
    PortError::new(PortErrorKind::Corrupt, "a stored suggestion does not parse")
}
