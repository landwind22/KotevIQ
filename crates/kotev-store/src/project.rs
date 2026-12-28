//! Rewrites one tender's read models from the fold, inside the commit's transaction.
//!
//! The projection writes only the difference: rows that left the state are deleted, changed
//! rows are updated and new rows are inserted. It never updates a row a trigger freezes. A
//! section version (T-01) or a superseded requirement (T-07) that must change is deleted and
//! inserted again. That happens only when a late event with an earlier clock makes the fold
//! refuse an event it had applied before, so the row now describes a different fact.
//!
//! Every row it writes is a fact the fold already accepted. The triggers guard against writes
//! that bypass the fold; they must never refuse a state the fold can reach.

use std::collections::BTreeMap;

use kotev_app::ports::{ObjectName, PortResult};
use kotev_domain::ids::WorkpackId;
use kotev_domain::readiness::TenderReadiness;
use kotev_domain::state::{RoundInProgress, TenderState};
use kotev_domain::tender::{DocKind, MissingItemStatus, Score, Supersession, Tender, TenderStatus};
use kotev_domain::time::UtcMillis;
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, params_from_iter};
use serde::Serialize;

use crate::{db, encoding_error};

type Row = Vec<Value>;

/// Whether an existing row may be updated in place.
#[derive(Debug, Clone, Copy)]
enum Frozen {
    Never,
    Always,
    /// Frozen once this column holds a value.
    WhenSet(&'static str),
}

#[derive(Debug)]
struct Table {
    name: &'static str,
    /// Comma-separated, in the order the row builders fill them.
    columns: &'static str,
    /// The first `key` columns identify a row.
    key: usize,
    /// Selects the rows of one tender. `?1` is the tender's ID, its Work Pack ID.
    scope: &'static str,
    frozen: Frozen,
}

impl Table {
    fn columns(&self) -> Vec<&'static str> {
        self.columns.split(',').map(str::trim).collect()
    }
}

/// Every table holds the rows of one tender under its Work Pack ID first, so no key spans
/// tenders: the other IDs are chosen by authors, and a decoy Work Pack may reuse them.
const TENDER_ROWS: &str = "tender_id = ?1";

const fn table(name: &'static str, columns: &'static str, key: usize, frozen: Frozen) -> Table {
    Table { name, columns, key, scope: TENDER_ROWS, frozen }
}

const TENDER: Table = table(
    "tender",
    "tender_id, org_id, title, buyer, reference_no, jurisdiction, submission_method, deadline_at, tz_name, status,
     critical, confirmed_by, confirmed_at, outcome, round_in_progress, round_imported_at, submitted_at, closed_at,
     retention_until, shredded_at, key_epoch, created_at",
    1,
    Frozen::Never,
);
const REMOVED_DEVICE: Table = table("removed_device", "tender_id, device_id", 2, Frozen::Never);
const DOCUMENT: Table = table(
    "tender_document",
    "tender_id, doc_id, file_name, sha256, pages, kind, addendum_no, readability, received_at",
    2,
    Frozen::Never,
);
const DEADLINE_CHANGE: Table = table(
    "deadline_change",
    "tender_id, change_id, old_deadline_at, old_tz_name, new_deadline_at, new_tz_name, source_doc_id, changed_by,
     changed_at",
    2,
    Frozen::Never,
);
const SECTION: Table = table("section", "tender_id, section_id, department, owner_key_id, status", 2, Frozen::Never);
const SECTION_VERSION: Table = table(
    "section_version",
    "tender_id, version_id, section_id, seq, author_key_id, object_uri, parent_version_id, created_at",
    2,
    Frozen::Always,
);
const MILESTONE: Table = table("milestone", "tender_id, milestone_id, name, due_at, channels", 2, Frozen::Never);
const APPROVAL: Table = table(
    "approval",
    "tender_id, approval_id, round, approved_by, imported_at, approved_at, change_count, acknowledged_gaps, outputs",
    2,
    Frozen::Never,
);
const REVIEW: Table = table("review_decision", "tender_id, approval_id, section_id, decision", 3, Frozen::Never);
const REQUIREMENT: Table = table(
    "requirement",
    "tender_id, req_id, doc_id, section_id, clause_ref, page, quote, kind, mandatory, pass_fail, condition,
     weight_thousandths, confidence, status, override_reason, superseded, superseded_by, extracted_at",
    2,
    Frozen::WhenSet("superseded"),
);
const SHARE: Table = table("requirement_share", "tender_id, req_id, section_id", 3, Frozen::Never);
const EVIDENCE: Table = table(
    "evidence_link",
    "tender_id, req_id, ord, evidence_id, form, content_hash, doc_date, expires_on",
    3,
    Frozen::Never,
);
const MISSING_ITEM: Table = table(
    "missing_item",
    "tender_id, item_id, req_id, brief, required_format, standard_ref, source_hint, owner_key_id, status,
     resolved_at, resolved_evidence, waived_reason, waived_by",
    2,
    Frozen::Never,
);
const READINESS_LINE: Table = table(
    "readiness_line",
    "tender_id, section_id, req_id, weight_thousandths, score, reason, blocks_gate",
    3,
    Frozen::Never,
);

