//! Shredding removes the tender from this PC (FR-23, FR-88).
//!
//! The purge runs inside the commit that applies the shred, or the first commit after the
//! Work Pack's last event has been uploaded. In that one transaction it deletes the Work
//! Pack's events and outbox rows, its read models, its content keys, its section files and the
//! page texts of its documents, and writes the tombstone. `secure_delete` zeroes every deleted row in its page, and the
//! commit then empties the write-ahead log, which still held the pages as they were. A test
//! reads every decrypted page back and looks for the tender's title, a requirement quote
//! and a section draft.
//!
//! What can remain is what [`crate::keys`] lists for a shredded key: disk blocks outside the
//! file, and earlier copies of it.

use kotev_app::ports::{Envelopes, PortError, PortErrorKind, PortResult, SectionFiles, Tombstone};
use kotev_domain::fold::Shredded;
use kotev_domain::ids::{EventId, VersionId, WorkpackId};
use kotev_domain::time::UtcMillis;
use rusqlite::{Connection, OptionalExtension, params};

use crate::work_pack::note_attested;
use crate::{Store, db};

/// Whether an event of the Work Pack still waits to be uploaded.
fn waits_in_the_outbox(conn: &Connection, workpack: &str) -> PortResult<bool> {
    conn.query_row("SELECT EXISTS (SELECT 1 FROM outbox WHERE workpack_id = ?1)", [workpack], |row| row.get(0))
        .map_err(db("read the outbox of a shredded work pack"))
}

fn quarter_of(at: UtcMillis) -> String {
    let date = at.utc_date();
    let quarter = (u8::try_from(date.month()).unwrap_or(1).saturating_sub(1) / 3) + 1;
    format!("{}-Q{quarter}", date.year())
}

/// Rolls strictly numeric per-department counts into `dept_roi_rollup` before purging per-tender
/// `match_rating` rows so longitudinal ROI survives shred without retaining any tender identifier.
fn rollup_match_ratings_before_purge(conn: &Connection, workpack: &str, shredded_at: UtcMillis) -> PortResult<()> {
    let quarter = quarter_of(shredded_at);
    conn.execute(
        "INSERT INTO dept_roi_rollup (quarter, department, tender_count, useful_known, useful_forgotten, not_useful)
         SELECT ?1,
                department,
                1,
                SUM(CASE WHEN useful = 1 AND forgotten = 0 THEN 1 ELSE 0 END),
                SUM(CASE WHEN forgotten = 1 THEN 1 ELSE 0 END),
                SUM(CASE WHEN useful = 0 THEN 1 ELSE 0 END)
         FROM match_rating
         WHERE tender_id = ?2
           AND department IN ('qa_qc','hse','finance','core_technical','legal_hr_national_content')
         GROUP BY department
         ON CONFLICT (quarter, department) DO UPDATE SET
            tender_count = dept_roi_rollup.tender_count + excluded.tender_count,
            useful_known = dept_roi_rollup.useful_known + excluded.useful_known,
            useful_forgotten = dept_roi_rollup.useful_forgotten + excluded.useful_forgotten,
            not_useful = dept_roi_rollup.not_useful + excluded.not_useful",
        params![quarter, workpack],
    )
    .map_err(db("roll up department ROI before shred"))?;
    Ok(())
}

