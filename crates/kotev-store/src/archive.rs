//! Local archive rows: tender page text and Proven Set handover.
//! None of these tables sync.

use std::collections::BTreeMap;

use kotev_app::ports::{PageKind, PortError, PortErrorKind, PortResult, StoredRequirementReview, TenderPages};
use kotev_domain::ids::{DocId, KeyId, ReqId, Uuid7, WorkpackId};
use kotev_domain::tender::{PageNo, Sha256Hex};
use kotev_domain::time::UtcMillis;
use rusqlite::{Connection, OptionalExtension as _, params};

use crate::{Store, db, shred};

/// Stored local provenance for one tender page. Never syncs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TenderPageProvenance {
    pub page: PageNo,
    pub text: String,
    pub ocr_used: bool,
    pub ocr_confidence: Option<u8>,
    pub page_kind: PageKind,
    pub blocks_json: Option<String>,
}

/// One local OCR/parsing provenance ledger row (zero file paths or document text).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewOcrRun {
    pub run_id: Uuid7,
    pub tender_id: Option<WorkpackId>,
    pub doc_id: Option<DocId>,
    pub source_file_id: Option<Uuid7>,
    pub doc_sha256: Sha256Hex,
    pub engine: String,
    pub model_manifest_sha256: Option<Sha256Hex>,
    pub languages: Vec<String>,
    pub pages_total: u32,
    pub pages_ocr: u32,
    pub mean_confidence: Option<u8>,
    pub min_confidence: Option<u8>,
    pub created_at: UtcMillis,
}

/// Persisted local OCR ledger row read back from `ocr_run` (never synced).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredOcrRun {
    pub run_id: Uuid7,
    pub tender_id: Option<WorkpackId>,
    pub doc_id: Option<DocId>,
    pub source_file_id: Option<Uuid7>,
    pub doc_sha256: Sha256Hex,
    pub engine: String,
    pub model_manifest_sha256: Option<Sha256Hex>,
    pub languages: Vec<String>,
    pub pages_total: u32,
    pub pages_ocr: u32,
    pub mean_confidence: Option<u8>,
    pub min_confidence: Option<u8>,
    pub created_at: UtcMillis,
}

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

/// Keeps the page texts and local OCR provenance of a tender document inside the commit that adds it.
pub(crate) fn keep_pages(conn: &Connection, tender_id: WorkpackId, document: &TenderPages<'_>) -> PortResult<()> {
    let (tender_id, doc_id) = (tender_id.to_string(), document.doc_id.to_string());
    let mut insert = conn
        .prepare_cached(
            "INSERT INTO tender_page (tender_id, doc_id, page, text, ocr_used, ocr_confidence, page_kind, blocks_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )
        .map_err(db("save the tender pages"))?;
    for page in document.pages {
        insert
            .execute(params![
                tender_id,
                doc_id,
                page.number,
                page.text,
                page.ocr_used,
                page.ocr_confidence,
                page.page_kind.as_str(),
                page.blocks_json,
            ])
            .map_err(db("save a tender page"))?;
    }
    Ok(())
}

/// Keeps local requirement review reasons and critical fields for one document inside the commit that adds it.
pub(crate) fn keep_requirement_reviews(
    conn: &Connection,
    tender_id: WorkpackId,
    doc_id: DocId,
    reviews: &[StoredRequirementReview],
) -> PortResult<()> {
    if reviews.is_empty() {
        return Ok(());
    }
    let (tender_id, doc_id) = (tender_id.to_string(), doc_id.to_string());
    let mut insert = conn
        .prepare_cached(
            "INSERT INTO requirement_review (tender_id, doc_id, req_id, reasons_json, critical_fields_json)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (tender_id, req_id) DO UPDATE SET
                 doc_id = excluded.doc_id,
                 reasons_json = excluded.reasons_json,
                 critical_fields_json = excluded.critical_fields_json",
        )
        .map_err(db("save requirement reviews"))?;
    for review in reviews {
        let reasons_json = serde_json::to_string(&review.reasons)
            .map_err(|_| PortError::new(PortErrorKind::Invalid, "reasons json"))?;
        insert
            .execute(params![tender_id, doc_id, review.req_id.to_string(), reasons_json, review.critical_fields_json])
            .map_err(db("save a requirement review"))?;
    }
    Ok(())
}

/// Keeps the local filesystem path and content digest of an ingested tender document. Never syncs or crosses IPC.
pub(crate) fn keep_tender_source_path(
    conn: &Connection,
    tender_id: WorkpackId,
    doc_id: DocId,
    local_path: &str,
    doc_sha256: &Sha256Hex,
) -> PortResult<()> {
    conn.execute(
        "INSERT INTO tender_source_path (tender_id, doc_id, local_path, doc_sha256)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (tender_id, doc_id) DO UPDATE SET
             local_path = excluded.local_path,
             doc_sha256 = excluded.doc_sha256",
        params![tender_id.to_string(), doc_id.to_string(), local_path, doc_sha256.as_str()],
    )
    .map_err(db("save tender source path"))?;
    Ok(())
}

pub(crate) fn insert_ocr_run(conn: &Connection, run: &NewOcrRun) -> PortResult<()> {
    let languages_json =
        serde_json::to_string(&run.languages).map_err(|_| PortError::new(PortErrorKind::Invalid, "languages json"))?;
    conn.execute(
        "INSERT INTO ocr_run (
            run_id, tender_id, doc_id, source_file_id, doc_sha256, engine, model_manifest_sha256,
            languages_json, pages_total, pages_ocr, mean_confidence, min_confidence, created_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            run.run_id.to_string(),
            run.tender_id.map(|id| id.to_string()),
            run.doc_id.map(|id| id.to_string()),
            run.source_file_id.map(|id| id.to_string()),
            run.doc_sha256.as_str(),
            run.engine,
            run.model_manifest_sha256.as_ref().map(Sha256Hex::as_str),
            languages_json,
            run.pages_total,
            run.pages_ocr,
            run.mean_confidence,
            run.min_confidence,
            run.created_at.get(),
        ],
    )
    .map_err(db("record an OCR run"))?;
    Ok(())
}

