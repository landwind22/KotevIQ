//! A resumable job queue for long work (indexing, parsing, generation). Jobs live in the
//! store, so a job that was running when the app stopped runs again after the next start.

use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use rusqlite::{Connection, OptionalExtension};

use crate::{Store, db, encoding_error};

/// A job's identifier, local to this store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JobId(i64);

/// A job a worker has claimed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub id: JobId,
    pub kind: String,
    /// What the worker needs to start or resume, as its caller encoded it.
    pub payload: String,
    /// How many times the job has been claimed, this time included.
    pub attempts: u32,
    /// Units done and units in total, as last reported. A resumed job starts from here.
    pub progress: (u64, u64),
}

/// A job still marked running belongs to a run of the app that has ended.
pub(crate) fn requeue_interrupted(conn: &Connection) -> PortResult<()> {
    conn.execute("UPDATE job SET status = 'queued' WHERE status = 'running'", []).map_err(db("requeue jobs"))?;
    Ok(())
}

impl Store {
    /// Adds a job behind the others of its kind. `kind` names the worker that runs it.
    pub fn enqueue_job(&self, kind: &str, payload: &str) -> PortResult<JobId> {
        self.with_conn(|conn| {
            conn.execute("INSERT INTO job (kind, payload) VALUES (?1, ?2)", [kind, payload])
                .map_err(db("enqueue a job"))?;
            Ok(JobId(conn.last_insert_rowid()))
        })
    }

    /// Takes the oldest queued job of `kind`, if any, and marks it running.
    pub fn claim_job(&self, kind: &str) -> PortResult<Option<Job>> {
        self.with_conn(|conn| {
            let claimed = conn
                .query_row(
                    "UPDATE job SET status = 'running', attempts = attempts + 1
                     WHERE job_id = (SELECT job_id FROM job WHERE kind = ?1 AND status = 'queued' ORDER BY job_id LIMIT 1)
                     RETURNING job_id, kind, payload, attempts, progress_done, progress_total",
                    [kind],
                    |row| {
                        Ok((
                            row.get::<_, i64>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, i64>(3)?,
                            row.get::<_, i64>(4)?,
                            row.get::<_, i64>(5)?,
                        ))
                    },
                )
                .optional()
                .map_err(db("claim a job"))?;
            let Some((id, kind, payload, attempts, done, total)) = claimed else { return Ok(None) };
            let corrupt = |_| PortError::new(PortErrorKind::Corrupt, "a job counter is out of range");
            Ok(Some(Job {
                id: JobId(id),
                kind,
                payload,
                attempts: u32::try_from(attempts).map_err(corrupt)?,
                progress: (u64::try_from(done).map_err(corrupt)?, u64::try_from(total).map_err(corrupt)?),
            }))
        })
    }

    /// Records how far a running job has got, so a restart resumes from here.
    pub fn report_job_progress(&self, id: JobId, done: u64, total: u64) -> PortResult<()> {
        let done = i64::try_from(done).map_err(|_| encoding_error())?;
        let total = i64::try_from(total).map_err(|_| encoding_error())?;
        self.finish_step(
            "UPDATE job SET progress_done = ?2, progress_total = ?3 WHERE job_id = ?1 AND status = 'running'",
            rusqlite::params![id.0, done, total],
        )
    }

    /// Marks a running job done. A job that is not running gives `NotFound`.
    pub fn complete_job(&self, id: JobId) -> PortResult<()> {
        self.finish_step(
            "UPDATE job SET status = 'done', error = NULL WHERE job_id = ?1 AND status = 'running'",
            rusqlite::params![id.0],
        )
    }

    /// Marks a job failed. The reason is a fixed string, so it never carries content.
    pub fn fail_job(&self, id: JobId, reason: &'static str) -> PortResult<()> {
        self.finish_step(
            "UPDATE job SET status = 'failed', error = ?2 WHERE job_id = ?1 AND status = 'running'",
            rusqlite::params![id.0, reason],
        )
    }

    fn finish_step(&self, sql: &str, params: impl rusqlite::Params) -> PortResult<()> {
        self.with_conn(|conn| match conn.execute(sql, params).map_err(db("update a job"))? {
            0 => Err(PortError::new(PortErrorKind::NotFound, "no running job with this ID")),
            _ => Ok(()),
        })
    }
}
