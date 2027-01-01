//! `ChunkIndex`: the keyword (FTS5) and vector (sqlite-vec) indexes over this PC's own files.
//! Local only. Paths and chunk text never leave this file.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::LazyLock;

use kotev_app::ports::{ChunkIndex, IndexHit, PortError, PortErrorKind, PortResult};
use kotev_domain::audit::AuditEntry;
use kotev_domain::ids::Uuid7;
use kotev_domain::names::OrganisationNames;
use kotev_domain::tender::{PageNo, Sha256Hex};
use kotev_domain::time::{PlainDate, UtcMillis};
use rusqlite::{OptionalExtension, Row, Rows, Transaction, TransactionBehavior};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::{Store, audit, db, encoding_error};

/// The embedding width `chunk_vector` stores: native 1,024-dimensional dense vectors from
/// `BAAI/bge-m3` (ADR-0057).
pub const EMBEDDING_DIM: usize = 1024;
const CODE_BYTES: usize = EMBEDDING_DIM / 8;
const MAX_VECTOR_HITS: u32 = 4096;
/// How many passages with the closest codes are compared by their whole vectors, for each one that is asked for. The code
/// of a passage says roughly how close it is (ADR-0095).
const CANDIDATES_FOR_A_HIT: u32 = 2;
/// The fewest that are compared so. In a smaller archive every passage is.
const FEWEST_CANDIDATES: u32 = 500;
/// A longer query adds little recall and costs a full index scan per term.
const MAX_KEYWORD_TERMS: usize = 32;

/// One file of this PC's own records, as the indexer found it.
#[derive(Debug, Clone, Copy)]
pub struct SourceFile<'a> {
    /// A file that is read again with the same path and bytes keeps the ID it had, because suggestions cite it.
    pub file_id: Uuid7,
    pub folder_id: Uuid7,
    /// Stays in this file. It is never logged and never synced.
    pub path: &'a Path,
    pub sha256: &'a Sha256Hex,
    pub size: u64,
    pub modified_at: UtcMillis,
    /// The words of its page headers and footers, with an empty line between two of them. No search finds them.
    pub margins: &'a str,
}

/// Safe display view of one indexed chunk. Never carries a file path (C-19).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedChunk {
    pub chunk_rowid: i64,
    pub file_id: Uuid7,
    /// File name without any folder prefix.
    pub file_name: String,
    pub sha256: Sha256Hex,
    pub page: Option<PageNo>,
    pub text: String,
    pub doc_date: Option<PlainDate>,
    pub ocr_used: bool,
    pub ocr_confidence: Option<u8>,
}

/// Safe metadata for an indexed policy file candidate (FR-13, C-19).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedPolicyFile {
    pub file_id: Uuid7,
    /// File name without any folder prefix.
    pub file_name: String,
    /// SHA-256 of the parent directory bytes (never exposes raw file paths).
    pub parent_hash: Sha256Hex,
    pub sha256: Sha256Hex,
    pub doc_date: Option<PlainDate>,
}

/// One searchable piece of a file.
#[derive(Debug, Clone, Copy)]
pub struct NewChunk<'a> {
    pub page: Option<PageNo>,
    /// The headings above the chunk, outermost first.
    pub heading_path: &'a [String],
    pub text: &'a str,
    /// The text is a part of a paragraph, and the next chunk has the next part.
    pub goes_on: bool,
    pub ocr_used: bool,
    pub ocr_confidence: Option<u8>,
    /// `EMBEDDING_DIM` finite values, or `None` to index the chunk for keywords only.
    pub embedding: Option<&'a [f32]>,
}

