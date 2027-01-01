//! The passages that a Bid Manager offers to the Authority, as the PC of either keeps them (FR-110, ADR-0078).

use std::collections::BTreeSet;

use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use kotev_domain::audit::AuditEntry;
use kotev_domain::ids::{DeviceId, KeyId, ReqId, Uuid7, WorkpackId};
use kotev_domain::tender::{NonEmptyText, PageNo, Sha256Hex};
use kotev_domain::time::{PlainDate, UtcMillis};
use rusqlite::{Connection, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use crate::{Store, audit, db};

/// One passage from a file of the Bid Manager's PC, for one requirement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    pub offer_id: Uuid7,
    pub req_id: ReqId,
    /// The content of the file, by which the PC that offers it finds the file again.
    pub content: Sha256Hex,
    /// The name of the file, without its folder.
    pub title: NonEmptyText,
    pub passage: NonEmptyText,
    pub page: Option<PageNo>,
    pub doc_date: Option<PlainDate>,
    /// None while nobody has entered a name.
    pub names: Option<NameSearch>,
    /// Why it fits, in the words of the Bid Manager.
    pub note: Option<NonEmptyText>,
    pub offered_at: UtcMillis,
    /// Its file is held back since it was offered, so it stays on the PC that offers it (ADR-0092).
    #[serde(default)]
    pub is_held: bool,
    /// Taken back. It stays on the PC that offered it, because the Authority can have accepted a text from it before, and
    /// has to know when its file is held back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_withdrawn: bool,
    /// The other clients that the passage names, as the Bid Manager was told when they allowed it. The Authority's PC
    /// can know of another one.
    #[serde(default)]
    pub told_clients: BTreeSet<String>,
}

/// The search of a document for the names of the organisation. It answers for these names only: once the Authority
/// corrects them, nobody knows until the document is searched again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NameSearch {
    /// Who signed the names, and their number.
    pub signer: DeviceId,
    pub serial: u32,
    pub is_named: bool,
}

/// Everything that one PC offers for one tender.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfferList {
    pub tender_id: WorkpackId,
    pub device_id: DeviceId,
    pub offered_by: KeyId,
    /// Grows with each change, so an older list that somebody put back is told from the latest.
    pub written_at: UtcMillis,
    /// The PC of the Authority that it was written for into the shared folder. None until it is there.
    pub sent_to: Option<DeviceId>,
    pub offers: Vec<Offer>,
    /// The offers that the Authority gets no word of, because their file is held back since, or was when they were taken
    /// back. A text that was accepted from one of them is held back too. Empty on the PC that offers them, where `offers`
    /// has them all.
    pub held: BTreeSet<Uuid7>,
}

const fn corrupt() -> PortError {
    PortError::new(PortErrorKind::Corrupt, "offered passages")
}

/// Says whether the list was kept.
fn keep(conn: &Connection, list: &OfferList) -> PortResult<bool> {
    let offers = serde_json::to_string(&list.offers).map_err(|_| corrupt())?;
    let held = serde_json::to_string(&list.held).map_err(|_| corrupt())?;
    conn.execute(
        "INSERT INTO offered_passages (tender_id, device_id, offered_by, written_at, offers, sent_to, held)
         SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7 WHERE NOT EXISTS (SELECT 1 FROM shredded_work_pack WHERE workpack_id = ?1)
         ON CONFLICT (tender_id, device_id) DO UPDATE SET
            offered_by = excluded.offered_by, written_at = excluded.written_at, offers = excluded.offers,
            sent_to = excluded.sent_to, held = excluded.held
         WHERE excluded.written_at > written_at",
        params![
            list.tender_id.to_string(),
            list.device_id.to_string(),
            list.offered_by.to_string(),
            list.written_at.get(),
            offers,
            list.sent_to.map(|device| device.to_string()),
            held,
        ],
    )
    .map(|kept| kept == 1)
    .map_err(db("keep offered passages"))
}

impl Store {
    /// Keeps a list in place of the one from before. An older one changes nothing, and a deleted tender keeps nothing.
    pub fn keep_offers(&self, list: &OfferList) -> PortResult<()> {
        self.with_conn(|conn| keep(conn, list).map(drop))
    }

