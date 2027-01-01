//! `WorkPackStore`: the event log, the outbox and the commit that writes them with the read
//! models and the audit entries in one transaction. A commit whose fold carries a `Shredded`
//! proof also purges the Work Pack ([`crate::shred`]). Only the fold makes one.

use std::collections::{BTreeMap, BTreeSet};

use kotev_app::ports::{Commit, PortError, PortErrorKind, PortResult, SavedScore, Tombstone, WorkPackStore};
use kotev_domain::event::RecordedEvent;
use kotev_domain::ids::{DeviceId, EventId, WorkpackId};
use kotev_domain::readiness::READINESS_MODEL;
use kotev_domain::time::UtcMillis;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};

use crate::keys::SHREDDED;
use crate::{Store, archive, audit, db, encoding_error, project, shred};

impl WorkPackStore for Store {
    fn events(&self, workpack_id: WorkpackId) -> PortResult<Vec<RecordedEvent>> {
        self.with_conn(|conn| {
            let mut stmt = conn
                .prepare_cached("SELECT event FROM sync_event WHERE workpack_id = ?1 ORDER BY seq")
                .map_err(db("read events"))?;
            let rows =
                stmt.query_map([workpack_id.to_string()], |row| row.get::<_, String>(0)).map_err(db("read events"))?;
            rows.map(|json| parse_event(&json.map_err(db("read an event"))?)).collect()
        })
    }

