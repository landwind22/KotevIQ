//! Local archive rows: tender page text and Proven Set handover.
//! None of these tables sync.

use std::collections::BTreeMap;

use kotev_app::ports::{PortError, PortErrorKind, PortResult, TenderPages};
use kotev_domain::ids::{DocId, KeyId, WorkpackId};
use kotev_domain::tender::PageNo;
use kotev_domain::time::UtcMillis;
use rusqlite::{Connection, OptionalExtension as _, params};

use crate::{Store, db};

/// One Proven Set entry a key holder keeps on this PC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvenSetItem {
    pub file_name: String,
    pub note: String,
}

/// A handover of one key holder's Proven Set into the organisation archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvenSetHandover {
    pub handover_id: String,
    pub from_key_id: KeyId,
    pub items: Vec<ProvenSetItem>,
    pub handed_at: UtcMillis,
}

/// Keeps the page texts of a tender document, inside the commit that adds the document.
pub(crate) fn keep_pages(conn: &Connection, tender_id: WorkpackId, document: &TenderPages<'_>) -> PortResult<()> {
    let (tender_id, doc_id) = (tender_id.to_string(), document.doc_id.to_string());
    let mut insert = conn
        .prepare_cached("INSERT INTO tender_page (tender_id, doc_id, page, text) VALUES (?1, ?2, ?3, ?4)")
        .map_err(db("save the tender pages"))?;
    for (page, text) in document.pages {
        insert.execute(params![tender_id, doc_id, page, text]).map_err(db("save a tender page"))?;
    }
    Ok(())
}

impl Store {
    /// Page text kept on this PC for layout checks, by file and page. Never synced, so a file that another PC read is not in
    /// it.
    pub fn tender_pages(&self, tender_id: WorkpackId) -> PortResult<BTreeMap<DocId, Vec<(PageNo, String)>>> {
        const CORRUPT: PortError =
            PortError::new(PortErrorKind::Corrupt, "a stored tender page names no page of a document");
        self.with_read_conn(|conn| {
            let read = || db("read tender pages");
            let mut stmt = conn
                .prepare_cached("SELECT doc_id, page, text FROM tender_page WHERE tender_id = ?1 ORDER BY doc_id, page")
                .map_err(read())?;
            let rows = stmt
                .query_map([tender_id.to_string()], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, u32>(1)?, row.get::<_, String>(2)?))
                })
                .map_err(read())?;
            let mut out: BTreeMap<DocId, Vec<(PageNo, String)>> = BTreeMap::new();
            for row in rows {
                let (doc_id, page, text) = row.map_err(read())?;
                let (doc_id, page) = (doc_id.parse().map_err(|_| CORRUPT)?, PageNo::new(page).ok_or(CORRUPT)?);
                out.entry(doc_id).or_default().push((page, text));
            }
            Ok(out)
        })
    }

    /// The text of one page, on the PC that read its file.
    pub fn tender_page(&self, doc_id: DocId, page: PageNo) -> PortResult<Option<String>> {
        self.with_read_conn(|conn| {
            conn.query_row(
                "SELECT text FROM tender_page WHERE doc_id = ?1 AND page = ?2",
                params![doc_id.to_string(), page.get()],
                |row| row.get(0),
            )
            .optional()
            .map_err(db("read a tender page"))
        })
    }

    /// Saves one Proven Set item for `key_id`.
    pub fn save_proven_set_item(&self, key_id: KeyId, item: &ProvenSetItem) -> PortResult<()> {
        if item.file_name.contains('/') || item.file_name.contains('\\') {
            return Err(PortError::new(PortErrorKind::Invalid, "a Proven Set name is a file name"));
        }
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO proven_set_item (key_id, file_name, note) VALUES (?1, ?2, ?3)
                 ON CONFLICT (key_id, file_name) DO UPDATE SET note = excluded.note",
                params![key_id.to_string(), item.file_name, item.note],
            )
            .map_err(db("save a Proven Set item"))?;
            Ok(())
        })
    }

    /// The Proven Set this key holder keeps on this PC.
    pub fn proven_set_items(&self, key_id: KeyId) -> PortResult<Vec<ProvenSetItem>> {
        self.with_read_conn(|conn| {
            let mut stmt = conn
                .prepare_cached("SELECT file_name, note FROM proven_set_item WHERE key_id = ?1 ORDER BY file_name")
                .map_err(db("read the Proven Set"))?;
            let rows = stmt
                .query_map([key_id.to_string()], |row| Ok(ProvenSetItem { file_name: row.get(0)?, note: row.get(1)? }))
                .map_err(db("read the Proven Set"))?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row.map_err(db("read a Proven Set item"))?);
            }
            Ok(out)
        })
    }

    /// Writes a Proven Set handover into the organisation archive. One that the same holder already has
    /// there under this ID stays as it is.
    pub fn save_proven_set_handover(&self, handover: &ProvenSetHandover) -> PortResult<()> {
        let payload =
            serde_json::to_string(&handover.items.iter().map(|i| (&i.file_name, &i.note)).collect::<Vec<_>>())
                .map_err(|_| PortError::new(PortErrorKind::Corrupt, "handover json"))?;
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO proven_set_handover (handover_id, from_key_id, payload, handed_at)
                 VALUES (?1, ?2, ?3, ?4) ON CONFLICT (from_key_id, handover_id) DO NOTHING",
                params![handover.handover_id, handover.from_key_id.to_string(), payload, handover.handed_at.get()],
            )
            .map_err(db("save a Proven Set handover"))?;
            Ok(())
        })
    }

    /// Every Proven Set handover in the organisation archive on this PC, oldest first.
    pub fn proven_set_handovers(&self) -> PortResult<Vec<ProvenSetHandover>> {
        self.with_read_conn(|conn| {
            let mut stmt = conn
                .prepare_cached(
                    "SELECT handover_id, from_key_id, payload, handed_at FROM proven_set_handover ORDER BY handed_at, handover_id",
                )
                .map_err(db("read Proven Set handovers"))?;
            let rows = stmt
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, i64>(3)?,
                    ))
                })
                .map_err(db("read Proven Set handovers"))?;
            let mut out = Vec::new();
            for row in rows {
                let (handover_id, from_key, payload, handed_at) = row.map_err(db("read a handover"))?;
                out.push(parse_handover(handover_id, &from_key, &payload, handed_at)?);
            }
            Ok(out)
        })
    }
}

fn parse_handover(handover_id: String, from_key: &str, payload: &str, handed_at: i64) -> PortResult<ProvenSetHandover> {
    let pairs: Vec<(String, String)> =
        serde_json::from_str(payload).map_err(|_| PortError::new(PortErrorKind::Corrupt, "handover json"))?;
    let from_key_id = from_key.parse().map_err(|_| PortError::new(PortErrorKind::Corrupt, "handover key"))?;
    let handed_at = UtcMillis::new(handed_at).map_err(|_| PortError::new(PortErrorKind::Corrupt, "handover time"))?;
    Ok(ProvenSetHandover {
        handover_id,
        from_key_id,
        items: pairs.into_iter().map(|(file_name, note)| ProvenSetItem { file_name, note }).collect(),
        handed_at,
    })
}