impl Store {
    /// Indexes a file, replacing whatever was indexed for the same file ID or path before.
    /// Returns the chunk row IDs in the order given.
    pub fn index_file(&self, file: &SourceFile<'_>, chunks: &[NewChunk<'_>]) -> PortResult<Vec<i64>> {
        let mut results = self.index_files_batch(&[(*file, chunks)])?;
        Ok(results.pop().unwrap_or_default())
    }

    /// Indexes multiple files inside a single `BEGIN IMMEDIATE` transaction to amortize SQLCipher fsyncs.
    pub fn index_files_batch(&self, files: &[(SourceFile<'_>, &[NewChunk<'_>])]) -> PortResult<Vec<Vec<i64>>> {
        let pairs: Vec<(SourceFile<'_>, &[NewChunk<'_>], Option<&crate::NewOcrRun>)> =
            files.iter().map(|(file, chunks)| (*file, *chunks, None)).collect();
        self.index_files_batch_with_ocr(&pairs)
    }

    /// Indexes files and optional OCR provenance rows in one transaction. On re-index, each
    /// `NewOcrRun.source_file_id` is replaced with the resolved `source_file.file_id`. Refuses any
    /// `tender_id` carrying a shred tombstone (`SHREDDED`).
    pub fn index_files_batch_with_ocr(
        &self,
        files: &[(SourceFile<'_>, &[NewChunk<'_>], Option<&crate::NewOcrRun>)],
    ) -> PortResult<Vec<Vec<i64>>> {
        if files.is_empty() {
            return Ok(Vec::new());
        }
        for (file, chunks, _) in files {
            if file.path.to_str().is_none() {
                return Err(PortError::new(PortErrorKind::Invalid, "a path is not valid UTF-8"));
            }
            for chunk in *chunks {
                if let Some(embedding) = chunk.embedding {
                    check_embedding(embedding)?;
                }
            }
        }
        self.with_conn(|conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(db("begin indexing"))?;
            let mut all_rowids = Vec::with_capacity(files.len());
            for (file, chunks, ocr_run) in files {
                let (file_id, rowids) = insert_one_file(&tx, file, chunks)?;
                if let Some(run) = ocr_run {
                    if let Some(tender_id) = run.tender_id
                        && crate::shred::tombstone(&tx, tender_id)?.is_some()
                    {
                        return Err(crate::keys::SHREDDED);
                    }
                    let mut linked = (*run).clone();
                    linked.source_file_id = Some(file_id);
                    crate::archive::insert_ocr_run(&tx, &linked)?;
                }
                all_rowids.push(rowids);
            }
            tx.commit().map_err(db("commit indexing"))?;
            Ok(all_rowids)
        })
    }

    /// Drops a file from the index.
    pub fn remove_file(&self, file_id: Uuid7) -> PortResult<()> {
        self.with_conn(|conn| {
            conn.execute("DELETE FROM source_file WHERE file_id = ?1", [file_id.to_string()])
                .map_err(db("remove an indexed file"))?;
            Ok(())
        })
    }

    /// Drops what was indexed at `path`: a file, or every file of a folder that is gone.
    pub fn remove_path(&self, path: &Path) -> PortResult<()> {
        let Some(path) = path.to_str() else { return Ok(()) };
        let gone = self.with_read_conn(|conn| {
            let mut stmt = conn
                .prepare_cached(
                    "SELECT file_id FROM source_file WHERE path = ?1 OR (path > ?1 || ?2 AND path < ?1 || ?3)",
                )
                .map_err(db("find an indexed file"))?;
            // Every path in the folder stands between its separator and the character after that one.
            let (from, to) = if std::path::MAIN_SEPARATOR == '\\' { ("\\", "]") } else { ("/", "0") };
            let rows = stmt.query_map([path, from, to], |row| row.get(0)).map_err(db("find an indexed file"))?;
            rows.collect::<Result<Vec<String>, _>>().map_err(db("find an indexed file"))
        })?;
        self.remove_files(&gone)
    }

    /// Drops every file whose path `leaves` names, and says how many there were.
    pub fn remove_files_where(&self, leaves: impl Fn(&Path) -> bool) -> PortResult<u64> {
        let files = self.with_read_conn(|conn| {
            let mut stmt =
                conn.prepare_cached("SELECT file_id, path FROM source_file").map_err(db("list indexed files"))?;
            let rows = stmt
                .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
                .map_err(db("list indexed files"))?;
            rows.collect::<Result<Vec<_>, _>>().map_err(db("list indexed files"))
        })?;
        let gone: Vec<String> =
            files.into_iter().filter(|(_, path)| leaves(Path::new(path))).map(|(file_id, _)| file_id).collect();
        self.remove_files(&gone)?;
        u64::try_from(gone.len()).map_err(|_| encoding_error())
    }

    /// A few files a write, so other work goes on between two. Whoever removes files removes the rest on the next
    /// run when this one ends early.
    fn remove_files(&self, file_ids: &[String]) -> PortResult<()> {
        const FILES_A_WRITE: usize = 25;
        for some in file_ids.chunks(FILES_A_WRITE) {
            self.with_conn(|conn| {
                let tx = conn
                    .transaction_with_behavior(TransactionBehavior::Immediate)
                    .map_err(db("begin removing files"))?;
                for file_id in some {
                    tx.execute("DELETE FROM source_file WHERE file_id = ?1", [file_id])
                        .map_err(db("remove an indexed file"))?;
                }
                tx.commit().map_err(db("commit removing files"))
            })?;
        }
        Ok(())
    }

    /// Takes the words of removed files out of the word index. A delete only marks them, and a merge into the oldest
    /// part of the index drops them. Each step is a short write of its own, so other work goes on between two, and
    /// an index with nothing to drop costs one look. False when `stop` ended it, and the next call goes on.
    ///
    /// FTS5 can drop a word with the delete itself (`secure-delete`). That took 77 seconds for 10,000 passages, in
    /// one write, where marking them and merging takes 5.
    pub fn tidy_word_index(&self, stop: &dyn Fn() -> bool) -> PortResult<bool> {
        const PAGES_A_STEP: i32 = 500;
        // A negative first step makes one part of all the parts there are. FTS5 says "done" with under two changes.
        let merges_more = |pages: i32| {
            self.with_conn(|conn| {
                let changes = || conn.query_row("SELECT total_changes()", [], |row| row.get::<_, i64>(0));
                let before = changes().map_err(db("tidy the word index"))?;
                conn.execute("INSERT INTO chunk_fts(chunk_fts, rank) VALUES ('merge', ?1)", [pages])
                    .map_err(db("tidy the word index"))?;
                Ok(changes().map_err(db("tidy the word index"))? - before >= 2)
            })
        };
        let mut pages = -PAGES_A_STEP;
        while merges_more(pages)? {
            pages = PAGES_A_STEP;
            if stop() {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Loads safe display metadata for indexed chunk rowids.
    /// Paths are stripped to their display file name before leaving this module (C-19).
    pub fn load_chunks(&self, rowids: &[i64]) -> PortResult<BTreeMap<i64, IndexedChunk>> {
        const BATCH: usize = 500;
        if rowids.is_empty() {
            return Ok(BTreeMap::new());
        }
        self.with_read_conn(|conn| {
            let mut out = BTreeMap::new();
            for slice in rowids.chunks(BATCH) {
                let placeholders = vec!["?"; slice.len()].join(", ");
                let sql = format!(
                    "SELECT c.chunk_rowid, c.file_id, f.path, f.sha256, c.page, c.text, f.doc_date, c.ocr_used, c.ocr_confidence
                     FROM chunk c
                     JOIN source_file f ON f.file_id = c.file_id
                     WHERE c.chunk_rowid IN ({placeholders})"
                );
                let mut stmt = conn.prepare(&sql).map_err(db("load indexed chunks"))?;
                let rows = stmt
                    .query_map(rusqlite::params_from_iter(slice.iter().copied()), |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, String>(3)?,
                            r.get::<_, Option<u32>>(4)?,
                            r.get::<_, String>(5)?,
                            r.get::<_, Option<String>>(6)?,
                            r.get::<_, bool>(7)?,
                            r.get::<_, Option<u8>>(8)?,
                        ))
                    })
                    .map_err(db("load indexed chunks"))?;
                for row in rows {
                    let (chunk_rowid, file_id, raw_path, sha256, page, text, doc_date, ocr_used, ocr_confidence) =
                        row.map_err(db("read an indexed chunk"))?;
                    let file_id =
                        file_id.parse().map_err(|_| PortError::new(PortErrorKind::Corrupt, "chunk file_id"))?;
                    let sha256 = Sha256Hex::parse(&sha256)
                        .map_err(|_| PortError::new(PortErrorKind::Corrupt, "chunk sha256"))?;
                    let page = page.and_then(PageNo::new);
                    let doc_date = doc_date
                        .as_deref()
                        .map(str::parse::<PlainDate>)
                        .transpose()
                        .map_err(|_| PortError::new(PortErrorKind::Corrupt, "chunk doc_date"))?;
                    let file_name = file_name(&raw_path);
                    out.insert(
                        chunk_rowid,
                        IndexedChunk {
                            chunk_rowid,
                            file_id,
                            file_name,
                            sha256,
                            page,
                            text,
                            doc_date,
                            ocr_used,
                            ocr_confidence,
                        },
                    );
                }
            }
            Ok(out)
        })
    }

    /// Whether each of `files` holds something that `holds` accepts, in a page header or footer, a passage or a
    /// heading above one. A ZIP file is several documents, so each of them has to hold it: one name in the pack
    /// says nothing about the certificate of a partner beside it. A file that is not in the index is left out.
    pub fn files_where(
        &self,
        files: &BTreeSet<Uuid7>,
        holds: impl Fn(&str) -> bool,
    ) -> PortResult<BTreeMap<Uuid7, bool>> {
        self.with_read_conn(|conn| {
            let read = || db("read an indexed file");
            let mut found = BTreeMap::new();
            let mut about = conn
                .prepare_cached("SELECT margins, lower(path) LIKE '%.zip' FROM source_file WHERE file_id = ?1")
                .map_err(read())?;
            let mut passages = conn
                .prepare_cached("SELECT text, heading_path, page FROM chunk WHERE file_id = ?1 ORDER BY chunk_rowid")
                .map_err(read())?;
            for file_id in files {
                let id = file_id.to_string();
                let about = about.query_row([&id], |row| Ok((row.get::<_, String>(0)?, row.get(1)?)));
                let Some((margins, is_pack)) = about.optional().map_err(read())? else { continue };
                let rows = passages.query([&id]).map_err(read())?;
                let held = !is_pack && margins.split("\n\n").any(&holds) || each_document_holds(rows, is_pack, &holds)?;
                found.insert(*file_id, held);
            }
            Ok(found)
        })
    }
}