/// Deletes everything held for a shredded Work Pack and leaves its tombstone, unless events
/// of it still wait to be uploaded. Returns whether it purged. It takes the fold's proof, so
/// it cannot run on a set of events that the whole set would not shred.
///
/// The events go first: the trigger that guards them lets an event go only while its tender
/// row says shredded, and that row is deleted next, with every read model below it.
pub(crate) fn purge(conn: &Connection, workpack_id: WorkpackId, shredded: &Shredded) -> PortResult<bool> {
    let workpack = workpack_id.to_string();
    if waits_in_the_outbox(conn, &workpack)? {
        return Ok(false);
    }
    rollup_match_ratings_before_purge(conn, &workpack, shredded.at())?;
    for (step, sql) in [
        ("delete a shredded work pack's events", "DELETE FROM sync_event WHERE workpack_id = ?1"),
        (
            "delete a shredded work pack's section publish flags",
            "DELETE FROM section_publish WHERE section_id IN (SELECT section_id FROM section WHERE tender_id = ?1)",
        ),
        (
            "delete a shredded work pack's heritage matches",
            "DELETE FROM match WHERE req_id IN (SELECT req_id FROM requirement WHERE tender_id = ?1)",
        ),
        ("delete a shredded work pack's read models", "DELETE FROM tender WHERE tender_id = ?1"),
        ("delete a shredded work pack's keys", "DELETE FROM content_key WHERE workpack_id = ?1"),
        ("delete a shredded work pack's section files", "DELETE FROM section_file WHERE workpack_id = ?1"),
        ("delete a shredded work pack's release files", "DELETE FROM release_file WHERE tender_id = ?1"),
        ("delete a shredded work pack's envelopes", "DELETE FROM sync_envelope WHERE workpack_id = ?1"),
        ("delete a shredded work pack's page texts", "DELETE FROM tender_page WHERE tender_id = ?1"),
        ("delete a shredded work pack's OCR runs", "DELETE FROM ocr_run WHERE tender_id = ?1"),
        ("delete a shredded work pack's requirement reviews", "DELETE FROM requirement_review WHERE tender_id = ?1"),
        ("delete a shredded work pack's source paths", "DELETE FROM tender_source_path WHERE tender_id = ?1"),
        ("delete a shredded work pack's offered passages", "DELETE FROM offered_passages WHERE tender_id = ?1"),
        ("delete a shredded work pack's in-app alerts", "DELETE FROM in_app_alert WHERE tender_id = ?1"),
        ("delete a shredded work pack's match ratings", "DELETE FROM match_rating WHERE tender_id = ?1"),
        (
            "delete a shredded work pack's transferred decisions",
            "DELETE FROM transferred_decision WHERE tender_id = ?1",
        ),
        (
            "delete a shredded work pack's imported decision trails",
            "DELETE FROM imported_decision_trail WHERE tender_id = ?1",
        ),
        (
            "delete a shredded work pack's decision trail outbox",
            "DELETE FROM decision_trail_outbox WHERE tender_id = ?1",
        ),
        (
            "delete a shredded work pack's sent decision trail timestamp",
            "DELETE FROM sent_decision_trail WHERE tender_id = ?1",
        ),
    ] {
        conn.execute(sql, [&workpack]).map_err(db(step))?;
    }
    conn.execute(
        "INSERT INTO shredded_work_pack (workpack_id, shredded_at) VALUES (?1, ?2) ON CONFLICT (workpack_id) DO NOTHING",
        params![workpack, shredded.at().get()],
    )
    .map_err(db("write a tombstone"))?;
    Ok(true)
}

pub(crate) fn tombstone(conn: &Connection, workpack_id: WorkpackId) -> PortResult<Option<Tombstone>> {
    let row: Option<i64> = conn
        .query_row(
            "SELECT shredded_at FROM shredded_work_pack WHERE workpack_id = ?1",
            [workpack_id.to_string()],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("read a tombstone"))?;
    row.map(|shredded_at| {
        let shredded_at =
            UtcMillis::new(shredded_at).map_err(|_| PortError::new(PortErrorKind::Corrupt, "tombstone row"))?;
        Ok(Tombstone { shredded_at })
    })
    .transpose()
}

