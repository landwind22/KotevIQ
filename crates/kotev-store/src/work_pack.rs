//! `WorkPackStore`: the event log, the outbox and the commit that writes them with the read
//! models and the audit entries in one transaction. A commit whose fold is shredded also
//! purges the Work Pack ([`crate::shred`]).

use kotev_app::ports::{Commit, PortError, PortErrorKind, PortResult, Tombstone, WorkPackStore};
use kotev_domain::event::RecordedEvent;
use kotev_domain::ids::{EventId, WorkpackId};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};

use crate::keys::{self, SHREDDED};
use crate::{Store, audit, db, encoding_error, project, shred};

impl WorkPackStore for Store {
    fn events(&self, workpack_id: WorkpackId) -> PortResult<Vec<RecordedEvent>> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare_cached("SELECT event FROM sync_event WHERE workpack_id = ?1 ORDER BY seq")
            .map_err(db("read events"))?;
        let rows =
            stmt.query_map([workpack_id.to_string()], |row| row.get::<_, String>(0)).map_err(db("read events"))?;
        rows.map(|json| parse_event(&json.map_err(db("read an event"))?)).collect()
    }

    fn commit(&self, commit: Commit<'_>) -> PortResult<()> {
        let mut conn = self.conn()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(db("begin a commit"))?;
        // The projection writes parents and children in whatever order the triggers need; the
        // foreign keys are checked once, at COMMIT.
        tx.pragma_update(None, "defer_foreign_keys", true).map_err(db("defer foreign keys"))?;
        if !commit.new_events.is_empty() && shred::tombstone(&tx, commit.workpack_id)?.is_some() {
            return Err(SHREDDED);
        }
        for event in commit.new_events {
            if event.meta.workpack_id != commit.workpack_id {
                return Err(PortError::new(PortErrorKind::Invalid, "an event belongs to another Work Pack"));
            }
            if append_event(&tx, event)? && commit.upload {
                tx.execute("INSERT INTO outbox (event_id) VALUES (?1)", [event.meta.event_id.to_string()])
                    .map_err(db("add an outbox row"))?;
            }
        }
        project::write(&tx, commit.workpack_id, &commit.fold.state, commit.readiness)?;
        for entry in commit.audit {
            audit::append(&tx, self.digest.as_ref(), entry.clone())?;
        }
        let tombstone = commit
            .fold
            .state
            .tender
            .as_ref()
            .and_then(|tender| Some(Tombstone { tender_id: tender.tender_id, shredded_at: tender.shredded_at? }));
        let purged = match tombstone {
            Some(tombstone) => shred::purge(&tx, commit.workpack_id, tombstone)?,
            None => false,
        };
        tx.commit().map_err(db("commit"))?;
        // The log still holds the purged pages as they were before this commit.
        if purged { keys::empty_the_log(&conn) } else { Ok(()) }
    }

    fn shredded(&self, workpack_id: WorkpackId) -> PortResult<Option<Tombstone>> {
        shred::tombstone(&*self.conn()?, workpack_id)
    }

    fn outbox(&self, limit: usize) -> PortResult<Vec<RecordedEvent>> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare_cached(
                "SELECT e.event FROM outbox o JOIN sync_event e ON e.event_id = o.event_id ORDER BY o.seq LIMIT ?1",
            )
            .map_err(db("read the outbox"))?;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = stmt.query_map([limit], |row| row.get::<_, String>(0)).map_err(db("read the outbox"))?;
        rows.map(|json| parse_event(&json.map_err(db("read an outbox event"))?)).collect()
    }

    fn mark_uploaded(&self, event_id: EventId) -> PortResult<()> {
        let conn = self.conn()?;
        conn.execute("DELETE FROM outbox WHERE event_id = ?1", [event_id.to_string()])
            .map_err(db("mark an event uploaded"))?;
        Ok(())
    }
}

/// Stores an event unless its ID is already held. Returns whether it was new.
fn append_event(conn: &Connection, event: &RecordedEvent) -> PortResult<bool> {
    let event_id = event.meta.event_id.to_string();
    let workpack_id = event.meta.workpack_id.to_string();
    let json = serde_json::to_string(event).map_err(|_| encoding_error())?;
    let added = conn
        .execute(
            "INSERT INTO sync_event (event_id, workpack_id, device_id, hlc, event_type, event)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT (event_id) DO NOTHING",
            rusqlite::params![
                event_id,
                workpack_id,
                event.meta.device_id.to_string(),
                event.meta.hlc.to_string(),
                event.payload.body.type_name(),
                json,
            ],
        )
        .map_err(db("append an event"))?;
    if added == 1 {
        return Ok(true);
    }
    let held_for: Option<String> = conn
        .query_row("SELECT workpack_id FROM sync_event WHERE event_id = ?1", [&event_id], |row| row.get(0))
        .optional()
        .map_err(db("read a held event"))?;
    if held_for.as_deref() == Some(workpack_id.as_str()) {
        Ok(false)
    } else {
        Err(PortError::new(PortErrorKind::Conflict, "an event ID is already held for another Work Pack"))
    }
}

fn parse_event(json: &str) -> PortResult<RecordedEvent> {
    serde_json::from_str(json).map_err(|_| PortError::new(PortErrorKind::Corrupt, "a stored event does not parse"))
}