/// A file of the index with what was gathered from its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotedFile<T> {
    /// The name of the file, and for a ZIP file those of the documents in it.
    pub names: BTreeSet<String>,
    pub sha256: Sha256Hex,
    pub notes: T,
}

impl Store {
    /// What `add` gathers from the text of each of `files`: its page headers and footers, its headings and its passages.
    /// Before a passage stand its headings and the last words of the passage before it, with a line break behind them when
    /// a new paragraph begins. After it stands the next passage when its paragraph goes on there. The result is kept until
    /// the file is read again, because a search asks for whole files. A file that is not in the index is left out.
    pub fn file_notes<T: Default + Serialize + DeserializeOwned>(
        &self,
        files: &BTreeSet<Uuid7>,
        add: impl Fn(&mut T, &str, &str, &str),
    ) -> PortResult<BTreeMap<Uuid7, NotedFile<T>>> {
        let read = || db("read the notes on a file");
        let (mut notes, mut made) = (BTreeMap::new(), Vec::new());
        self.with_read_conn(|conn| {
            // One state of the index for all reads. A file can be read anew between two of them.
            let conn = conn.unchecked_transaction().map_err(read())?;
            let mut about = conn
                .prepare_cached(
                    "SELECT privacy_flags, margins, sha256, path, text_no FROM source_file WHERE file_id = ?1",
                )
                .map_err(read())?;
            let mut passages = conn
                .prepare_cached("SELECT text, heading_path, goes_on FROM chunk WHERE file_id = ?1 ORDER BY chunk_rowid")
                .map_err(read())?;
            let mut documents = conn
                .prepare_cached("SELECT DISTINCT json_extract(heading_path, '$[0]') FROM chunk WHERE file_id = ?1")
                .map_err(read())?;
            for file_id in files {
                let id = file_id.to_string();
                let about = about.query_row([&id], |row| {
                    let (kept, margins): (Option<String>, String) = (row.get(0)?, row.get(1)?);
                    Ok((kept, margins, row.get::<_, String>(2)?, row.get::<_, String>(3)?, row.get::<_, i64>(4)?))
                });
                let Some((kept, margins, sha256, path, text_no)) = about.optional().map_err(read())? else { continue };
                let sha256 =
                    Sha256Hex::parse(&sha256).map_err(|_| PortError::new(PortErrorKind::Corrupt, "file sha256"))?;
                let mut names = BTreeSet::from([file_name(&path)]);
                if path.to_ascii_lowercase().ends_with(".zip") {
                    let rows = documents.query_map([&id], |row| row.get::<_, Option<String>>(0)).map_err(read())?;
                    let inside: Vec<_> = rows.collect::<Result<_, _>>().map_err(read())?;
                    names.extend(inside.into_iter().flatten().map(|path| file_name(&path)));
                }
                if let Some(kept) = kept.and_then(|kept| serde_json::from_str(&kept).ok()) {
                    notes.insert(*file_id, NotedFile { names, sha256, notes: kept });
                    continue;
                }
                let mut note = T::default();
                margins.split("\n\n").for_each(|margin| add(&mut note, "", margin, ""));
                let mut rows = passages.query([&id]).map_err(read())?;
                let mut read_next = || {
                    let row = rows.next().map_err(read())?;
                    let passage = |row: &Row<'_>| {
                        let (text, goes_on): (String, bool) =
                            row.get(0).and_then(|text| Ok((text, row.get(2)?))).map_err(read())?;
                        Ok((text, headings(row, 1)?, goes_on))
                    };
                    row.map(passage).transpose()
                };
                let (mut before, mut was_cut, mut next) = (String::new(), false, read_next()?);
                while let Some((text, mut context, goes_on)) = next {
                    next = read_next()?;
                    for heading in &context {
                        add(&mut note, "", heading, "");
                    }
                    let end = if was_cut || before.is_empty() { "" } else { "\n" };
                    context.push(format!("{}{end}", last_words(&before)));
                    let after = next.as_ref().filter(|_| goes_on).map_or("", |(text, ..)| text);
                    add(&mut note, &context.join("\n"), &text, after);
                    (before, was_cut) = (text, goes_on);
                }
                made.push((id, text_no, serde_json::to_string(&note).map_err(|_| encoding_error())?));
                notes.insert(*file_id, NotedFile { names, sha256, notes: note });
            }
            Ok(())
        })?;
        if !made.is_empty() {
            self.with_conn(|conn| {
                let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(read())?;
                for (id, text_no, note) in made {
                    // Not when the file was read again meanwhile and says something else now.
                    let sql = "UPDATE source_file SET privacy_flags = ?3 WHERE file_id = ?1 AND text_no = ?2";
                    tx.execute(sql, rusqlite::params![id, text_no, note]).map_err(read())?;
                }
                tx.commit().map_err(read())
            })?;
        }
        Ok(notes)
    }

    /// The flags that a person of this PC was told of when they allowed each of these files to be used again. A file
    /// that nobody allowed is left out.
    pub fn reuse_allowed(&self, files: &BTreeSet<Sha256Hex>) -> PortResult<BTreeMap<Sha256Hex, String>> {
        self.with_read_conn(|conn| {
            let mut stmt = conn
                .prepare_cached("SELECT flags FROM reuse_allowed WHERE sha256 = ?1")
                .map_err(db("read what may be used again"))?;
            let mut allowed = BTreeMap::new();
            for file in files {
                let flags = stmt.query_row([file.as_str()], |row| row.get(0)).optional();
                if let Some(flags) = flags.map_err(db("read what may be used again"))? {
                    allowed.insert(file.clone(), flags);
                }
            }
            Ok(allowed)
        })
    }

    /// Returns unlocked indexed files whose base file name carries a policy keyword (FR-13, C-19).
    /// Parent directory paths are replaced by their SHA-256 hash before leaving this module.
    pub fn policy_files(&self) -> PortResult<Vec<IndexedPolicyFile>> {
        const POLICY_WORDS: &[&str] = &["policy", "policies", "politique", "politiques", "charte", "chartes"];
        self.with_read_conn(|conn| {
            let mut stmt = conn
                .prepare_cached(
                    "SELECT file_id, path, sha256, doc_date
                     FROM source_file
                     WHERE locked = 0
                       AND (lower(path) LIKE '%policy%'
                         OR lower(path) LIKE '%policies%'
                         OR lower(path) LIKE '%politique%'
                         OR lower(path) LIKE '%charte%')",
                )
                .map_err(db("list indexed policy files"))?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, Option<String>>(3)?,
                    ))
                })
                .map_err(db("list indexed policy files"))?;
            let mut out = Vec::new();
            for row in rows {
                let (file_id, raw_path, sha256, doc_date) = row.map_err(db("read indexed policy file"))?;
                let name = file_name(&raw_path);
                if name.to_ascii_lowercase().ends_with(".zip") {
                    continue;
                }
                let has_policy_word = name
                    .split(|c: char| !c.is_alphanumeric())
                    .any(|part| POLICY_WORDS.contains(&part.to_lowercase().as_str()));
                if !has_policy_word {
                    continue;
                }
                let file_id = file_id.parse().map_err(|_| PortError::new(PortErrorKind::Corrupt, "policy file_id"))?;
                let sha256 =
                    Sha256Hex::parse(&sha256).map_err(|_| PortError::new(PortErrorKind::Corrupt, "policy sha256"))?;
                let doc_date = doc_date
                    .as_deref()
                    .map(str::parse::<PlainDate>)
                    .transpose()
                    .map_err(|_| PortError::new(PortErrorKind::Corrupt, "policy doc_date"))?;
                let parent_hash = self.digest.sha256(parent_dir(&raw_path).as_bytes());
                out.push(IndexedPolicyFile { file_id, file_name: name, parent_hash, sha256, doc_date });
            }
            Ok(out)
        })
    }

    /// Reads up to `max_chunks_per_file` chunk texts per requested file in reading order.
    pub fn file_chunk_texts(
        &self,
        file_ids: &BTreeSet<Uuid7>,
        max_chunks_per_file: usize,
    ) -> PortResult<BTreeMap<Uuid7, Vec<String>>> {
        if file_ids.is_empty() || max_chunks_per_file == 0 {
            return Ok(BTreeMap::new());
        }
        let limit = i64::try_from(max_chunks_per_file).map_err(|_| encoding_error())?;
        self.with_read_conn(|conn| {
            let mut stmt = conn
                .prepare_cached("SELECT text FROM chunk WHERE file_id = ?1 ORDER BY chunk_rowid LIMIT ?2")
                .map_err(db("read file chunk texts"))?;
            let mut out = BTreeMap::new();
            for file_id in file_ids {
                let id = file_id.to_string();
                let rows = stmt
                    .query_map(rusqlite::params![id, limit], |r| r.get::<_, String>(0))
                    .map_err(db("read file chunk texts"))?;
                let texts: Vec<String> = rows.collect::<Result<_, _>>().map_err(db("read file chunk text"))?;
                if !texts.is_empty() {
                    out.insert(*file_id, texts);
                }
            }
            Ok(out)
        })
    }

    /// Allows the file with this content to be used again although it has these flags, or with `None` holds it back,
    /// together with the audit entry of the person who decided. A file that is no longer indexed is not found.
    pub fn allow_reuse(&self, content: &Sha256Hex, flags: Option<&str>, change: AuditEntry) -> PortResult<()> {
        self.with_conn(|conn| {
            let saving = || db("save what may be used again");
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(saving())?;
            let is_indexed = tx
                .prepare_cached("SELECT 1 FROM source_file WHERE sha256 = ?1")
                .and_then(|mut stmt| stmt.exists([content.as_str()]))
                .map_err(saving())?;
            if !is_indexed {
                return Err(PortError::new(PortErrorKind::NotFound, "no file with this content is indexed"));
            }
            tx.execute("DELETE FROM reuse_allowed WHERE sha256 = ?1", [content.as_str()]).map_err(saving())?;
            if let Some(flags) = flags {
                tx.execute(
                    "INSERT INTO reuse_allowed (sha256, flags, allowed_by, allowed_at) VALUES (?1, ?2, ?3, ?4)",
                    rusqlite::params![content.as_str(), flags, change.actor_key_id.to_string(), change.ts.get()],
                )
                .map_err(saving())?;
            }
            audit::append(&tx, self.digest.as_ref(), change)?;
            tx.commit().map_err(saving())
        })
    }
}