impl Store {
    /// Every Work Pack of which this PC keeps only the tombstone.
    pub fn shredded_work_packs(&self) -> PortResult<Vec<WorkpackId>> {
        self.with_conn(|conn| {
            let mut stmt = conn
                .prepare_cached("SELECT workpack_id FROM shredded_work_pack ORDER BY workpack_id")
                .map_err(db("list the tombstones"))?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0)).map_err(db("list the tombstones"))?;
            rows.map(|id| {
                let id = id.map_err(db("list the tombstones"))?;
                id.parse().map_err(|_| PortError::new(PortErrorKind::Corrupt, "tombstone row"))
            })
            .collect()
        })
    }

    /// The decrypted draft of a section version this PC holds for a Work Pack.
    pub fn section_draft(&self, workpack_id: WorkpackId, version_id: VersionId) -> PortResult<Option<Vec<u8>>> {
        self.section_column("draft", workpack_id, version_id)
    }

    /// Deletes this PC's copy of a version whose event was never written. Deleting a version
    /// that is not here succeeds.
    pub fn forget_section(&self, workpack_id: WorkpackId, version_id: VersionId) -> PortResult<()> {
        self.with_conn(|conn| {
            conn.execute(
                "DELETE FROM section_file WHERE workpack_id = ?1 AND version_id = ?2",
                [workpack_id.to_string(), version_id.to_string()],
            )
            .map_err(db("delete a section file"))?;
            Ok(())
        })
    }

    fn section_column(
        &self,
        column: &'static str,
        workpack_id: WorkpackId,
        version_id: VersionId,
    ) -> PortResult<Option<Vec<u8>>> {
        self.with_conn(|conn| {
            conn.query_row(
                &format!("SELECT {column} FROM section_file WHERE workpack_id = ?1 AND version_id = ?2"),
                [workpack_id.to_string(), version_id.to_string()],
                |row| row.get(0),
            )
            .optional()
            .map_err(db("read a section file"))
        })
    }
}

impl SectionFiles for Store {
    fn sealed(&self, workpack_id: WorkpackId, version_id: VersionId) -> PortResult<Option<Vec<u8>>> {
        self.section_column("sealed", workpack_id, version_id)
    }

    fn holds(&self, workpack_id: WorkpackId, version_id: VersionId) -> PortResult<bool> {
        self.with_conn(|conn| {
            conn.query_row(
                "SELECT EXISTS (SELECT 1 FROM section_file WHERE workpack_id = ?1 AND version_id = ?2)",
                [workpack_id.to_string(), version_id.to_string()],
                |row| row.get(0),
            )
            .map_err(db("look for a section file"))
        })
    }

    /// A Work Pack this PC has shredded keeps nothing: the write is skipped.
    fn keep(&self, workpack_id: WorkpackId, version_id: VersionId, sealed: &[u8], draft: &[u8]) -> PortResult<()> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO section_file (version_id, workpack_id, sealed, draft)
                 SELECT ?1, ?2, ?3, ?4 WHERE NOT EXISTS (SELECT 1 FROM shredded_work_pack WHERE workpack_id = ?2)
                 ON CONFLICT (workpack_id, version_id) DO NOTHING",
                params![version_id.to_string(), workpack_id.to_string(), sealed, draft],
            )
            .map_err(db("keep a section file"))?;
            Ok(())
        })
    }
}

impl Envelopes for Store {
    fn envelope(&self, workpack_id: WorkpackId, event_id: EventId) -> PortResult<Option<Vec<u8>>> {
        self.with_conn(|conn| {
            conn.query_row(
                "SELECT envelope FROM sync_envelope WHERE workpack_id = ?1 AND event_id = ?2",
                [workpack_id.to_string(), event_id.to_string()],
                |row| row.get(0),
            )
            .optional()
            .map_err(db("read an envelope"))
        })
    }

    /// A Work Pack this PC has shredded keeps nothing: the write is skipped.
    fn keep_envelope(&self, workpack_id: WorkpackId, event_id: EventId, bytes: &[u8]) -> PortResult<()> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO sync_envelope (workpack_id, event_id, envelope)
                 SELECT ?1, ?2, ?3 WHERE NOT EXISTS (SELECT 1 FROM shredded_work_pack WHERE workpack_id = ?1)
                 ON CONFLICT (workpack_id, event_id) DO NOTHING",
                params![workpack_id.to_string(), event_id.to_string(), bytes],
            )
            .map_err(db("keep an envelope"))?;
            Ok(())
        })
    }

    fn note_attested(&self, event_id: EventId, opened: bool) -> PortResult<()> {
        self.with_conn(|conn| note_attested(conn, event_id, opened))
    }
}
