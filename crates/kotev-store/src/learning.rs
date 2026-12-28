//! What each release was weak in, for Submission Quality Learning (FR-108, ADR-0077). The rows stay on this PC.

use std::collections::BTreeMap;

use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use kotev_domain::ids::WorkpackId;
use kotev_domain::learning::{DepartmentQuality, SubmissionQuality};
use kotev_domain::org::Department;
use kotev_domain::time::UtcMillis;
use rusqlite::params;

use crate::{Store, db};

const fn corrupt(field: &'static str) -> PortError {
    PortError::new(PortErrorKind::Corrupt, field)
}

impl Store {
    /// Keeps the record of a tender's last release. The same record again writes nothing, so every tick may call it.
    pub fn keep_submission_quality(&self, quality: &SubmissionQuality) -> PortResult<()> {
        let departments = serde_json::to_string(&quality.departments).map_err(|_| corrupt("submission_quality"))?;
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO submission_quality (tender_id, round, released_at, departments) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (tender_id) DO UPDATE SET
                    round = excluded.round, released_at = excluded.released_at, departments = excluded.departments
                 WHERE (round, released_at, departments) IS NOT (excluded.round, excluded.released_at, excluded.departments)",
                params![quality.tender_id.to_string(), quality.round, quality.released_at.get(), departments],
            )
            .map(drop)
            .map_err(db("keep the quality of a submission"))
        })
    }

    /// Takes the record back for a tender that turned out to have no release.
    pub fn remove_submission_quality(&self, tender_id: WorkpackId) -> PortResult<()> {
        self.with_conn(|conn| {
            conn.execute("DELETE FROM submission_quality WHERE tender_id = ?1", [tender_id.to_string()])
                .map(drop)
                .map_err(db("remove the quality of a submission"))
        })
    }

    pub fn submission_qualities(&self) -> PortResult<Vec<SubmissionQuality>> {
        let rows: Vec<(String, u32, i64, String)> = self.with_read_conn(|conn| {
            let mut stmt = conn
                .prepare_cached("SELECT tender_id, round, released_at, departments FROM submission_quality")
                .map_err(db("read the quality of submissions"))?;
            stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))
                .and_then(Iterator::collect)
                .map_err(db("read the quality of submissions"))
        })?;
        rows.into_iter()
            .map(|(tender_id, round, released_at, departments)| {
                let departments: BTreeMap<Department, DepartmentQuality> =
                    serde_json::from_str(&departments).map_err(|_| corrupt("submission_quality departments"))?;
                Ok(SubmissionQuality {
                    tender_id: tender_id.parse().map_err(|_| corrupt("submission_quality tender_id"))?,
                    round,
                    released_at: UtcMillis::new(released_at).map_err(|_| corrupt("submission_quality released_at"))?,
                    departments,
                })
            })
            .collect()
    }
}