/// Brings the read models of one Work Pack in line with `state` and `readiness`.
pub(crate) fn write(
    conn: &Connection,
    workpack_id: WorkpackId,
    state: &TenderState,
    readiness: &TenderReadiness,
) -> PortResult<()> {
    let tid = workpack_id.to_string();
    let Some(tender) = &state.tender else {
        // No tender yet, or its creation was refused: nothing of it may remain.
        return sync(conn, &TENDER, &tid, Vec::new());
    };
    sync(conn, &TENDER, &tid, vec![tender_row(&tid, tender, state.round_in_progress)?])?;
    sync(conn, &REMOVED_DEVICE, &tid, state.removed_devices.iter().map(|d| vec![text(&tid), text(d)]).collect())?;
    sync(conn, &DOCUMENT, &tid, document_rows(&tid, state)?)?;
    sync(conn, &DEADLINE_CHANGE, &tid, deadline_change_rows(&tid, state))?;
    sync(conn, &SECTION, &tid, section_rows(&tid, state)?)?;
    sync(conn, &SECTION_VERSION, &tid, version_rows(&tid, state))?;
    sync(conn, &MILESTONE, &tid, milestone_rows(&tid, state)?)?;
    sync(conn, &APPROVAL, &tid, approval_rows(&tid, state)?)?;
    sync(conn, &REVIEW, &tid, review_rows(&tid, state)?)?;
    // Evidence goes in before a requirement can turn "met" (T-03), and again afterwards to
    // restore the links of any superseded requirement that was replaced.
    let evidence = evidence_rows(&tid, state)?;
    sync(conn, &EVIDENCE, &tid, evidence.clone())?;
    sync(conn, &REQUIREMENT, &tid, requirement_rows(&tid, state)?)?;
    sync(conn, &EVIDENCE, &tid, evidence)?;
    let shares = state
        .requirements
        .values()
        .flat_map(|r| r.shared_with.iter().map(|s| vec![text(&tid), text(r.req_id), text(s)]));
    sync(conn, &SHARE, &tid, shares.collect())?;
    sync(conn, &MISSING_ITEM, &tid, missing_item_rows(&tid, state)?)?;
    sync(conn, &READINESS_LINE, &tid, readiness_line_rows(&tid, readiness)?)?;
    append_snapshots(conn, &tid, state, readiness)?;
    conn.execute("DELETE FROM readiness_recompute WHERE tender_id = ?1", [&tid])
        .map_err(db("clear a finished readiness recompute"))?;
    Ok(())
}

