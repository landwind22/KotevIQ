//! Read-only incremental local folder indexer for Heritage Search (FR-10, FR-11, FR-12, UC-03, E-08).
//!
//! Walks only folders permitted by `kotev_heritage::folders::decide`, never follows symlinks,
//! never modifies/moves/deletes any source file, records password-protected files as locked
//! without crashing, chunks via `kotev_heritage::chunking::chunk_document`, embeds via optional
//! loopback `bge-m3`, and yields cooperatively to stay lightweight on laptops.

use std::fs;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use kotev_app::ports::{DocumentParser, Embedder, IdGenerator, ParsedDocument, ParsedPage, PortErrorKind, PortResult};
use kotev_domain::ids::Uuid7;
use kotev_domain::tender::Sha256Hex;
use kotev_domain::time::UtcMillis;
use kotev_heritage::{FolderChoices, FolderDecision, chunk_document, decide};
use kotev_store::{FolderRuleKind, HeritageFolderRule, NewChunk, SourceFile, Store};
use sha2::{Digest as _, Sha256};

const MAX_LOCAL_INDEX_BYTES: u64 = 32 << 20;
const SUPPORTED_EXTENSIONS: &[&str] = &["txt", "text", "md", "markdown", "docx", "pdf", "xlsx", "pptx", "zip"];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IndexSummary {
    pub files_scanned: u32,
    pub files_indexed: u32,
    pub files_skipped_unchanged: u32,
    pub files_skipped_private: u32,
    pub files_locked: u32,
    pub chunks_written: u32,
}

/// Converts persisted local folder rules into `kotev_heritage::FolderChoices`.
pub fn folder_choices(rules: &[HeritageFolderRule]) -> FolderChoices {
    let mut choices = FolderChoices::default();
    for rule in rules {
        match rule.rule {
            FolderRuleKind::Allow => choices.select(&rule.folder_path),
            FolderRuleKind::Exclude => choices.exclude(&rule.folder_path),
        }
    }
    choices
}

struct FolderIndexer<'a> {
    store: &'a Store,
    choices: FolderChoices,
    parser: Option<&'a dyn DocumentParser>,
    embedder: Option<&'a dyn Embedder>,
    ids: &'a dyn IdGenerator,
    now: UtcMillis,
    summary: IndexSummary,
}

