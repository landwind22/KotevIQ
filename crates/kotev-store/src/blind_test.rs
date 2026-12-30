//! The blind test of a released bid (FR-100, ADR-0094). Local only: the order in which an evaluator reads the two
//! versions never leaves this PC.

use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use kotev_domain::audit::AuditEntry;
use kotev_domain::ids::WorkpackId;
use kotev_domain::readiness::Criterion;
use kotev_domain::time::UtcMillis;
use rusqlite::{Row, TransactionBehavior, params};

use crate::{Store, audit, db};

/// What one evaluator of a release got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlindPack {
    pub tender_id: WorkpackId,
    pub round: u32,
    /// 1 or 2.
    pub evaluator: u8,
    /// Stands on the score sheet.
    pub code: String,
    pub polished_first: bool,
    /// How far the Compliance Rail may be from the evaluator, as the people agreed before the test.
    pub agreed_gap_bp: u16,
    pub rail_bp: u16,
    pub criteria: Vec<Criterion>,
    pub made_at: UtcMillis,
}

/// What one evaluator found. It outlives the tender.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlindScore {
    pub tender_id: WorkpackId,
    pub round: u32,
    pub evaluator: u8,
    pub title: String,
    pub original_bp: u16,
    pub polished_bp: u16,
    pub rail_bp: u16,
    pub agreed_gap_bp: u16,
    /// Clauses that the Compliance Rail gave every point and the evaluator found no answer to.
    pub no_answer_found: u32,
    pub scored_at: UtcMillis,
}

const fn corrupt(what: &'static str) -> PortError {
    PortError::new(PortErrorKind::Corrupt, what)
}

fn id_and_time(tender_id: &str, at: i64, what: &'static str) -> Result<(WorkpackId, UtcMillis), PortError> {
    let tender_id = tender_id.parse().map_err(|_| corrupt(what))?;
    Ok((tender_id, UtcMillis::new(at).map_err(|_| corrupt(what))?))
}

fn pack(row: &Row<'_>) -> rusqlite::Result<PortResult<BlindPack>> {
    let (tender_id, criteria): (String, String) = (row.get(0)?, row.get(7)?);
    let made_at: i64 = row.get(8)?;
    let (round, evaluator, code) = (row.get(1)?, row.get(2)?, row.get(3)?);
    let (polished_first, agreed_gap_bp, rail_bp) = (row.get(4)?, row.get(5)?, row.get(6)?);
    Ok(id_and_time(&tender_id, made_at, "a blind pack").and_then(|(tender_id, made_at)| {
        let criteria = serde_json::from_str(&criteria).map_err(|_| corrupt("the criteria of a blind pack"))?;
        Ok(BlindPack { tender_id, round, evaluator, code, polished_first, agreed_gap_bp, rail_bp, criteria, made_at })
    }))
}

fn score(row: &Row<'_>) -> rusqlite::Result<PortResult<BlindScore>> {
    let tender_id: String = row.get(0)?;
    let scored_at: i64 = row.get(9)?;
    let (round, evaluator, title) = (row.get(1)?, row.get(2)?, row.get(3)?);
    let (original_bp, polished_bp, rail_bp) = (row.get(4)?, row.get(5)?, row.get(6)?);
    let (agreed_gap_bp, no_answer_found) = (row.get(7)?, row.get(8)?);
    Ok(id_and_time(&tender_id, scored_at, "a blind score").map(|(tender_id, scored_at)| BlindScore {
        tender_id,
        round,
        evaluator,
        title,
        original_bp,
        polished_bp,
        rail_bp,
        agreed_gap_bp,
        no_answer_found,
        scored_at,
    }))
}

impl Store {
    /// Keeps the packs of a release together. A release that has packs keeps those, because an evaluator may hold one.
    pub fn keep_blind_packs(&self, packs: &[BlindPack; 2]) -> PortResult<()> {
        self.with_conn(|conn| {
            let saving = || db("save the blind packs");
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(saving())?;
            for pack in packs {
                let criteria = serde_json::to_string(&pack.criteria).map_err(|_| corrupt("a blind pack"))?;
                tx.execute(
                    "INSERT INTO blind_pack (tender_id, round, evaluator, code, polished_first, agreed_gap_bp, rail_bp,
                                             criteria, made_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) ON CONFLICT (tender_id, round, evaluator) DO NOTHING",
                    params![
                        pack.tender_id.to_string(),
                        pack.round,
                        pack.evaluator,
                        pack.code,
                        pack.polished_first,
                        pack.agreed_gap_bp,
                        pack.rail_bp,
                        criteria,
                        pack.made_at.get(),
                    ],
                )
                .map_err(saving())?;
            }
            tx.commit().map_err(saving())
        })
    }

    /// Drops the packs of a release that no evaluator can hold, because no file of them came out.
    pub fn forget_blind_packs(&self, tender_id: WorkpackId, round: u32) -> PortResult<()> {
        self.with_conn(|conn| {
            conn.execute(
                "DELETE FROM blind_pack WHERE tender_id = ?1 AND round = ?2",
                params![tender_id.to_string(), round],
            )
            .map(|_| ())
            .map_err(db("forget the blind packs"))
        })
    }

    /// The packs of a tender, the newest release first.
    pub fn blind_packs(&self, tender_id: WorkpackId) -> PortResult<Vec<BlindPack>> {
        self.with_read_conn(|conn| {
            let read = || db("read the blind packs");
            let mut stmt = conn
                .prepare_cached(
                    "SELECT tender_id, round, evaluator, code, polished_first, agreed_gap_bp, rail_bp, criteria, made_at
                     FROM blind_pack WHERE tender_id = ?1 ORDER BY round DESC, evaluator",
                )
                .map_err(read())?;
            let rows = stmt.query_map([tender_id.to_string()], pack).map_err(read())?;
            rows.map(|row| row.map_err(read())?).collect()
        })
    }

    /// Records what an evaluator found, with the audit entry of the person who read the sheet in. A corrected sheet
    /// takes the place of the one before.
    pub fn record_blind_score(&self, score: &BlindScore, change: AuditEntry) -> PortResult<()> {
        self.with_conn(|conn| {
            let saving = || db("save a blind score");
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(saving())?;
            tx.execute(
                "INSERT OR REPLACE INTO blind_score (tender_id, round, evaluator, title, original_bp, polished_bp, rail_bp,
                                                     agreed_gap_bp, no_answer_found, scored_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    score.tender_id.to_string(),
                    score.round,
                    score.evaluator,
                    score.title,
                    score.original_bp,
                    score.polished_bp,
                    score.rail_bp,
                    score.agreed_gap_bp,
                    score.no_answer_found,
                    score.scored_at.get(),
                ],
            )
            .map_err(saving())?;
            audit::append(&tx, self.digest.as_ref(), change)?;
            tx.commit().map_err(saving())
        })
    }

    /// What every evaluator of every tender found, tender by tender.
    pub fn blind_scores(&self) -> PortResult<Vec<BlindScore>> {
        self.with_read_conn(|conn| {
            let read = || db("read the blind scores");
            let mut stmt = conn
                .prepare_cached(
                    "SELECT tender_id, round, evaluator, title, original_bp, polished_bp, rail_bp, agreed_gap_bp,
                            no_answer_found, scored_at
                     FROM blind_score ORDER BY title, tender_id, round, evaluator",
                )
                .map_err(read())?;
            let rows = stmt.query_map([], score).map_err(read())?;
            rows.map(|row| row.map_err(read())?).collect()
        })
    }
}