/// Deletes the rows of `table` in scope that `rows` lacks, updates the ones that differ and
/// inserts the rest. Deletes run first and inserts last, so a unique key a row gives up is
/// free before another row takes it.
fn sync(conn: &Connection, table: &Table, scope_id: &str, rows: Vec<Row>) -> PortResult<()> {
    let existing = existing_rows(conn, table, scope_id)?;
    let desired: BTreeMap<String, Row> = rows.into_iter().map(|row| (key_of(table, &row), row)).collect();

    for (key, row) in &existing {
        if !desired.contains_key(key) {
            delete(conn, table, row)?;
        }
    }
    let (mut updates, mut inserts) = (Vec::new(), Vec::new());
    for (key, row) in &desired {
        match existing.get(key) {
            None => inserts.push(row),
            Some(old) if old == row => {}
            Some(old) if is_frozen(table, old) => {
                delete(conn, table, old)?;
                inserts.push(row);
            }
            Some(_) => updates.push(row),
        }
    }
    let columns = table.columns();
    let (keys, values) = columns.split_at(table.key);
    let update_sql = format!(
        "UPDATE {} SET {} WHERE {}",
        table.name,
        placeholders(values, table.key, ", "),
        placeholders(keys, 0, " AND ")
    );
    for row in updates {
        conn.prepare_cached(&update_sql)
            .and_then(|mut stmt| stmt.execute(params_from_iter(row)))
            .map_err(db("update a read model row"))?;
    }
    let numbers: Vec<String> = (1..=columns.len()).map(|n| format!("?{n}")).collect();
    let insert_sql = format!("INSERT INTO {} ({}) VALUES ({})", table.name, columns.join(", "), numbers.join(", "));
    for row in inserts {
        conn.prepare_cached(&insert_sql)
            .and_then(|mut stmt| stmt.execute(params_from_iter(row)))
            .map_err(db("insert a read model row"))?;
    }
    Ok(())
}

fn existing_rows(conn: &Connection, table: &Table, scope_id: &str) -> PortResult<BTreeMap<String, Row>> {
    let width = table.columns().len();
    let sql = format!("SELECT {} FROM {} WHERE {}", table.columns, table.name, table.scope);
    let mut stmt = conn.prepare_cached(&sql).map_err(db("read a read model"))?;
    let rows = stmt
        .query_map([scope_id], |row| (0..width).map(|i| row.get::<_, Value>(i)).collect::<Result<Row, _>>())
        .map_err(db("read a read model"))?;
    rows.map(|row| row.map(|row| (key_of(table, &row), row))).collect::<Result<_, _>>().map_err(db("read a read model"))
}

fn delete(conn: &Connection, table: &Table, row: &[Value]) -> PortResult<()> {
    let columns = table.columns();
    let sql = format!("DELETE FROM {} WHERE {}", table.name, placeholders(&columns[..table.key], 0, " AND "));
    conn.prepare_cached(&sql)
        .and_then(|mut stmt| stmt.execute(params_from_iter(row.iter().take(table.key))))
        .map_err(db("delete a read model row"))?;
    Ok(())
}

/// `a = ?1, b = ?2`, numbered from `first + 1`.
fn placeholders(columns: &[&str], first: usize, separator: &str) -> String {
    let parts: Vec<String> = columns.iter().zip(first + 1..).map(|(column, n)| format!("{column} = ?{n}")).collect();
    parts.join(separator)
}

fn key_of(table: &Table, row: &[Value]) -> String {
    let mut key = String::new();
    for value in row.iter().take(table.key) {
        match value {
            Value::Text(text) => key.push_str(text),
            Value::Integer(n) => key.push_str(&n.to_string()),
            _ => {}
        }
        key.push('\u{1f}');
    }
    key
}

fn is_frozen(table: &Table, row: &[Value]) -> bool {
    match table.frozen {
        Frozen::Never => false,
        Frozen::Always => true,
        Frozen::WhenSet(column) => table
            .columns()
            .iter()
            .position(|c| *c == column)
            .and_then(|i| row.get(i))
            .is_some_and(|value| *value != Value::Null),
    }
}

fn tender_row(tid: &str, t: &Tender, round: Option<RoundInProgress>) -> PortResult<Row> {
    let confirmed = t.confirmed.as_ref();
    Ok(vec![
        text(tid),
        text(t.org_id),
        text(&t.title),
        opt_text(t.buyer.as_deref()),
        opt_text(t.reference_no.as_deref()),
        opt_text(t.jurisdiction.as_deref()),
        opt_text(confirmed.map(|c| &c.submission_method)),
        opt_at(confirmed.map(|c| c.deadline.at)),
        opt_text(confirmed.map(|c| &c.deadline.tz)),
        name(&t.status)?,
        flag(t.critical),
        opt_text(confirmed.map(|c| c.confirmed_by)),
        opt_at(confirmed.map(|c| c.confirmed_at)),
        opt_name(t.outcome.as_ref())?,
        opt_int(round.map(|r| r.round)),
        opt_at(round.map(|r| r.imported_at)),
        opt_at(t.submitted_at),
        opt_at(t.closed_at),
        opt_at(t.retention_until),
        opt_at(t.shredded_at),
        int(t.key_epoch),
        at(t.created_at),
    ])
}

