//! The hash-chained audit log (C-14). Records are sealed here with the injected digest, and
//! trigger T-02 refuses any insert that does not extend the chain.

use kotev_app::ports::{AuditLog, Digest, PortError, PortErrorKind, PortResult};
use kotev_domain::DomainError;
use kotev_domain::audit::{AuditEntry, AuditRecord, chain_preimage, seal, verify_chain};
use kotev_domain::tender::{NonEmptyText, Sha256Hex};
use kotev_domain::time::UtcMillis;
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior};

use crate::{Store, db};

const COLUMNS: &str = "seq, ts, actor_key_id, event_type, object_id, payload_hash, prev_hash, hash";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuditVerification {
    pub total_records: u64,
    pub verified_delta: u64,
    pub from_checkpoint: bool,
}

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
        self.with_read_conn(|conn| {
            let mut stmt = conn
                .prepare_cached(&format!("SELECT {COLUMNS} FROM audit_event ORDER BY seq"))
                .map_err(db("read the audit log"))?;
            let records = stmt.query_map([], record).map_err(db("read the audit log"))?;
            records.collect::<Result<_, _>>().map_err(db("read an audit record"))
        })
    }
}

impl Store {
    /// Verifies the local hash-chained audit log incrementally (`O(Δ)`) from the persisted
    /// `audit_checkpoint` anchor. Falls back to full verification if the anchor is absent or no
    /// longer matches the stored record at `verified_seq`.
    pub fn verify_audit_chain_incremental(&self, now: UtcMillis) -> PortResult<AuditVerification> {
        let digest = self.digest.as_ref();
        let checkpoint = self.with_read_conn(|conn| {
            let row: Option<(i64, String)> = conn
                .query_row("SELECT verified_seq, verified_hash FROM audit_checkpoint WHERE singleton = 1", [], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })
                .optional()
                .map_err(db("read audit checkpoint"))?;
            let Some((seq_i64, hash_str)) = row else {
                return Ok(None);
            };
            let (Ok(seq), Ok(anchor_hash)) = (u64::try_from(seq_i64), Sha256Hex::parse(&hash_str)) else {
                return Ok(None);
            };
            let live_anchor = conn
                .query_row(&format!("SELECT {COLUMNS} FROM audit_event WHERE seq = ?1"), [seq_i64], record)
                .optional()
                .map_err(db("check audit checkpoint anchor"))?;
            let anchor_ok = live_anchor.is_some_and(|rec| {
                rec.hash == anchor_hash
                    && rec.hash == digest.sha256(&chain_preimage(rec.seq, rec.prev_hash.as_ref(), &rec.entry))
            });
            if anchor_ok { Ok(Some((seq, anchor_hash))) } else { Ok(None) }
        })?;

        let (verification, new_tip) = if let Some((anchor_seq, anchor_hash)) = checkpoint {
            let delta = self.with_read_conn(|conn| {
                let anchor_i64 = i64::try_from(anchor_seq).map_err(|_| crate::encoding_error())?;
                let mut stmt = conn
                    .prepare_cached(&format!("SELECT {COLUMNS} FROM audit_event WHERE seq > ?1 ORDER BY seq"))
                    .map_err(db("read audit delta"))?;
                let rows = stmt.query_map([anchor_i64], record).map_err(db("read audit delta"))?;
                rows.collect::<Result<Vec<_>, _>>().map_err(db("read an audit delta record"))
            })?;
            let mut prev_seq = anchor_seq;
            let mut prev_hash = anchor_hash;
            for rec in &delta {
                let expected_seq = prev_seq.saturating_add(1);
                let linked = rec.seq == expected_seq && rec.prev_hash.as_ref() == Some(&prev_hash);
                let intact = rec.hash == digest.sha256(&chain_preimage(rec.seq, rec.prev_hash.as_ref(), &rec.entry));
                if !(linked && intact) {
                    return Err(PortError::new(PortErrorKind::Corrupt, "audit chain broken"));
                }
                prev_seq = rec.seq;
                prev_hash = rec.hash.clone();
            }
            let verified_delta = u64::try_from(delta.len()).unwrap_or(u64::MAX);
            let tip = (verified_delta > 0).then_some((prev_seq, prev_hash));
            (AuditVerification { total_records: prev_seq, verified_delta, from_checkpoint: true }, tip)
        } else {
            let all = <Self as AuditLog>::records(self)?;
            verify_chain(&all, |bytes| digest.sha256(bytes))
                .map_err(|_| PortError::new(PortErrorKind::Corrupt, "audit chain broken"))?;
            let total = u64::try_from(all.len()).unwrap_or(u64::MAX);
            let tip = all.last().map(|r| (r.seq, r.hash.clone()));
            (AuditVerification { total_records: total, verified_delta: total, from_checkpoint: false }, tip)
        };

        if let Some((tip_seq, tip_hash)) = new_tip {
            let tip_i64 = i64::try_from(tip_seq).map_err(|_| crate::encoding_error())?;
            self.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO audit_checkpoint (singleton, verified_seq, verified_hash, verified_at)
                     VALUES (1, ?1, ?2, ?3)
                     ON CONFLICT (singleton) DO UPDATE SET
                        verified_seq = excluded.verified_seq,
                        verified_hash = excluded.verified_hash,
                        verified_at = excluded.verified_at
                     WHERE excluded.verified_seq >= audit_checkpoint.verified_seq",
                    rusqlite::params![tip_i64, tip_hash.as_str(), now.get()],
                )
                .map_err(db("save audit checkpoint"))?;
                Ok(())
            })?;
        }
        Ok(verification)
    }
}