impl FolderIndexer<'_> {
    fn walk(&mut self, rules: &[HeritageFolderRule]) -> PortResult<()> {
        let mut stack: Vec<(Uuid7, PathBuf)> = rules
            .iter()
            .filter(|rule| rule.rule == FolderRuleKind::Allow)
            .map(|rule| (self.ids.next(), PathBuf::from(&rule.folder_path)))
            .collect();

        while let Some((folder_id, dir)) = stack.pop() {
            let Ok(dir_meta) = fs::symlink_metadata(&dir) else { continue };
            if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
                continue;
            }
            let Ok(canon) = fs::canonicalize(&dir) else { continue };
            if decide(&canon, &self.choices) != FolderDecision::Scan {
                self.summary.files_skipped_private = self.summary.files_skipped_private.saturating_add(1);
                continue;
            }
            let Ok(entries) = fs::read_dir(&canon) else { continue };
            for entry in entries.flatten() {
                let Ok(ft) = entry.file_type() else { continue };
                if ft.is_symlink() {
                    continue;
                }
                let path = entry.path();
                if ft.is_dir() {
                    if decide(&path, &self.choices) == FolderDecision::Scan {
                        stack.push((folder_id, path));
                    } else {
                        self.summary.files_skipped_private = self.summary.files_skipped_private.saturating_add(1);
                    }
                } else if ft.is_file() {
                    self.index_one_file(folder_id, &path)?;
                    if self.summary.files_scanned.is_multiple_of(8) {
                        std::thread::yield_now();
                    }
                }
            }
        }
        Ok(())
    }

    fn index_one_file(&mut self, folder_id: Uuid7, path: &Path) -> PortResult<()> {
        if decide(path, &self.choices) != FolderDecision::Scan {
            self.summary.files_skipped_private = self.summary.files_skipped_private.saturating_add(1);
            return Ok(());
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase) else {
            return Ok(());
        };
        if !SUPPORTED_EXTENSIONS.contains(&ext.as_str()) {
            return Ok(());
        }
        let Ok(meta) = fs::symlink_metadata(path) else { return Ok(()) };
        if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > MAX_LOCAL_INDEX_BYTES {
            return Ok(());
        }
        self.summary.files_scanned = self.summary.files_scanned.saturating_add(1);
        let path_str = path.to_string_lossy();
        let modified_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .and_then(|d| i64::try_from(d.as_millis()).ok())
            .unwrap_or(0);
        let size_i64 = i64::try_from(meta.len()).unwrap_or(i64::MAX);
        if self.store.indexed_file_stamp(&path_str)? == Some((modified_ms, size_i64)) {
            self.summary.files_skipped_unchanged = self.summary.files_skipped_unchanged.saturating_add(1);
            return Ok(());
        }
        let modified_at = UtcMillis::new(modified_ms).unwrap_or(self.now);

        let parsed = match parse_local_file(path, &ext, self.parser) {
            ParseOutcome::Parsed(doc) => doc,
            ParseOutcome::Locked => {
                self.store.record_locked_file(
                    self.ids.next(),
                    &folder_id.to_string(),
                    &path_str,
                    meta.len(),
                    modified_at,
                    self.now,
                )?;
                self.summary.files_locked = self.summary.files_locked.saturating_add(1);
                return Ok(());
            }
            ParseOutcome::Skipped => return Ok(()),
        };

        let chunks = chunk_document(&parsed);
        if chunks.is_empty() {
            return Ok(());
        }
        let embeddings: Vec<Option<Vec<f32>>> = if let Some(client) = self.embedder {
            let refs: Vec<&str> = chunks.iter().map(|c| c.text.as_str()).collect();
            match client.embed(&refs) {
                Ok(vecs) if vecs.len() == chunks.len() => vecs.into_iter().map(Some).collect(),
                _ => vec![None; chunks.len()],
            }
        } else {
            vec![None; chunks.len()]
        };

        let new_chunks: Vec<NewChunk<'_>> = chunks
            .iter()
            .zip(embeddings.iter())
            .map(|(chunk, emb)| NewChunk {
                page: Some(chunk.page),
                heading_path: &chunk.heading_path,
                text: &chunk.text,
                embedding: emb.as_deref(),
            })
            .collect();
        let file_id = self.ids.next();
        let source = SourceFile { file_id, folder_id, path, sha256: &parsed.sha256, size: meta.len(), modified_at };
        let written = self.store.index_file(&source, &new_chunks)?;
        self.summary.files_indexed = self.summary.files_indexed.saturating_add(1);
        self.summary.chunks_written =
            self.summary.chunks_written.saturating_add(u32::try_from(written.len()).unwrap_or(u32::MAX));
        Ok(())
    }
}

/// Walks every allowed folder incrementally and read-only, indexing into `store`.
pub fn index_selected_folders(
    store: &Store,
    rules: &[HeritageFolderRule],
    parser: Option<&dyn DocumentParser>,
    embedder: Option<&dyn Embedder>,
    ids: &dyn IdGenerator,
    now: UtcMillis,
) -> PortResult<IndexSummary> {
    let mut indexer = FolderIndexer {
        store,
        choices: folder_choices(rules),
        parser,
        embedder,
        ids,
        now,
        summary: IndexSummary::default(),
    };
    indexer.walk(rules)?;
    Ok(indexer.summary)
}

enum ParseOutcome {
    Parsed(ParsedDocument),
    Locked,
    Skipped,
}

