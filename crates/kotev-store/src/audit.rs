//! The hash-chained audit log (C-14). Records are sealed here with the injected digest, and
//! trigger T-02 refuses any insert that does not extend the chain.

use kotev_app::ports::{AuditLog, Digest, PortResult};
use kotev_domain::DomainError;
use kotev_domain::audit::{AuditEntry, AuditRecord, seal};
use kotev_domain::tender::{NonEmptyText, Sha256Hex};
use kotev_domain::time::UtcMillis;
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior};

use crate::{Store, db};

const COLUMNS: &str = "seq, ts, actor_key_id, event_type, object_id, payload_hash, prev_hash, hash";

/// Seals `entry` after the current last record and appends it, inside the caller's transaction.
pub(crate) fn append(conn: &Connection, digest: &dyn Digest, entry: AuditEntry) -> PortResult<AuditRecord> {
    let last = conn
        .query_row(&format!("SELECT {COLUMNS} FROM audit_event ORDER BY seq DESC LIMIT 1"), [], record)
        .optional()
        .map_err(db("read the last audit record"))?;
    let sealed = seal(last.as_ref(), entry, |bytes| digest.sha256(bytes));
    let seq = i64::try_from(sealed.seq).map_err(|_| crate::encoding_error())?;
    conn.execute(
        &format!("INSERT INTO audit_event ({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)"),
        rusqlite::params![
            seq,
            sealed.entry.ts.get(),
            sealed.entry.actor_key_id.to_string(),
            sealed.entry.event_type.as_str(),
            sealed.entry.object_id,
            sealed.entry.payload_hash.as_str(),
            sealed.prev_hash.as_ref().map(Sha256Hex::as_str),
            sealed.hash.as_str(),
        ],
    )
    .map_err(db("append an audit record"))?;
    Ok(sealed)
}

/// Reads one record. Stored text that no longer parses surfaces as `Corrupt`, never as a
/// record with a different meaning.
fn record(row: &Row<'_>) -> rusqlite::Result<AuditRecord> {
    let bad =
        |index: usize| move |e: DomainError| rusqlite::Error::FromSqlConversionFailure(index, Type::Text, Box::new(e));
    let hash = |index: usize| Sha256Hex::parse(&row.get::<_, String>(index)?).map_err(bad(index));
    let seq: i64 = row.get(0)?;
    Ok(AuditRecord {
        seq: u64::try_from(seq).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(0, seq))?,
        entry: AuditEntry {
            ts: UtcMillis::new(row.get(1)?).map_err(bad(1))?,
            actor_key_id: row.get::<_, String>(2)?.parse().map_err(bad(2))?,
            event_type: NonEmptyText::new(&row.get::<_, String>(3)?).map_err(bad(3))?,
            object_id: row.get(4)?,
            payload_hash: hash(5)?,
        },
        prev_hash: row.get::<_, Option<String>>(6)?.map(|hex| Sha256Hex::parse(&hex)).transpose().map_err(bad(6))?,
        hash: hash(7)?,
    })
}

impl AuditLog for Store {
    fn append(&self, entry: AuditEntry) -> PortResult<AuditRecord> {
        self.with_conn(|conn| {
            let tx =
                conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(db("begin an audit append"))?;
            let record = append(&tx, self.digest.as_ref(), entry)?;
            tx.commit().map_err(db("commit an audit append"))?;
            Ok(record)
        })
    }

    fn records(&self) -> PortResult<Vec<AuditRecord>> {
        self.with_conn(|conn| {
            let mut stmt = conn
                .prepare_cached(&format!("SELECT {COLUMNS} FROM audit_event ORDER BY seq"))
                .map_err(db("read the audit log"))?;
            let records = stmt.query_map([], record).map_err(db("read the audit log"))?;
            records.collect::<Result<_, _>>().map_err(db("read an audit record"))
        })
    }
}