/// The name of a file, without its folder.
fn file_name(path: &str) -> String {
    path.rsplit(['/', '\\']).find(|part| !part.is_empty()).unwrap_or("Document").to_owned()
}

fn parent_dir(path: &str) -> &str {
    path.rfind(['/', '\\']).and_then(|at| path.get(..at)).unwrap_or("")
}

/// The headings above a passage, outermost first.
fn headings(row: &Row<'_>, column: usize) -> PortResult<Vec<String>> {
    let json: Option<String> = row.get(column).map_err(db("read an indexed file"))?;
    Ok(json.and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default())
}

/// The first heading of a passage in a ZIP file is the path of its document, and a folder in it may bear any name.
/// Any other file is one document. A document without a passage has no text, so nobody ever reads it as proof.
fn each_document_holds(mut rows: Rows<'_>, is_pack: bool, holds: impl Fn(&str) -> bool) -> PortResult<bool> {
    let read = || db("read an indexed file");
    let mut documents: BTreeMap<String, bool> = BTreeMap::new();
    let (mut document, mut page, mut text) = (String::new(), None, String::new());
    while let Some(row) = rows.next().map_err(read())? {
        let mut headings = headings(row, 1)?.into_iter().peekable();
        document = headings.next_if(|_| is_pack).unwrap_or(document);
        // Each document in a ZIP file has pages of its own.
        let page_before: Option<u32> = std::mem::replace(&mut page, row.get(2).map_err(read())?);
        if page != page_before {
            text.clear();
        }
        let held = documents.entry(document.clone()).or_default();
        if *held {
            continue;
        }
        // A long paragraph is cut into passages of one page, and a name may stand across the cut.
        text = format!("{} {}", last_words(&text), row.get_ref(0).and_then(|v| Ok(v.as_str()?)).map_err(read())?);
        *held = holds(&text) || headings.any(|heading| holds(&heading));
        if *held && !is_pack {
            return Ok(true);
        }
    }
    Ok(!documents.is_empty() && documents.into_values().all(|held| held))
}