    fn commit(&self, commit: Commit<'_>) -> PortResult<()> {
        self.with_conn(|conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(db("begin a commit"))?;
            tx.pragma_update(None, "defer_foreign_keys", true).map_err(db("defer foreign keys"))?;
            let writes_content = !commit.new_events.is_empty() || commit.pages.is_some();
            if writes_content && shred::tombstone(&tx, commit.workpack_id)?.is_some() {
                return Err(SHREDDED);
            }
            for event in commit.new_events {
                if event.meta.workpack_id != commit.workpack_id {
                    return Err(PortError::new(PortErrorKind::Invalid, "an event belongs to another Work Pack"));
                }
                if append_event(&tx, event, commit.held_at)? && commit.upload {
                    tx.execute(
                        "INSERT INTO outbox (workpack_id, event_id) VALUES (?1, ?2)",
                        [event.meta.workpack_id.to_string(), event.meta.event_id.to_string()],
                    )
                    .map_err(db("add an outbox row"))?;
                }
            }
            project::write(&tx, commit.workpack_id, &commit.fold.state, (commit.readiness, commit.change))?;
            if let Some(pages) = &commit.pages {
                archive::keep_pages(&tx, commit.workpack_id, pages)?;
                archive::keep_requirement_reviews(&tx, commit.workpack_id, pages.doc_id, pages.reviews)?;
                if let Some((local_path, doc_sha256)) = pages.source_path {
                    archive::keep_tender_source_path(&tx, commit.workpack_id, pages.doc_id, local_path, doc_sha256)?;
                }
                if let Some(run) = pages.ocr_run {
                    archive::insert_ocr_run(
                        &tx,
                        &archive::NewOcrRun {
                            run_id: run.run_id,
                            tender_id: Some(commit.workpack_id),
                            doc_id: Some(pages.doc_id),
                            source_file_id: None,
                            doc_sha256: run.doc_sha256.clone(),
                            engine: run.engine.clone(),
                            model_manifest_sha256: run.model_manifest_sha256.clone(),
                            languages: run.languages.clone(),
                            pages_total: run.pages_total,
                            pages_ocr: run.pages_ocr,
                            mean_confidence: run.mean_confidence,
                            min_confidence: run.min_confidence,
                            created_at: run.created_at,
                        },
                    )?;
                }
            }
            for entry in commit.audit {
                audit::append(&tx, self.digest.as_ref(), entry.clone())?;
            }
            let purged = match &commit.fold.shredded {
                Some(shredded) => shred::purge(&tx, commit.workpack_id, shredded)?,
                None => false,
            };
            tx.commit().map_err(db("commit"))?;
            if purged { self.empty_the_log_quiesced(conn) } else { Ok(()) }
        })
    }

    fn last_score(&self, workpack_id: WorkpackId) -> PortResult<Option<SavedScore>> {
        let last: Option<(u16, i64, u16, Option<u16>)> = self.with_conn(|conn| {
            conn.query_row(
                "SELECT model, computed_at, score_bp, others_bp FROM tender_readiness_snapshot
                 WHERE tender_id = ?1 ORDER BY snapshot_id DESC LIMIT 1",
                [workpack_id.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()
            .map_err(db("read the last saved score"))
        })?;
        let same_model = last.filter(|(model, ..)| *model == READINESS_MODEL);
        same_model
            .map(|(_, at, all_bp, others_bp)| {
                let at = UtcMillis::new(at).map_err(|_| encoding_error())?;
                Ok(SavedScore { at, all_bp, others_bp })
            })
            .transpose()
    }

    fn first_held(&self, workpack_id: WorkpackId) -> PortResult<BTreeMap<EventId, UtcMillis>> {
        self.with_conn(|conn| {
            let mut stmt = conn
                .prepare_cached(
                    "SELECT event_id, first_held_at FROM sync_event WHERE workpack_id = ?1 AND first_held_at IS NOT NULL",
                )
                .map_err(db("read when events were first held"))?;
            let rows = stmt
                .query_map([workpack_id.to_string()], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)))
                .map_err(db("read when events were first held"))?;
            rows.map(|row| {
                let (event_id, at) = row.map_err(db("read when an event was first held"))?;
                let corrupt = || PortError::new(PortErrorKind::Corrupt, "a stored first-held time does not parse");
                Ok((event_id.parse().map_err(|_| corrupt())?, UtcMillis::new(at).map_err(|_| corrupt())?))
            })
            .collect()
        })
    }

    fn event_ids(&self, workpack_id: WorkpackId) -> PortResult<BTreeSet<EventId>> {
        self.with_conn(|conn| {
            let mut stmt = conn
                .prepare_cached("SELECT event_id FROM sync_event WHERE workpack_id = ?1")
                .map_err(db("read the names held"))?;
            let rows = stmt
                .query_map([workpack_id.to_string()], |row| row.get::<_, String>(0))
                .map_err(db("read the names held"))?;
            rows.map(|id| {
                id.map_err(db("read a name held"))?
                    .parse()
                    .map_err(|_| PortError::new(PortErrorKind::Corrupt, "a stored event name does not parse"))
            })
            .collect()
        })
    }

    fn events_of_type(&self, workpack_id: WorkpackId, type_name: &str) -> PortResult<Vec<RecordedEvent>> {
        self.events_where(Indexed::Type, workpack_id, type_name)
    }

    fn events_of_device(&self, workpack_id: WorkpackId, device_id: DeviceId) -> PortResult<Vec<RecordedEvent>> {
        self.events_where(Indexed::Device, workpack_id, &device_id.to_string())
    }

    fn next_own_events(&self, workpack_id: WorkpackId, own_prev: EventId) -> PortResult<Vec<RecordedEvent>> {
        self.events_where(Indexed::OwnPrev, workpack_id, &own_prev.to_string())
    }

    fn held_since(&self, workpack_id: WorkpackId, since: UtcMillis) -> PortResult<Vec<(RecordedEvent, UtcMillis)>> {
        self.with_conn(|conn| {
            let mut stmt = conn
                .prepare_cached(
                    "SELECT event, first_held_at FROM sync_event WHERE workpack_id = ?1 AND first_held_at >= ?2 ORDER BY seq",
                )
                .map_err(db("read the events held since a time"))?;
            let rows = stmt
                .query_map(rusqlite::params![workpack_id.to_string(), since.get()], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
                })
                .map_err(db("read the events held since a time"))?;
            rows.map(|row| {
                let (json, at) = row.map_err(db("read an event held since a time"))?;
                let at = UtcMillis::new(at)
                    .map_err(|_| PortError::new(PortErrorKind::Corrupt, "a stored first-held time does not parse"))?;
                Ok((parse_event(&json)?, at))
            })
            .collect()
        })
    }

    fn shredded(&self, workpack_id: WorkpackId) -> PortResult<Option<Tombstone>> {
        self.with_conn(|conn| shred::tombstone(conn, workpack_id))
    }

    fn outbox(&self, limit: usize) -> PortResult<Vec<RecordedEvent>> {
        self.with_conn(|conn| {
            let mut stmt = conn
                .prepare_cached(
                    "SELECT e.event FROM outbox o JOIN sync_event e USING (workpack_id, event_id) ORDER BY o.seq LIMIT ?1",
                )
                .map_err(db("read the outbox"))?;
            let limit = i64::try_from(limit).unwrap_or(i64::MAX);
            let rows = stmt.query_map([limit], |row| row.get::<_, String>(0)).map_err(db("read the outbox"))?;
            rows.map(|json| parse_event(&json.map_err(db("read an outbox event"))?)).collect()
        })
    }

    fn mark_uploaded(&self, event_id: EventId) -> PortResult<()> {
        self.with_conn(|conn| {
            conn.execute("DELETE FROM outbox WHERE event_id = ?1", [event_id.to_string()])
                .map_err(db("mark an event uploaded"))?;
            Ok(())
        })
    }
}