fn document_rows(tid: &str, state: &TenderState) -> PortResult<Vec<Row>> {
    state
        .documents
        .values()
        .map(|d| {
            let (kind, addendum_no) = match d.kind {
                DocKind::Main => ("main", None),
                DocKind::Annex => ("annex", None),
                DocKind::Addendum { addendum_no } => ("addendum", Some(addendum_no)),
            };
            Ok(vec![
                text(tid),
                text(d.doc_id),
                text(&d.file_name),
                text(d.sha256.as_str()),
                opt_int(d.pages),
                text(kind),
                opt_int(addendum_no),
                json(&d.readability)?,
                at(d.received_at),
            ])
        })
        .collect()
}

fn deadline_change_rows(tid: &str, state: &TenderState) -> Vec<Row> {
    let rows = state.deadline_changes.iter().map(|c| {
        vec![
            text(tid),
            text(c.change_id),
            at(c.old.at),
            text(&c.old.tz),
            at(c.new.at),
            text(&c.new.tz),
            opt_text(c.source_doc_id),
            text(c.changed_by),
            at(c.changed_at),
        ]
    });
    rows.collect()
}

fn section_rows(tid: &str, state: &TenderState) -> PortResult<Vec<Row>> {
    let rows = state
        .sections
        .values()
        .map(|s| Ok(vec![text(tid), text(s.section_id), name(&s.department)?, text(s.owner_key_id), name(&s.status)?]));
    rows.collect()
}

fn version_rows(tid: &str, state: &TenderState) -> Vec<Row> {
    let rows = state.sections.values().flat_map(|s| {
        s.versions.iter().map(|v| {
            vec![
                text(tid),
                text(v.version_id),
                text(s.section_id),
                int(v.seq),
                text(v.author_key_id),
                text(ObjectName::section_version(v.version_id).as_str()),
                opt_text(v.parent_version_id),
                at(v.created_at),
            ]
        })
    });
    rows.collect()
}

fn milestone_rows(tid: &str, state: &TenderState) -> PortResult<Vec<Row>> {
    let rows = state
        .milestones
        .values()
        .map(|m| Ok(vec![text(tid), text(m.milestone_id), text(&m.name), at(m.due_at), json(&m.channels)?]));
    rows.collect()
}

fn approval_rows(tid: &str, state: &TenderState) -> PortResult<Vec<Row>> {
    let rows = state.approvals.iter().map(|a| {
        Ok(vec![
            text(tid),
            text(a.approval_id),
            int(a.round),
            text(a.approved_by),
            at(a.imported_at),
            at(a.approved_at),
            int(a.change_count),
            json(&a.acknowledged_gaps)?,
            json(&a.outputs)?,
        ])
    });
    rows.collect()
}

fn review_rows(tid: &str, state: &TenderState) -> PortResult<Vec<Row>> {
    let rows = state.approvals.iter().flat_map(|a| {
        a.reviews
            .iter()
            .map(|(section, decision)| Ok(vec![text(tid), text(a.approval_id), text(section), name(decision)?]))
    });
    rows.collect()
}

fn requirement_rows(tid: &str, state: &TenderState) -> PortResult<Vec<Row>> {
    let rows = state.requirements.values().map(|r| {
        let (superseded, superseded_by) = match r.superseded {
            None => (Value::Null, Value::Null),
            Some(Supersession::ReplacedBy(by)) => (text("replaced"), text(by)),
            // This table says only that the clause no longer counts. The events keep who struck it, and why.
            Some(Supersession::Withdrawn | Supersession::Struck) => (text("withdrawn"), Value::Null),
        };
        Ok(vec![
            text(tid),
            text(r.req_id),
            text(r.doc_id),
            text(r.section_id),
            opt_text(r.clause_ref.as_deref()),
            int(r.page.get()),
            text(&r.quote),
            name(&r.kind)?,
            flag(r.mandatory),
            flag(r.pass_fail),
            opt_text(r.condition.as_deref()),
            int(r.weight.thousandths()),
            opt_name(r.confidence.as_ref())?,
            name(&r.status)?,
            opt_text(r.override_reason.as_ref()),
            superseded,
            superseded_by,
            at(r.extracted_at),
        ])
    });
    rows.collect()
}