/// The whole words at the end of `text`, with room for the longest name.
fn last_words(text: &str) -> &str {
    let start = text.floor_char_boundary(text.len().saturating_sub(4 * OrganisationNames::MOST_CHARS));
    let (_, end) = text.split_at(start);
    if start == 0 { text } else { end.split_once(char::is_whitespace).map_or("", |(_, words)| words) }
}

fn insert_one_file(
    tx: &Transaction<'_>,
    file: &SourceFile<'_>,
    chunks: &[NewChunk<'_>],
) -> PortResult<(Uuid7, Vec<i64>)> {
    let path = file.path.to_str().ok_or(PortError::new(PortErrorKind::Invalid, "a path is not valid UTF-8"))?;
    let known: Option<String> = tx
        .query_row(
            "SELECT file_id FROM source_file WHERE path = ?1 AND sha256 = ?2",
            [path, file.sha256.as_str()],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("look for an indexed file"))?;
    let file_id = known.unwrap_or_else(|| file.file_id.to_string());
    let parsed_file_id: Uuid7 =
        file_id.parse().map_err(|_| PortError::new(PortErrorKind::Corrupt, "source file_id"))?;
    tx.execute("DELETE FROM source_file WHERE file_id = ?1 OR path = ?2", [&file_id, path])
        .map_err(db("replace an indexed file"))?;
    tx.execute(
        "INSERT INTO source_file (file_id, folder_id, path, sha256, size, modified_at, margins, text_no)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, random())",
        rusqlite::params![
            file_id,
            file.folder_id.to_string(),
            path,
            file.sha256.as_str(),
            i64::try_from(file.size).map_err(|_| encoding_error())?,
            file.modified_at.get(),
            file.margins,
        ],
    )
    .map_err(db("record an indexed file"))?;
    let mut rowids = Vec::with_capacity(chunks.len());
    for chunk in chunks {
        let headings = serde_json::to_string(chunk.heading_path).map_err(|_| encoding_error())?;
        tx.execute(
            "INSERT INTO chunk (file_id, page, heading_path, text, goes_on, ocr_used, ocr_confidence)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![
                file_id,
                chunk.page.map(PageNo::get),
                headings,
                chunk.text,
                chunk.goes_on,
                chunk.ocr_used,
                chunk.ocr_confidence,
            ],
        )
        .map_err(db("index a chunk"))?;
        let rowid = tx.last_insert_rowid();
        if let Some(embedding) = chunk.embedding {
            insert_vector(tx, rowid, embedding)?;
        }
        rowids.push(rowid);
    }
    Ok((parsed_file_id, rowids))
}