fn parse_local_file(path: &Path, ext: &str, parser: Option<&dyn DocumentParser>) -> ParseOutcome {
    if let Some(worker) = parser {
        if let Ok(report) = worker.preflight(path)
            && report.password_protected
        {
            return ParseOutcome::Locked;
        }
        return match worker.parse(path) {
            Ok(doc) => ParseOutcome::Parsed(doc),
            Err(err) if err.kind == PortErrorKind::Denied => ParseOutcome::Locked,
            Err(_) => ParseOutcome::Skipped,
        };
    }
    if !matches!(ext, "txt" | "text" | "md" | "markdown") {
        return ParseOutcome::Skipped;
    }
    let Ok(bytes) = fs::read(path) else { return ParseOutcome::Skipped };
    let Ok(text) = String::from_utf8(bytes.clone()) else { return ParseOutcome::Skipped };
    let Ok(sha256) = Sha256Hex::parse(&hex::encode(Sha256::digest(&bytes))) else {
        return ParseOutcome::Skipped;
    };
    let pages = text
        .split('\u{c}')
        .enumerate()
        .filter_map(|(idx, page)| {
            let num = NonZeroU32::new(u32::try_from(idx + 1).ok()?)?;
            Some(ParsedPage { number: num, text: page.to_owned(), heading_path: Vec::new(), ocr_used: false })
        })
        .collect();
    ParseOutcome::Parsed(ParsedDocument { sha256, pages })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]
mod tests {
    use std::sync::Arc;

    use kotev_domain::time::UtcMillis;
    use kotev_store::{FolderRuleKind, HeritageFolderRule, Store};
    use kotev_testkit::fakes::{FakeDigest, SeqIds};

    use super::*;

    #[test]
    fn fr_11_and_uc_03_walker_indexes_allowed_folders_skips_private_and_is_incremental() {
        let root = tempfile::tempdir().unwrap();
        let allowed = root.path().join("Projects");
        let personal = allowed.join("Personal Banking");
        fs::create_dir_all(&personal).unwrap();
        fs::write(allowed.join("iso_9001.md"), "Valid ISO 9001 quality management certificate.").unwrap();
        fs::write(personal.join("statement.txt"), "Private bank account statement.").unwrap();

        let store = Store::open_in_memory(Arc::new(FakeDigest)).unwrap();
        let now = UtcMillis::new(1_800_000_000_000).unwrap();
        let rules = vec![HeritageFolderRule {
            folder_path: fs::canonicalize(&allowed).unwrap().to_string_lossy().into_owned(),
            rule: FolderRuleKind::Allow,
            updated_at: now,
        }];
        let ids = SeqIds::from(1);
        let first = index_selected_folders(&store, &rules, None, None, &ids, now).unwrap();
        assert_eq!(first.files_indexed, 1);
        assert_eq!(first.files_skipped_private, 1);
        assert_eq!(first.chunks_written, 1);

        let second = index_selected_folders(&store, &rules, None, None, &ids, now).unwrap();
        assert_eq!(second.files_indexed, 0);
        assert_eq!(second.files_skipped_unchanged, 1);
    }

    #[cfg(unix)]
    #[test]
    fn fr_11_walker_refuses_symlink_roots_and_symlink_files() {
        use std::os::unix::fs::symlink;

        let root = tempfile::tempdir().unwrap();
        let outside = root.path().join("OutsideSecret");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("secret.md"), "Outside secret text.").unwrap();
        let linked_root = root.path().join("LinkedProjects");
        symlink(&outside, &linked_root).unwrap();

        let store = Store::open_in_memory(Arc::new(FakeDigest)).unwrap();
        let now = UtcMillis::new(1_800_000_000_000).unwrap();
        let rules = vec![HeritageFolderRule {
            folder_path: linked_root.to_string_lossy().into_owned(),
            rule: FolderRuleKind::Allow,
            updated_at: now,
        }];
        let summary = index_selected_folders(&store, &rules, None, None, &SeqIds::from(10), now).unwrap();
        assert_eq!(summary.files_indexed, 0);
        assert_eq!(summary.files_scanned, 0);
    }
}