fn evidence_rows(tid: &str, state: &TenderState) -> PortResult<Vec<Row>> {
    let rows = state.requirements.values().flat_map(|r| {
        r.evidence.iter().enumerate().map(|(ord, e)| {
            Ok(vec![
                text(tid),
                text(r.req_id),
                Value::Integer(i64::try_from(ord).map_err(|_| encoding_error())?),
                text(e.evidence_id),
                name(&e.form)?,
                text(e.content_hash.as_str()),
                opt_text(e.doc_date),
                opt_text(e.expires_on),
            ])
        })
    });
    rows.collect()
}

fn missing_item_rows(tid: &str, state: &TenderState) -> PortResult<Vec<Row>> {
    let rows = state.missing_items.values().map(|i| {
        let null = || Value::Null;
        let (status, resolved_at, resolved_evidence, waived_reason, waived_by) = match &i.status {
            MissingItemStatus::Open => ("open", null(), null(), null(), null()),
            MissingItemStatus::Requested => ("requested", null(), null(), null(), null()),
            MissingItemStatus::Resolved { resolved_at, evidence } => {
                ("resolved", at(*resolved_at), json(evidence)?, null(), null())
            }
            MissingItemStatus::Waived { reason, waived_by } => {
                ("waived", null(), null(), text(reason), text(waived_by))
            }
        };
        Ok(vec![
            text(tid),
            text(i.item_id),
            text(i.req_id),
            text(&i.brief),
            opt_text(i.required_format.as_deref()),
            opt_text(i.standard_ref.as_deref()),
            opt_text(i.source_hint.as_deref()),
            text(i.owner_key_id),
            text(status),
            resolved_at,
            resolved_evidence,
            waived_reason,
            waived_by,
        ])
    });
    rows.collect()
}

fn readiness_line_rows(tid: &str, readiness: &TenderReadiness) -> PortResult<Vec<Row>> {
    let rows = readiness.sections.iter().flat_map(|s| {
        s.lines.iter().map(|line| {
            let score = match line.score {
                Score::Zero => 0.0,
                Score::Half => 0.5,
                Score::Full => 1.0,
            };
            Ok(vec![
                text(tid),
                text(s.section_id),
                text(line.req_id),
                int(line.weight.thousandths()),
                Value::Real(score),
                name(&line.reason)?,
                flag(line.blocks_gate),
            ])
        })
    });
    rows.collect()
}