impl ChunkIndex for Store {
    /// Matches any word of `query`, best first. Each word is quoted, so FTS5 operators,
    /// column filters and prefixes in user text are searched for as plain words.
    fn keyword_search(&self, query: &str, limit: u32) -> PortResult<Vec<IndexHit>> {
        let Some(expression) = fts_expression(query) else { return Ok(Vec::new()) };
        self.with_read_conn(|conn| {
            let mut stmt = conn
                .prepare_cached("SELECT rowid FROM chunk_fts WHERE chunk_fts MATCH ?1 ORDER BY rank LIMIT ?2")
                .map_err(db("search keywords"))?;
            let rows = stmt
                .query_map(rusqlite::params![expression, limit], |row| row.get(0))
                .map_err(db("search keywords"))?;
            Ok(ranked(rows.collect::<Result<_, _>>().map_err(db("search keywords"))?))
        })
    }

    fn vector_search(&self, embedding: &[f32], limit: u32) -> PortResult<Vec<IndexHit>> {
        check_embedding(embedding)?;
        if limit == 0 {
            return Ok(Vec::new());
        }
        self.with_read_conn(|conn| {
            let mut stmt = conn
                .prepare_cached(
                    "WITH near AS MATERIALIZED (
                         SELECT chunk_rowid FROM chunk_code
                         ORDER BY vec_distance_hamming(vec_bit(code), vec_bit(?1)) LIMIT ?2
                     )
                     SELECT chunk_rowid FROM near JOIN chunk_vector USING (chunk_rowid)
                     ORDER BY vec_distance_cosine(embedding, ?3), chunk_rowid LIMIT ?4",
                )
                .map_err(db("search vectors"))?;
            let limit = limit.min(MAX_VECTOR_HITS);
            let candidates = (limit * CANDIDATES_FOR_A_HIT).max(FEWEST_CANDIDATES);
            let query_code = rotated_binary_code(embedding);
            let rows = stmt
                .query_map(rusqlite::params![&query_code[..], candidates, vector_blob(embedding), limit], |row| {
                    row.get(0)
                })
                .map_err(db("search vectors"))?;
            Ok(ranked(rows.collect::<Result<_, _>>().map_err(db("search vectors"))?))
        })
    }
}

fn ranked(rowids: Vec<i64>) -> Vec<IndexHit> {
    rowids.into_iter().zip(1u32..).map(|(chunk_rowid, rank)| IndexHit { chunk_rowid, rank }).collect()
}

impl Store {
    /// Deletes this PC's heritage index, and the passages of it that suggestions keep. Tender events stay. A
    /// departing key holder uses this so a later search on this PC finds nothing (threat model, index wipe).
    pub fn wipe_heritage_index(&self) -> PortResult<()> {
        self.with_conn(|conn| self.wipe_index(conn))
    }

    pub(crate) fn wipe_index(&self, conn: &mut rusqlite::Connection) -> PortResult<()> {
        let tx =
            conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(db("wipe the heritage index"))?;
        tx.execute_batch(
            "UPDATE suggestion_source SET title = NULL, passage = NULL, content = NULL WHERE offered_by IS NULL;
             DELETE FROM match;
             DELETE FROM match_rating;
             DELETE FROM reuse_allowed;
             DELETE FROM source_file;
             INSERT INTO chunk_fts(chunk_fts) VALUES ('rebuild');",
        )
        .map_err(db("wipe the heritage index"))?;
        tx.commit().map_err(db("wipe the heritage index"))?;
        self.empty_the_log_quiesced(conn)
    }