struct RawPageProvenance {
    text: String,
    ocr_used: bool,
    ocr_confidence: Option<u8>,
    page_kind: String,
    blocks_json: Option<String>,
}

struct RawOcrRun {
    run_id: String,
    tender_id: Option<String>,
    doc_id: Option<String>,
    source_file_id: Option<String>,
    doc_sha256: String,
    engine: String,
    model_manifest_sha256: Option<String>,
    languages_json: String,
    pages_total: u32,
    pages_ocr: u32,
    mean_confidence: Option<u8>,
    min_confidence: Option<u8>,
    created_at: i64,
}

fn read_ocr_run(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawOcrRun> {
    Ok(RawOcrRun {
        run_id: row.get(0)?,
        tender_id: row.get(1)?,
        doc_id: row.get(2)?,
        source_file_id: row.get(3)?,
        doc_sha256: row.get(4)?,
        engine: row.get(5)?,
        model_manifest_sha256: row.get(6)?,
        languages_json: row.get(7)?,
        pages_total: row.get(8)?,
        pages_ocr: row.get(9)?,
        mean_confidence: row.get(10)?,
        min_confidence: row.get(11)?,
        created_at: row.get(12)?,
    })
}

fn decode_ocr_runs(rows: Vec<rusqlite::Result<RawOcrRun>>) -> PortResult<Vec<StoredOcrRun>> {
    const CORRUPT: PortError = PortError::new(PortErrorKind::Corrupt, "stored OCR run row");
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let raw = row.map_err(db("read an OCR run"))?;
        let languages: Vec<String> = serde_json::from_str(&raw.languages_json).map_err(|_| CORRUPT)?;
        out.push(StoredOcrRun {
            run_id: raw.run_id.parse().map_err(|_| CORRUPT)?,
            tender_id: raw.tender_id.map(|id| id.parse()).transpose().map_err(|_| CORRUPT)?,
            doc_id: raw.doc_id.map(|id| id.parse()).transpose().map_err(|_| CORRUPT)?,
            source_file_id: raw.source_file_id.map(|id| id.parse()).transpose().map_err(|_| CORRUPT)?,
            doc_sha256: Sha256Hex::parse(&raw.doc_sha256).map_err(|_| CORRUPT)?,
            engine: raw.engine,
            model_manifest_sha256: raw
                .model_manifest_sha256
                .map(|hex| Sha256Hex::parse(&hex))
                .transpose()
                .map_err(|_| CORRUPT)?,
            languages,
            pages_total: raw.pages_total,
            pages_ocr: raw.pages_ocr,
            mean_confidence: raw.mean_confidence,
            min_confidence: raw.min_confidence,
            created_at: UtcMillis::new(raw.created_at).map_err(|_| CORRUPT)?,
        });
    }
    Ok(out)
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

    /// Full local OCR provenance for one tender page, on the PC that read its file.
    pub fn tender_page_provenance(
        &self,
        tender_id: WorkpackId,
        doc_id: DocId,
        page: PageNo,
    ) -> PortResult<Option<TenderPageProvenance>> {
        const CORRUPT: PortError = PortError::new(PortErrorKind::Corrupt, "stored tender page provenance");
        self.with_read_conn(|conn| {
            let row = conn
                .query_row(
                    "SELECT text, ocr_used, ocr_confidence, page_kind, blocks_json
                     FROM tender_page WHERE tender_id = ?1 AND doc_id = ?2 AND page = ?3",
                    params![tender_id.to_string(), doc_id.to_string(), page.get()],
                    |row| {
                        Ok(RawPageProvenance {
                            text: row.get(0)?,
                            ocr_used: row.get(1)?,
                            ocr_confidence: row.get(2)?,
                            page_kind: row.get(3)?,
                            blocks_json: row.get(4)?,
                        })
                    },
                )
                .optional()
                .map_err(db("read tender page provenance"))?;
            row.map(|raw| {
                let page_kind = PageKind::parse(&raw.page_kind).ok_or(CORRUPT)?;
                Ok(TenderPageProvenance {
                    page,
                    text: raw.text,
                    ocr_used: raw.ocr_used,
                    ocr_confidence: raw.ocr_confidence,
                    page_kind,
                    blocks_json: raw.blocks_json,
                })
            })
            .transpose()
        })
    }

    /// Records a local OCR/parsing run unless its tender has already been shredded (C-15).
    /// Returns `Ok(false)` when refused due to a shred tombstone.
    pub fn record_ocr_run(&self, run: &NewOcrRun) -> PortResult<bool> {
        self.with_conn(|conn| {
            if let Some(tender_id) = run.tender_id
                && shred::tombstone(conn, tender_id)?.is_some()
            {
                return Ok(false);
            }
            insert_ocr_run(conn, run)?;
            Ok(true)
        })
    }

    /// Returns local OCR runs for one tender ordered by `created_at, run_id` (empty after shred).
    pub fn ocr_runs_for_tender(&self, tender_id: WorkpackId) -> PortResult<Vec<StoredOcrRun>> {
        let rows = self.with_read_conn(|conn| {
            let mut stmt = conn
                .prepare_cached(
                    "SELECT run_id, tender_id, doc_id, source_file_id, doc_sha256, engine, model_manifest_sha256,
                            languages_json, pages_total, pages_ocr, mean_confidence, min_confidence, created_at
                     FROM ocr_run WHERE tender_id = ?1 ORDER BY created_at, run_id",
                )
                .map_err(db("list OCR runs for tender"))?;
            let collected = stmt
                .query_map([tender_id.to_string()], read_ocr_run)
                .map_err(db("list OCR runs for tender"))?
                .collect();
            Ok(collected)
        })?;
        decode_ocr_runs(rows)
    }

    /// Returns local OCR runs for one source file ordered by `created_at, run_id`.
    pub fn ocr_runs_for_source_file(&self, file_id: Uuid7) -> PortResult<Vec<StoredOcrRun>> {
        let rows = self.with_read_conn(|conn| {
            let mut stmt = conn
                .prepare_cached(
                    "SELECT run_id, tender_id, doc_id, source_file_id, doc_sha256, engine, model_manifest_sha256,
                            languages_json, pages_total, pages_ocr, mean_confidence, min_confidence, created_at
                     FROM ocr_run WHERE source_file_id = ?1 ORDER BY created_at, run_id",
                )
                .map_err(db("list OCR runs for source file"))?;
            let collected = stmt
                .query_map([file_id.to_string()], read_ocr_run)
                .map_err(db("list OCR runs for source file"))?
                .collect();
            Ok(collected)
        })?;
        decode_ocr_runs(rows)
    }

    /// Reads local extraction review reasons and critical-field metadata for one tender document.
    pub fn requirement_reviews_for_doc(
        &self,
        tender_id: WorkpackId,
        doc_id: DocId,
    ) -> PortResult<BTreeMap<ReqId, StoredRequirementReview>> {
        const CORRUPT: PortError = PortError::new(PortErrorKind::Corrupt, "stored requirement review row");
        let rows: Vec<(String, String, String)> = self.with_read_conn(|conn| {
            let mut stmt = conn
                .prepare_cached(
                    "SELECT req_id, reasons_json, critical_fields_json
                     FROM requirement_review WHERE tender_id = ?1 AND doc_id = ?2",
                )
                .map_err(db("read requirement reviews"))?;
            stmt.query_map(params![tender_id.to_string(), doc_id.to_string()], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .and_then(Iterator::collect)
            .map_err(db("read requirement reviews"))
        })?;
        let mut out = BTreeMap::new();
        for (req_id, reasons_json, critical_fields_json) in rows {
            let req_id: ReqId = req_id.parse().map_err(|_| CORRUPT)?;
            let reasons: Vec<String> = serde_json::from_str(&reasons_json).map_err(|_| CORRUPT)?;
            let fields: serde_json::Value = serde_json::from_str(&critical_fields_json).map_err(|_| CORRUPT)?;
            if !fields.is_array() {
                return Err(CORRUPT);
            }
            out.insert(req_id, StoredRequirementReview { req_id, reasons, critical_fields_json });
        }
        Ok(out)
    }

    /// Reads the locally stored file path and content digest of an ingested tender document.
    pub fn tender_source_path(&self, tender_id: WorkpackId, doc_id: DocId) -> PortResult<Option<(String, Sha256Hex)>> {
        const CORRUPT: PortError = PortError::new(PortErrorKind::Corrupt, "stored tender source path row");
        let row: Option<(String, String)> = self.with_read_conn(|conn| {
            conn.query_row(
                "SELECT local_path, doc_sha256 FROM tender_source_path WHERE tender_id = ?1 AND doc_id = ?2",
                params![tender_id.to_string(), doc_id.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(db("read tender source path"))
        })?;
        row.map(|(path, sha)| Ok((path, Sha256Hex::parse(&sha).map_err(|_| CORRUPT)?))).transpose()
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