/// What a narrow read of `sync_event` selects by. Each has an index (migration 0011), and its
/// expression must match that index's for `SQLite` to use it.
#[derive(Debug, Clone, Copy)]
enum Indexed {
    Type,
    Device,
    OwnPrev,
}

impl Indexed {
    const fn expression(self) -> &'static str {
        match self {
            Self::Type => "event_type",
            Self::Device => "device_id",
            Self::OwnPrev => "json_extract(event, '$.payload.own_prev')",
        }
    }
}

impl Store {
    /// How many events of this PC have not reached the Work Pack. Nobody else has them.
    pub fn unsent_events(&self) -> PortResult<u32> {
        self.with_read_conn(unsent_in)
    }

    fn events_where(&self, by: Indexed, workpack_id: WorkpackId, value: &str) -> PortResult<Vec<RecordedEvent>> {
        self.with_conn(|conn| {
            let sql = format!(
                "SELECT event FROM sync_event WHERE workpack_id = ?1 AND {} = ?2 ORDER BY seq",
                by.expression()
            );
            let mut stmt = conn.prepare_cached(&sql).map_err(db("read some events"))?;
            let rows = stmt
                .query_map([workpack_id.to_string(), value.to_owned()], |row| row.get::<_, String>(0))
                .map_err(db("read some events"))?;
            rows.map(|json| parse_event(&json.map_err(db("read an event"))?)).collect()
        })
    }
}

pub(crate) fn unsent_in(conn: &Connection) -> PortResult<u32> {
    conn.query_row("SELECT COUNT(*) FROM outbox", [], |row| row.get(0)).map_err(db("count the outbox"))
}

/// Stores an event unless its Work Pack holds it already. Returns whether it was new. An
/// event's name is the hash of its content, so a name held is this very event, except that
/// only one copy may carry the recovery key's attestation: the store then keeps that one.
fn append_event(conn: &Connection, event: &RecordedEvent, held_at: UtcMillis) -> PortResult<bool> {
    let json = serde_json::to_string(event).map_err(|_| encoding_error())?;
    let (event_id, workpack_id) = (event.meta.event_id.to_string(), event.meta.workpack_id.to_string());
    let added = conn
        .execute(
            "INSERT INTO sync_event (event_id, workpack_id, device_id, event_type, event, first_held_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT (workpack_id, event_id) DO NOTHING",
            rusqlite::params![
                event_id,
                workpack_id,
                event.meta.device_id.to_string(),
                event.payload.body.type_name(),
                json,
                held_at.get()
            ],
        )
        .map_err(db("append an event"))?;
    if added == 0 && event.attested() {
        conn.execute(
            "UPDATE sync_event SET event = ?3
             WHERE workpack_id = ?1 AND event_id = ?2 AND json_extract(event, '$.attestation') IS NULL",
            [workpack_id, event_id, json],
        )
        .map_err(db("take an attested copy"))?;
    }
    if event.attested() && event.is_the_kits_to_attest() {
        note_attested(conn, event.meta.event_id, true)?;
    }
    Ok(added == 1)
}

pub(crate) fn note_attested(conn: &Connection, event_id: EventId, opened: bool) -> PortResult<()> {
    conn.execute(
        "INSERT INTO attested_event (event_id, opened) VALUES (?1, ?2)
         ON CONFLICT (event_id) DO UPDATE SET opened = max(opened, excluded.opened)",
        (event_id.to_string(), opened),
    )
    .map_err(db("note an attested event"))
    .map(|_| ())
}

impl Store {
    /// The events that a recovery kit of the organisation attested, the newest first, also those of deleted tenders:
    /// the ones that this PC `opened`, or the others.
    pub fn attested_events(&self, opened: bool, limit: usize) -> PortResult<Vec<EventId>> {
        self.with_conn(|conn| {
            let failed = "list the attested events";
            let mut stmt = conn
                .prepare_cached("SELECT event_id FROM attested_event WHERE opened = ?1 ORDER BY seq DESC LIMIT ?2")
                .map_err(db(failed))?;
            let rows = stmt
                .query_map((opened, i64::try_from(limit).unwrap_or(i64::MAX)), |row| row.get::<_, String>(0))
                .map_err(db(failed))?;
            rows.map(|id| {
                let id = id.map_err(db(failed))?;
                id.parse().map_err(|_| PortError::new(PortErrorKind::Corrupt, "attested event row"))
            })
            .collect()
        })
    }
}

fn parse_event(json: &str) -> PortResult<RecordedEvent> {
    serde_json::from_str(json).map_err(|_| PortError::new(PortErrorKind::Corrupt, "a stored event does not parse"))
}