    /// Replaces the stored matches of one requirement after a file change (E-08).
    pub fn replace_requirement_matches(&self, req_id: &str, hits: &[(i64, f64)]) -> PortResult<()> {
        self.with_conn(|conn| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(db("replace requirement matches"))?;
            tx.execute("DELETE FROM match WHERE req_id = ?1", [req_id]).map_err(db("clear requirement matches"))?;
            for (chunk_rowid, score) in hits {
                tx.execute(
                    "INSERT INTO match (match_id, req_id, chunk_rowid, fused_score) VALUES (?1, ?2, ?3, ?4)",
                    rusqlite::params![format!("{req_id}-{chunk_rowid}"), req_id, chunk_rowid, score],
                )
                .map_err(db("store a requirement match"))?;
            }
            tx.commit().map_err(db("replace requirement matches"))
        })
    }

    /// Chunks that only a word search finds, because no local model ran when their file was read.
    pub fn chunks_without_vectors(&self, limit: u32) -> PortResult<Vec<(i64, String)>> {
        self.with_read_conn(|conn| {
            let mut stmt = conn
                .prepare_cached(
                    "SELECT chunk_rowid, text FROM chunk
                     WHERE chunk_rowid NOT IN (SELECT chunk_rowid FROM chunk_code) ORDER BY chunk_rowid LIMIT ?1",
                )
                .map_err(db("find chunks without vectors"))?;
            let rows = stmt
                .query_map([limit], |row| Ok((row.get(0)?, row.get(1)?)))
                .map_err(db("find chunks without vectors"))?;
            rows.collect::<Result<_, _>>().map_err(db("find chunks without vectors"))
        })
    }

    /// Gives indexed chunks their vectors. The chunks keep their rows, so the matches found in
    /// them and the ratings people gave stay. A chunk that has gone since is passed over.
    pub fn add_chunk_vectors(&self, vectors: &[(i64, Vec<f32>)]) -> PortResult<()> {
        for (_, embedding) in vectors {
            check_embedding(embedding)?;
        }
        self.with_conn(|conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(db("add chunk vectors"))?;
            for (chunk_rowid, embedding) in vectors {
                let waits: bool = tx
                    .prepare_cached(
                        "SELECT EXISTS (SELECT 1 FROM chunk WHERE chunk_rowid = ?1)
                            AND NOT EXISTS (SELECT 1 FROM chunk_code WHERE chunk_rowid = ?1)",
                    )
                    .and_then(|mut stmt| stmt.query_row([chunk_rowid], |row| row.get(0)))
                    .map_err(db("add chunk vectors"))?;
                if waits {
                    insert_vector(&tx, *chunk_rowid, embedding)?;
                }
            }
            tx.commit().map_err(db("add chunk vectors"))
        })
    }

    /// How many match rows one requirement holds.
    pub fn requirement_match_count(&self, req_id: &str) -> PortResult<u32> {
        self.with_read_conn(|conn| {
            let count: i64 = conn
                .query_row("SELECT COUNT(*) FROM match WHERE req_id = ?1", [req_id], |row| row.get(0))
                .map_err(db("count requirement matches"))?;
            u32::try_from(count).map_err(|_| encoding_error())
        })
    }
}

/// `"word1" OR "word2"`, built from the alphanumeric runs of `query` only.
pub(crate) fn fts_expression(query: &str) -> Option<String> {
    let terms: Vec<String> = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|term| !term.is_empty())
        .take(MAX_KEYWORD_TERMS)
        .map(|term| format!("\"{term}\""))
        .collect();
    (!terms.is_empty()).then(|| terms.join(" OR "))
}

fn check_embedding(embedding: &[f32]) -> PortResult<()> {
    if embedding.len() != EMBEDDING_DIM {
        return Err(PortError::new(PortErrorKind::Invalid, "an embedding has the wrong width"));
    }
    if !embedding.iter().all(|x| x.is_finite()) {
        return Err(PortError::new(PortErrorKind::Invalid, "an embedding holds a value that is not finite"));
    }
    if !embedding.iter().any(|&x| x != 0.0) {
        return Err(PortError::new(PortErrorKind::Invalid, "an embedding cannot be the zero vector"));
    }
    Ok(())
}

static RADEMACHER_SIGNS: LazyLock<[f32; EMBEDDING_DIM]> = LazyLock::new(|| {
    let mut state = 0x4B4F_5445_565F_5251_u64;
    let mut signs = [1.0_f32; EMBEDDING_DIM];
    for sign in &mut signs {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        *sign = if z & 1 == 0 { 1.0 } else { -1.0 };
    }
    signs
});

pub(crate) fn rotated_binary_code(embedding: &[f32]) -> [u8; CODE_BYTES] {
    let signs = &*RADEMACHER_SIGNS;
    let mut buf = [0.0_f32; EMBEDDING_DIM];
    let len = embedding.len().min(EMBEDDING_DIM);
    let mut i = 0_usize;
    while i < len {
        buf[i] = embedding[i] * signs[i];
        i += 1;
    }
    let mut step = 1_usize;
    while step < EMBEDDING_DIM {
        let stride = step * 2;
        let mut base = 0_usize;
        while base < EMBEDDING_DIM {
            let mut offset = 0_usize;
            while offset < step {
                let a = buf[base + offset];
                let b = buf[base + offset + step];
                buf[base + offset] = a + b;
                buf[base + offset + step] = a - b;
                offset += 1;
            }
            base += stride;
        }
        step = stride;
    }
    let mut code = [0_u8; CODE_BYTES];
    let mut byte_idx = 0_usize;
    while byte_idx < CODE_BYTES {
        let base = byte_idx * 8;
        let mut byte = 0_u8;
        let mut bit = 0_usize;
        while bit < 8 {
            if buf[base + bit] > 0.0 {
                byte |= 1_u8 << bit;
            }
            bit += 1;
        }
        code[byte_idx] = byte;
        byte_idx += 1;
    }
    code
}

pub(crate) fn reencode_chunk_codes(tx: &Transaction<'_>) -> PortResult<()> {
    const BATCH: usize = 1024;
    let mut last_rowid = i64::MIN;
    let mut batch: Vec<(i64, [u8; CODE_BYTES])> = Vec::with_capacity(BATCH);
    let mut embedding = [0.0_f32; EMBEDDING_DIM];
    loop {
        batch.clear();
        {
            let mut select = tx
                .prepare_cached(
                    "SELECT chunk_rowid, embedding FROM chunk_vector WHERE chunk_rowid > ?1 ORDER BY chunk_rowid LIMIT ?2",
                )
                .map_err(db("read vectors for rotation"))?;
            let mut rows = select
                .query(rusqlite::params![last_rowid, i64::try_from(BATCH).map_err(|_| encoding_error())?])
                .map_err(db("read vectors for rotation"))?;
            while let Some(row) = rows.next().map_err(db("read vector row for rotation"))? {
                let rowid: i64 = row.get(0).map_err(db("read vector rowid"))?;
                let blob: Vec<u8> = row.get(1).map_err(db("read vector blob"))?;
                let (chunks, remainder) = blob.as_chunks::<4>();
                if !remainder.is_empty() || chunks.len() != EMBEDDING_DIM {
                    return Err(PortError::new(PortErrorKind::Corrupt, "stored embedding has the wrong width"));
                }
                for (dst, bytes) in embedding.iter_mut().zip(chunks) {
                    *dst = f32::from_le_bytes(*bytes);
                }
                batch.push((rowid, rotated_binary_code(&embedding)));
                last_rowid = rowid;
            }
        }
        if batch.is_empty() {
            break;
        }
        let mut upsert = tx
            .prepare_cached("INSERT OR REPLACE INTO chunk_code (chunk_rowid, code) VALUES (?1, ?2)")
            .map_err(db("update rotated short code"))?;
        for (rowid, code) in &batch {
            upsert.execute(rusqlite::params![rowid, &code[..]]).map_err(db("update rotated short code"))?;
        }
    }
    Ok(())
}