    /// The same for a change that the person at this PC made, together with its audit entry or not at all. False when the
    /// tender was deleted meanwhile.
    pub fn change_offers(&self, list: &OfferList, change: AuditEntry) -> PortResult<bool> {
        self.with_conn(|conn| {
            let begun = conn.transaction_with_behavior(TransactionBehavior::Immediate);
            let tx = begun.map_err(db("begin a change of offered passages"))?;
            if !keep(&tx, list)? {
                return Ok(false);
            }
            audit::append(&tx, self.digest.as_ref(), change)?;
            tx.commit().map_err(db("commit a change of offered passages"))?;
            Ok(true)
        })
    }

    /// The list that was written at this time is in the shared folder, for this PC of the Authority.
    pub fn offers_were_sent(&self, list: &OfferList, sent_to: DeviceId) -> PortResult<()> {
        self.with_conn(|conn| {
            conn.prepare_cached(
                "UPDATE offered_passages SET sent_to = ?4 WHERE tender_id = ?1 AND device_id = ?2 AND written_at = ?3",
            )
            .and_then(|mut stmt| {
                stmt.execute(params![
                    list.tender_id.to_string(),
                    list.device_id.to_string(),
                    list.written_at.get(),
                    sent_to.to_string(),
                ])
            })
            .map(drop)
            .map_err(db("note that offered passages were sent"))
        })
    }

    pub fn offers_for_tender(&self, tender_id: WorkpackId) -> PortResult<Vec<OfferList>> {
        let rows: Vec<(String, String, i64, String, Option<String>, String)> = self.with_read_conn(|conn| {
            let mut stmt = conn
                .prepare_cached(
                    "SELECT device_id, offered_by, written_at, offers, sent_to, held FROM offered_passages
                     WHERE tender_id = ?1 ORDER BY device_id",
                )
                .map_err(db("read offered passages"))?;
            stmt.query_map([tender_id.to_string()], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?))
            })
            .and_then(Iterator::collect)
            .map_err(db("read offered passages"))
        })?;
        rows.into_iter()
            .map(|(device_id, offered_by, written_at, offers, sent_to, held)| {
                Ok(OfferList {
                    tender_id,
                    device_id: device_id.parse().map_err(|_| corrupt())?,
                    offered_by: offered_by.parse().map_err(|_| corrupt())?,
                    written_at: UtcMillis::new(written_at).map_err(|_| corrupt())?,
                    sent_to: sent_to.map(|device| device.parse()).transpose().map_err(|_| corrupt())?,
                    offers: serde_json::from_str(&offers).map_err(|_| corrupt())?,
                    held: serde_json::from_str(&held).map_err(|_| corrupt())?,
                })
            })
            .collect()
    }

    /// The files on this PC that have this content.
    pub fn files_with(&self, content: &Sha256Hex) -> PortResult<BTreeSet<Uuid7>> {
        let ids: Vec<String> = self.with_read_conn(|conn| {
            let mut stmt = conn
                .prepare_cached("SELECT file_id FROM source_file WHERE sha256 = ?1")
                .map_err(db("find a file by its content"))?;
            stmt.query_map([content.as_str()], |row| row.get(0))
                .and_then(Iterator::collect)
                .map_err(db("find a file by its content"))
        })?;
        ids.iter().map(|id| id.parse().map_err(|_| corrupt())).collect()
    }

    /// Returns local filesystem paths of indexed files matching this SHA-256 content hash.
    pub fn file_paths_with_hash(&self, content: &Sha256Hex) -> PortResult<Vec<String>> {
        self.with_read_conn(|conn| {
            let mut stmt = conn
                .prepare_cached("SELECT path FROM source_file WHERE sha256 = ?1 ORDER BY file_id")
                .map_err(db("find file paths by content hash"))?;
            stmt.query_map([content.as_str()], |row| row.get(0))
                .and_then(Iterator::collect)
                .map_err(db("find file paths by content hash"))
        })
    }

    /// The passages of the files on this PC that have this content, each with its whole text.
    pub fn passages_of(&self, content: &Sha256Hex) -> PortResult<Vec<crate::IndexedChunk>> {
        let rowids: Vec<i64> = self.with_read_conn(|conn| {
            let mut stmt = conn
                .prepare_cached(
                    "SELECT c.chunk_rowid FROM chunk c JOIN source_file f ON f.file_id = c.file_id WHERE f.sha256 = ?1",
                )
                .map_err(db("list the passages of a file"))?;
            stmt.query_map([content.as_str()], |row| row.get(0))
                .and_then(Iterator::collect)
                .map_err(db("list the passages of a file"))
        })?;
        Ok(self.load_chunks(&rowids)?.into_values().collect())
    }
}