/// Appends per-section and tender-level snapshots whenever score, band or gate changes, and
/// freezes first-GO and submission-time analytics stamps without drifting at close.
fn append_snapshots(conn: &Connection, tid: &str, state: &TenderState, readiness: &TenderReadiness) -> PortResult<()> {
    for section in &readiness.sections {
        // A section with nothing to score has no band; it is not a point on the trend.
        let (Some(score_bp), Some(band)) = (section.score.all.basis_points(), section.band) else { continue };
        let section_id = section.section_id.to_string();
        let current = (i64::from(score_bp), name(&band)?, i64::from(section.gate_open));
        let latest = conn
            .query_row(
                "SELECT score_bp, band, gate_open FROM readiness_snapshot
                 WHERE tender_id = ?1 AND section_id = ?2 ORDER BY snapshot_id DESC LIMIT 1",
                [tid, &section_id],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Value>(1)?, row.get::<_, i64>(2)?)),
            )
            .optional()
            .map_err(db("read the last readiness snapshot"))?;
        if latest.as_ref() != Some(&current) {
            conn.execute(
                "INSERT INTO readiness_snapshot (tender_id, section_id, score_bp, band, gate_open, computed_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![tid, section_id, current.0, current.1, current.2, readiness.computed_at.get()],
            )
            .map_err(db("append a readiness snapshot"))?;
        }
    }
    if let (Some(score_bp), Some(band)) = (readiness.score.all.basis_points(), readiness.band) {
        let open_gates: i64 = readiness.sections.iter().map(|s| i64::from(s.gate_open)).sum();
        let others_bp = readiness.score.others.basis_points().map(i64::from);
        let current = (i64::from(score_bp), name(&band)?, i64::from(readiness.blocked), others_bp, Some(open_gates));
        let latest = conn
            .query_row(
                "SELECT score_bp, band, blocked, others_bp, open_gates FROM tender_readiness_snapshot
                 WHERE tender_id = ?1 ORDER BY snapshot_id DESC LIMIT 1",
                [tid],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
            )
            .optional()
            .map_err(db("read the last tender readiness snapshot"))?;
        if latest.as_ref() != Some(&current) {
            let (score_bp, band, blocked, others_bp, open_gates) = current;
            conn.execute(
                "INSERT INTO tender_readiness_snapshot
                 (tender_id, score_bp, band, blocked, others_bp, open_gates, computed_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                rusqlite::params![tid, score_bp, band, blocked, others_bp, open_gates, readiness.computed_at.get()],
            )
            .map_err(db("append a tender readiness snapshot"))?;
        }
    }
    let first_go_at = readiness.is_ready().then_some(readiness.computed_at.get());
    let is_submitted = state.tender.as_ref().is_some_and(|t| t.status == TenderStatus::Submitted);
    let submitted_score_bps = is_submitted.then(|| readiness.score.all.basis_points().map(i64::from)).flatten();
    let submitted_gate_blocks: i64 =
        if is_submitted { readiness.sections.iter().map(|s| i64::from(s.gate_open)).sum() } else { 0 };
    let submitted_dept_scores_json = if is_submitted {
        let mut dept_scores: BTreeMap<String, Option<u16>> = BTreeMap::new();
        for sr in &readiness.sections {
            if let Some(sec) = state.sections.get(&sr.section_id)
                && let Ok(serde_json::Value::String(dept_name)) = serde_json::to_value(sec.department)
            {
                dept_scores.insert(dept_name, sr.score.all.basis_points());
            }
        }
        Some(serde_json::to_string(&dept_scores).map_err(|_| encoding_error())?)
    } else {
        None
    };
    if first_go_at.is_some() || is_submitted {
        conn.execute(
            "INSERT INTO tender_analytics_stamp (
                tender_id, first_go_at, submitted_score_bps, submitted_gate_blocks, submitted_dept_scores_json
             ) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (tender_id) DO UPDATE SET
                first_go_at = COALESCE(tender_analytics_stamp.first_go_at, excluded.first_go_at),
                submitted_score_bps = COALESCE(tender_analytics_stamp.submitted_score_bps, excluded.submitted_score_bps),
                submitted_gate_blocks = CASE
                    WHEN tender_analytics_stamp.submitted_score_bps IS NULL AND excluded.submitted_score_bps IS NOT NULL
                    THEN excluded.submitted_gate_blocks
                    ELSE tender_analytics_stamp.submitted_gate_blocks
                END,
                submitted_dept_scores_json = COALESCE(
                    tender_analytics_stamp.submitted_dept_scores_json,
                    excluded.submitted_dept_scores_json
                )",
            rusqlite::params![
                tid,
                first_go_at,
                submitted_score_bps,
                submitted_gate_blocks,
                submitted_dept_scores_json,
            ],
        )
        .map_err(db("record tender analytics stamp"))?;
    }
    Ok(())
}

#[expect(clippy::needless_pass_by_value, reason = "most callers hand over a Copy identifier")]
fn text(value: impl ToString) -> Value {
    Value::Text(value.to_string())
}

fn opt_text<T: ToString>(value: Option<T>) -> Value {
    value.map_or(Value::Null, text)
}

fn int(value: impl Into<i64>) -> Value {
    Value::Integer(value.into())
}

fn opt_int<T: Into<i64>>(value: Option<T>) -> Value {
    value.map_or(Value::Null, int)
}

fn flag(value: bool) -> Value {
    Value::Integer(i64::from(value))
}

fn at(value: UtcMillis) -> Value {
    Value::Integer(value.get())
}

fn opt_at(value: Option<UtcMillis>) -> Value {
    value.map_or(Value::Null, at)
}

/// A unit variant as the name serde gives it, so the stored vocabulary is the event vocabulary.
pub(crate) fn name<T: Serialize>(value: &T) -> PortResult<Value> {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(name)) => Ok(Value::Text(name)),
        _ => Err(encoding_error()),
    }
}

fn opt_name<T: Serialize>(value: Option<&T>) -> PortResult<Value> {
    value.map_or(Ok(Value::Null), name)
}

fn json<T: Serialize>(value: &T) -> PortResult<Value> {
    serde_json::to_string(value).map(Value::Text).map_err(|_| encoding_error())
}