/// The little-endian `float32` blob sqlite-vec reads.
fn vector_blob(embedding: &[f32]) -> Vec<u8> {
    embedding.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn insert_vector(tx: &Transaction<'_>, chunk_rowid: i64, embedding: &[f32]) -> PortResult<()> {
    let code = rotated_binary_code(embedding);
    tx.prepare_cached("INSERT INTO chunk_vector (chunk_rowid, embedding) VALUES (?1, ?2)")
        .and_then(|mut stmt| stmt.execute(rusqlite::params![chunk_rowid, vector_blob(embedding)]))
        .map_err(db("index an embedding"))?;
    tx.prepare_cached("INSERT INTO chunk_code (chunk_rowid, code) VALUES (?1, ?2)")
        .and_then(|mut stmt| stmt.execute(rusqlite::params![chunk_rowid, &code[..]]))
        .map_err(db("index a short code"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_text_becomes_quoted_words_only() {
        assert_eq!(fts_expression("ISO 14001"), Some("\"ISO\" OR \"14001\"".to_owned()));
        assert_eq!(
            fts_expression("text:secret* NEAR(a b) \"x\" -y AND"),
            Some("\"text\" OR \"secret\" OR \"NEAR\" OR \"a\" OR \"b\" OR \"x\" OR \"y\" OR \"AND\"".to_owned())
        );
        assert_eq!(fts_expression("  ***  "), None);
    }

    #[test]
    fn rotated_binary_code_beats_raw_sign_bits_on_anisotropic_cone() {
        let mut e1 = [0.0_f32; EMBEDDING_DIM];
        e1[1] = 1.0;
        let expected_byte = if RADEMACHER_SIGNS[1] > 0.0 { 0x55_u8 } else { 0xAA_u8 };
        assert_eq!(rotated_binary_code(&e1), [expected_byte; CODE_BYTES]);

        let mut seed = 0x5EED_CAFE_u64;
        let mut next = || -> f32 {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            f32::from(i16::from_ne_bytes([seed.to_be_bytes()[0], seed.to_be_bytes()[1]])) / 32_768.0
        };
        let hamming = |a: &[u8; CODE_BYTES], b: &[u8; CODE_BYTES]| -> u32 {
            a.iter().zip(b).map(|(x, y)| (x ^ y).count_ones()).sum()
        };
        let raw_code = |v: &[f32]| -> [u8; CODE_BYTES] {
            let mut code = [0_u8; CODE_BYTES];
            for (i, &x) in v.iter().enumerate() {
                if x > 0.0 {
                    code[i >> 3] |= 1_u8 << (i & 7);
                }
            }
            code
        };
        let cosine = |a: &[f32], b: &[f32]| -> f64 {
            let dot = |x: &[f32], y: &[f32]| x.iter().zip(y).map(|(u, w)| f64::from(*u) * f64::from(*w)).sum::<f64>();
            dot(a, b) / (dot(a, a) * dot(b, b)).sqrt()
        };
        let dir: Vec<f32> = (0..EMBEDDING_DIM).map(|_| next() * 0.45).collect();
        let make = |base: f32, noise: f32, next_val: &mut dyn FnMut() -> f32, use_dir: bool| -> Vec<f32> {
            (0..EMBEDDING_DIM)
                .map(|d| {
                    let outlier = if d < 16 { 6.0 } else { 0.0 };
                    let topic = if use_dir { dir[d] } else { 0.0 };
                    base + outlier + topic + next_val() * noise
                })
                .collect()
        };
        let query = make(1.0, 0.05, &mut next, true);
        assert_eq!(raw_code(&query), [0xFF; CODE_BYTES]);
        let mut corpus: Vec<Vec<f32>> = Vec::with_capacity(2_000);
        for _ in 0..1_985 {
            corpus.push(make(1.0, 0.45, &mut next, false));
        }
        for _ in 0..15 {
            corpus.push(make(1.0, 0.08, &mut next, true));
        }
        let mut exact: Vec<(f64, usize)> = corpus.iter().enumerate().map(|(i, v)| (cosine(&query, v), i)).collect();
        exact.sort_by(|a, b| b.0.total_cmp(&a.0));
        let truth: BTreeSet<usize> = exact.iter().take(15).map(|(_, i)| *i).collect();

        let recall_for = |encode: &dyn Fn(&[f32]) -> [u8; CODE_BYTES]| -> usize {
            let qc = encode(&query);
            let mut ranked: Vec<(u32, usize)> =
                corpus.iter().enumerate().map(|(i, v)| (hamming(&encode(v), &qc), i)).collect();
            ranked.sort_unstable();
            ranked.iter().take(50).filter(|(_, i)| truth.contains(i)).count()
        };
        let rotated_hits = recall_for(&rotated_binary_code);
        let raw_hits = recall_for(&raw_code);
        assert_eq!(raw_hits, 0);
        assert!(rotated_hits >= 10, "rotated {rotated_hits}/15 should beat raw {raw_hits}/15");
    }
}
