//! Read-only incremental local folder indexer for Heritage Search (FR-10, FR-11, FR-12, UC-03, E-08).
//!
//! Walks only folders permitted by `kotev_heritage::folders::decide`, never follows symlinks,
//! enforces bounded depth and file count per pass, persists stable folder IDs, prunes deleted
//! files on clean walks, sub-batches embeddings for `bge-m3` token budgets, and writes chunks in
//! batched SQLCipher transactions. The index holds what the files show now: a file that no rule
//! allows, or that can no longer be read, leaves it (ADR-0084).

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::ErrorKind;
use std::num::NonZeroU32;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, UNIX_EPOCH};

use kotev_app::ports::{DocumentParser, Embedder, IdGenerator, ParsedDocument, ParsedPage, PortErrorKind, PortResult};
use kotev_domain::ids::Uuid7;
use kotev_domain::tender::{PageNo, Sha256Hex};
use kotev_domain::time::UtcMillis;
use kotev_heritage::{FolderChoices, FolderDecision, chunk_document, decide, lies_in};
use kotev_store::{FolderRuleKind, HeritageFolderRule, NewChunk, NewOcrRun, SourceFile, Store};
use kotev_worker_client::UNSUPPORTED_FORMAT;
use sha2::{Digest as _, Sha256};

const MAX_LOCAL_INDEX_BYTES: u64 = 32 << 20;
const MAX_DEPTH: usize = 32;
const MAX_FILES_PER_PASS: u32 = 10_000;
const SQLITE_BATCH_FILES: usize = 25;
const EMBED_MAX_CHUNKS: usize = 8;
const EMBED_MAX_CHARS: usize = 6_000;
const FILL_MAX_CHUNKS: u32 = 256;
const SUPPORTED_EXTENSIONS: &[&str] =
    &["txt", "text", "md", "markdown", "docx", "pdf", "xlsx", "pptx", "zip", "png", "jpg", "jpeg", "tif", "tiff"];

/// True when a Linux battery reports Discharging, so background indexing can pause (UC-03).
pub fn indexing_paused_on_battery() -> bool {
    let Ok(entries) = fs::read_dir("/sys/class/power_supply") else { return false };
    for entry in entries.flatten() {
        let dir = entry.path();
        let Ok(status) = fs::read_to_string(dir.join("status")) else { continue };
        let kind = fs::read_to_string(dir.join("type")).ok();
        if power_supply_pauses(kind.as_deref(), status.trim()) {
            return true;
        }
    }
    false
}

fn power_supply_pauses(kind: Option<&str>, status: &str) -> bool {
    let is_battery = kind.is_none_or(|k| k.trim().eq_ignore_ascii_case("Battery"));
    is_battery && status.eq_ignore_ascii_case("Discharging")
}

#[derive(Debug, Clone, Copy)]
struct CpuBudget {
    max_cpu_percent: Option<u8>,
    logical_cpus: u32,
}

impl CpuBudget {
    const SLICE: Duration = Duration::from_millis(25);

    fn new(max_cpu_percent: Option<u8>) -> Self {
        let cpus = std::thread::available_parallelism()
            .ok()
            .and_then(|n| u32::try_from(n.get()).ok())
            .filter(|&n| n > 0)
            .unwrap_or(1);
        Self { max_cpu_percent: max_cpu_percent.map(|pct| pct.clamp(1, 100)), logical_cpus: cpus }
    }

    fn external_concurrency(self) -> u32 {
        self.logical_cpus.min(4)
    }

    fn rest_duration(self, work: Duration, concurrency: u32) -> Duration {
        let Some(pct) = self.max_cpu_percent else {
            return Duration::ZERO;
        };
        if work.is_zero() || pct >= 100 {
            return Duration::ZERO;
        }
        let target = f64::from(pct);
        let single_core_rest = work.as_secs_f64() * (100.0 - target) / target;
        let system_share = 100.0 * f64::from(concurrency.max(1)) / f64::from(self.logical_cpus.max(1));
        let multi_core_rest =
            if system_share > target { work.as_secs_f64() * (system_share - target) / target } else { 0.0 };
        Duration::try_from_secs_f64(single_core_rest.max(multi_core_rest)).unwrap_or(Duration::ZERO)
    }

    fn pace(self, work: Duration, concurrency: u32, stop: &dyn Fn() -> bool) -> ControlFlow<()> {
        let mut remaining = self.rest_duration(work, concurrency);
        while !remaining.is_zero() {
            if stop() {
                return ControlFlow::Break(());
            }
            let pause = remaining.min(Self::SLICE);
            std::thread::sleep(pause);
            remaining = remaining.saturating_sub(pause);
        }
        ControlFlow::Continue(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IndexSummary {
    pub files_scanned: u32,
    pub files_indexed: u32,
    pub files_skipped_unchanged: u32,
    pub files_skipped_private: u32,
    pub files_locked: u32,
    pub files_failed: u32,
    pub chunks_written: u32,
    /// The run stopped before the last file, so a later one goes on.
    pub ended_early: bool,
}

/// A file's modification time in milliseconds and its size: the file is unchanged while both are.
type Stamp = (i64, i64);

/// The worker can stop for a reason that has nothing to do with the file it reads. A file that fails this often
/// without a change is the reason itself.
const TRIES: u8 = 3;

/// The files that gave no text, such as a scan nobody can read or a damaged PDF, with the tries so far. Reading
/// one can take minutes, so a background run leaves it alone until it changes or the app starts again.
#[derive(Debug, Default)]
pub struct FilesWithoutText(Mutex<BTreeMap<PathBuf, (Stamp, u8)>>);

impl FilesWithoutText {
    pub fn forget(&self) {
        self.lock().clear();
    }

    fn holds(&self, path: &Path, stamp: Stamp) -> bool {
        self.lock().get(path).is_some_and(|(noted, tries)| *noted == stamp && *tries >= TRIES)
    }

    fn note(&self, path: &Path, stamp: Stamp) {
        self.lock().insert(path.to_path_buf(), (stamp, TRIES));
    }

    /// The text of an earlier version could not be taken out after the last try, so the next run tries again.
    fn try_once_more(&self, path: &Path) {
        if let Some((_, tries)) = self.lock().get_mut(path) {
            *tries = TRIES - 1;
        }
    }

    /// Counts one try that failed. True when it was the last one.
    fn gives_up(&self, path: &Path, stamp: Stamp) -> bool {
        let mut files = self.lock();
        let (noted, tries) = files.entry(path.to_path_buf()).or_insert((stamp, 0));
        *tries = if *noted == stamp { tries.saturating_add(1) } else { 1 };
        *noted = stamp;
        *tries >= TRIES
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<PathBuf, (Stamp, u8)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What the runs share with each other and with a change of the folder list.
#[derive(Debug, Default)]
pub struct SharedByRuns {
    pub without_text: FilesWithoutText,
    pub folder_list: Mutex<()>,
}

/// What a run obeys besides the folder rules.
#[expect(missing_debug_implementations, reason = "holds a closure")]
pub struct RunLimits<'a> {
    /// Asked before each file. True ends the run.
    pub stop: &'a dyn Fn() -> bool,
    pub without_text: &'a FilesWithoutText,
    /// Held from the look at the folder list to the write that follows it, and while a changed list takes files out.
    pub folder_list: &'a Mutex<()>,
    /// Optional wall-time duty-cycle cap in `1..=100` percent; `None` runs uncapped.
    pub max_cpu_percent: Option<u8>,
}

/// Converts persisted local folder rules into canonicalized `kotev_heritage::FolderChoices`.
pub fn folder_choices(rules: &[HeritageFolderRule]) -> FolderChoices {
    let mut choices = FolderChoices::default();
    for rule in rules {
        let canonical = fs::canonicalize(&rule.folder_path).unwrap_or_else(|_| PathBuf::from(&rule.folder_path));
        match rule.rule {
            FolderRuleKind::Allow => choices.select(&canonical),
            FolderRuleKind::Exclude => choices.exclude(&canonical),
        }
    }
    choices
}

/// Takes every file that no rule allows any more out of the index. Gives the rules, and how many files there were.
///
/// It reads the rules itself: with rules from before its turn, it would take out what a new rule has just let in.
pub fn forget_files_outside(store: &Store, folder_list: &Mutex<()>) -> PortResult<(Vec<HeritageFolderRule>, u64)> {
    let _turn = folder_list.lock().unwrap_or_else(PoisonError::into_inner);
    let rules = store.heritage_folders()?;
    let choices = folder_choices(&rules);
    let forgotten = store.remove_files_where(|path| decide(path, &choices) != FolderDecision::Scan)?;
    Ok((rules, forgotten))
}

/// A file with a password is noted without a look at the list as it is then, so a run that began under `rules` ends
/// with this.
fn forget_what_left_since(store: &Store, rules: &[HeritageFolderRule], folder_list: &Mutex<()>) -> PortResult<()> {
    if store.heritage_folders()? != rules {
        forget_files_outside(store, folder_list)?;
    }
    Ok(())
}

struct OwnedChunk {
    page: Option<PageNo>,
    heading_path: Vec<String>,
    text: String,
    goes_on: bool,
    ocr_used: bool,
    ocr_confidence: Option<u8>,
    embedding: Option<Vec<f32>>,
}

struct PendingFile {
    file_id: Uuid7,
    folder_id: Uuid7,
    path: PathBuf,
    sha256: Sha256Hex,
    size: u64,
    modified_at: UtcMillis,
    margins: String,
    chunks: Vec<OwnedChunk>,
    ocr_run: Option<NewOcrRun>,
}

/// An allowed folder that is there.
struct Root {
    folder_id: Uuid7,
    path: PathBuf,
    seen_whole: bool,
}

struct FolderIndexer<'a> {
    store: &'a Store,
    rules: Vec<HeritageFolderRule>,
    choices: FolderChoices,
    parser: Option<&'a dyn DocumentParser>,
    embedder: Option<&'a dyn Embedder>,
    ids: &'a dyn IdGenerator,
    now: UtcMillis,
    limits: &'a RunLimits<'a>,
    cpu: CpuBudget,
    active_since: Instant,
    max_files: u32,
    stopped: bool,
    pending: Vec<PendingFile>,
    summary: IndexSummary,
}

impl FolderIndexer<'_> {
    fn concurrency(&self) -> u32 {
        if self.parser.is_some() || self.embedder.is_some() { self.cpu.external_concurrency() } else { 1 }
    }

    fn pace_active(&mut self, min_rest: Duration) -> ControlFlow<()> {
        let work = self.active_since.elapsed();
        let concurrency = self.concurrency();
        if self.cpu.rest_duration(work, concurrency) < min_rest {
            return ControlFlow::Continue(());
        }
        let flow = self.cpu.pace(work, concurrency, self.limits.stop);
        self.active_since = Instant::now();
        if flow.is_break() {
            self.stopped = true;
            self.summary.ended_early = true;
        }
        flow
    }

    fn is_over(&mut self) -> bool {
        let stop_now = (self.limits.stop)();
        self.stopped |= stop_now;
        self.summary.ended_early |= stop_now || self.summary.files_scanned >= self.max_files;
        self.summary.ended_early
    }

    fn walk(&mut self) {
        let mut roots: Vec<Root> = Vec::new();
        let mut out_of_reach: Vec<PathBuf> = Vec::new();
        for rule in self.rules.iter().filter(|r| r.rule == FolderRuleKind::Allow) {
            let given = Path::new(&rule.folder_path);
            let place = fs::symlink_metadata(given).and_then(|meta| Ok((meta, fs::canonicalize(given)?)));
            let (meta, path) = match place {
                Ok(place) => place,
                Err(gone) if gone.kind() == ErrorKind::NotFound => continue,
                Err(_) => {
                    out_of_reach.push(given.to_path_buf());
                    continue;
                }
            };
            if meta.file_type().is_symlink() || !meta.is_dir() {
                continue;
            }
            if decide(&path, &self.choices) == FolderDecision::Scan {
                roots.push(Root { folder_id: resolve_folder_id(rule), path, seen_whole: false });
            } else {
                self.summary.files_skipped_private = self.summary.files_skipped_private.saturating_add(1);
            }
        }
        let mut seen = BTreeSet::new();
        for root in &mut roots {
            if self.is_over() {
                break;
            }
            root.seen_whole = self.walk_root(root, &mut seen);
            self.flush_pending();
        }
        // By place, not by folder ID: two rules can cover one file, and its row names only one of them. A folder can
        // also lie in one that is left out inside another, so only a run through all that hold a file can miss it.
        let _ = self.store.remove_files_where(|path| {
            let mut holding = roots.iter().filter(|root| lies_in(path, &root.path)).peekable();
            holding.peek().is_some()
                && holding.all(|root| root.seen_whole)
                && !out_of_reach.iter().any(|root| lies_in(path, root))
                && !seen.contains(path)
        });
    }

    /// True when this read every folder under `root` that the rules allow.
    fn walk_root(&mut self, root: &Root, seen: &mut BTreeSet<PathBuf>) -> bool {
        let mut seen_whole = true;
        let mut stack: Vec<(PathBuf, usize)> = vec![(root.path.clone(), 0)];
        while let Some((dir, depth)) = stack.pop() {
            let Ok(entries) = fs::read_dir(&dir) else {
                seen_whole = false;
                continue;
            };
            for entry in entries.flatten() {
                if self.is_over() {
                    return false;
                }
                let Ok(ft) = entry.file_type() else { continue };
                if ft.is_symlink() {
                    continue;
                }
                let path = entry.path();
                if ft.is_dir() {
                    if depth >= MAX_DEPTH {
                        seen_whole = false;
                    } else if decide(&path, &self.choices) == FolderDecision::Scan {
                        stack.push((path, depth + 1));
                    } else {
                        self.summary.files_skipped_private = self.summary.files_skipped_private.saturating_add(1);
                    }
                } else if ft.is_file() {
                    seen.insert(path.clone());
                    if self.index_one_file(root.folder_id, &path).is_err() {
                        self.summary.files_failed = self.summary.files_failed.saturating_add(1);
                    }
                }
                if self.pace_active(Duration::from_millis(5)).is_break() {
                    return false;
                }
            }
        }
        seen_whole
    }

    /// Somebody can change the list during a run. What it leaves out now is not saved, and not read from here on.
    fn follow_the_rules(&mut self) {
        if let Ok(rules) = self.store.heritage_folders()
            && rules != self.rules
        {
            self.choices = folder_choices(&rules);
            self.rules = rules;
            self.pending.retain(|file| decide(&file.path, &self.choices) == FolderDecision::Scan);
        }
    }

    fn flush_pending(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let limits = self.limits;
        let _turn = limits.folder_list.lock().unwrap_or_else(PoisonError::into_inner);
        self.follow_the_rules();
        if self.pending.is_empty() {
            return;
        }
        let batch = std::mem::take(&mut self.pending);
        let chunk_vecs: Vec<Vec<NewChunk<'_>>> = batch
            .iter()
            .map(|pf| {
                pf.chunks
                    .iter()
                    .map(|c| NewChunk {
                        page: c.page,
                        heading_path: &c.heading_path,
                        text: &c.text,
                        goes_on: c.goes_on,
                        ocr_used: c.ocr_used,
                        ocr_confidence: c.ocr_confidence,
                        embedding: c.embedding.as_deref(),
                    })
                    .collect()
            })
            .collect();
        let pairs: Vec<(SourceFile<'_>, &[NewChunk<'_>], Option<&NewOcrRun>)> = batch
            .iter()
            .zip(chunk_vecs.iter())
            .map(|(pf, chunks)| {
                (
                    SourceFile {
                        file_id: pf.file_id,
                        folder_id: pf.folder_id,
                        path: &pf.path,
                        sha256: &pf.sha256,
                        size: pf.size,
                        modified_at: pf.modified_at,
                        margins: &pf.margins,
                    },
                    chunks.as_slice(),
                    pf.ocr_run.as_ref(),
                )
            })
            .collect();
        match self.store.index_files_batch_with_ocr(&pairs) {
            Ok(written) => {
                self.summary.files_indexed =
                    self.summary.files_indexed.saturating_add(u32::try_from(written.len()).unwrap_or(u32::MAX));
                let chunks_count: usize = written.iter().map(Vec::len).sum();
                self.summary.chunks_written =
                    self.summary.chunks_written.saturating_add(u32::try_from(chunks_count).unwrap_or(u32::MAX));
            }
            Err(_) => {
                for (source, chunks, ocr_run) in &pairs {
                    match self.store.index_files_batch_with_ocr(&[(*source, *chunks, *ocr_run)]) {
                        Ok(written) => {
                            self.summary.files_indexed = self.summary.files_indexed.saturating_add(1);
                            let count: usize = written.iter().map(Vec::len).sum();
                            self.summary.chunks_written =
                                self.summary.chunks_written.saturating_add(u32::try_from(count).unwrap_or(u32::MAX));
                        }
                        Err(_) => {
                            self.summary.files_failed = self.summary.files_failed.saturating_add(1);
                        }
                    }
                }
            }
        }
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
            return self.forget_text(path);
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
        let stamp = (modified_ms, size_i64);
        if self.store.indexed_file_stamp(&path_str)? == Some(stamp) || self.limits.without_text.holds(path, stamp) {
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
            ParseOutcome::NoText => {
                return self.forget_text_of(path, stamp);
            }
            ParseOutcome::NotNow => {
                self.summary.files_failed = self.summary.files_failed.saturating_add(1);
                if !self.limits.without_text.gives_up(path, stamp) {
                    return Ok(());
                }
                return self.forget_text(path).inspect_err(|_| self.limits.without_text.try_once_more(path));
            }
        };

        let chunks = chunk_document(&parsed);
        if chunks.is_empty() {
            return self.forget_text_of(path, stamp);
        }
        let texts: Vec<&str> = chunks.iter().map(|chunk| chunk.text.as_str()).collect();
        let embeddings = embed_sub_batched(self.embedder, &texts, self.limits.stop);
        let owned_chunks: Vec<OwnedChunk> = chunks
            .into_iter()
            .zip(embeddings)
            .map(|(chunk, embedding)| OwnedChunk {
                page: Some(chunk.page),
                heading_path: chunk.heading_path,
                text: chunk.text,
                goes_on: chunk.goes_on,
                ocr_used: chunk.ocr_used,
                ocr_confidence: chunk.ocr_confidence,
                embedding,
            })
            .collect();
        let file_id = self.ids.next();
        let ocr_run = parsed.ocr_provenance.as_ref().map(|prov| {
            ocr_run_for_parsed(self.ids.next(), file_id, &parsed.sha256, parsed.pages.len(), prov, self.now)
        });

        self.pending.push(PendingFile {
            file_id,
            folder_id,
            path: path.to_path_buf(),
            sha256: parsed.sha256,
            size: meta.len(),
            modified_at,
            margins: parsed.margins,
            chunks: owned_chunks,
            ocr_run,
        });
        if self.pending.len() >= SQLITE_BATCH_FILES {
            self.flush_pending();
        }
        Ok(())
    }

    /// The file is left alone from here on, but only once the text of an earlier version is out of the index.
    fn forget_text_of(&self, path: &Path, stamp: Stamp) -> PortResult<()> {
        self.forget_text(path)?;
        self.limits.without_text.note(path, stamp);
        Ok(())
    }

    /// The index may hold the text of an earlier version, which the file does not show any more.
    fn forget_text(&self, path: &Path) -> PortResult<()> {
        self.store.remove_path(path)
    }
}

fn ocr_run_for_parsed(
    run_id: Uuid7,
    file_id: Uuid7,
    doc_sha256: &Sha256Hex,
    pages_total: usize,
    prov: &kotev_app::ports::OcrProvenance,
    created_at: UtcMillis,
) -> NewOcrRun {
    NewOcrRun {
        run_id,
        tender_id: None,
        doc_id: None,
        source_file_id: Some(file_id),
        doc_sha256: doc_sha256.clone(),
        engine: prov.engine.clone(),
        model_manifest_sha256: prov.model_manifest_sha256.clone(),
        languages: prov.languages.clone(),
        pages_total: u32::try_from(pages_total).unwrap_or(u32::MAX),
        pages_ocr: prov.pages_ocr,
        mean_confidence: prov.mean_confidence,
        min_confidence: prov.min_confidence,
        created_at,
    }
}

fn resolve_folder_id(rule: &HeritageFolderRule) -> Uuid7 {
    if let Some(id) = rule.folder_id.as_deref().and_then(|raw| raw.parse::<Uuid7>().ok()) {
        return id;
    }
    let digest = Sha256::digest(rule.folder_path.as_bytes());
    let mut rand = [0u8; 10];
    rand.copy_from_slice(&digest[6..16]);
    let ts_ms = u64::from_be_bytes([0, 0, digest[0], digest[1], digest[2], digest[3], digest[4], digest[5]]);
    Uuid7::from_parts(ts_ms, &rand)
}

fn embed_sub_batched(
    embedder: Option<&dyn Embedder>,
    chunks: &[&str],
    stop: &dyn Fn() -> bool,
) -> Vec<Option<Vec<f32>>> {
    let Some(client) = embedder else {
        return vec![None; chunks.len()];
    };
    let mut out = vec![None; chunks.len()];
    let mut start = 0;
    while start < chunks.len() {
        if stop() {
            break;
        }
        let mut end = start;
        let mut chars = 0usize;
        while end < chunks.len() && end - start < EMBED_MAX_CHUNKS {
            let len = chunks[end].len();
            if end > start && chars.saturating_add(len) > EMBED_MAX_CHARS {
                break;
            }
            chars = chars.saturating_add(len);
            end += 1;
        }
        let batch = &chunks[start..end];
        if let Ok(vecs) = client.embed(batch)
            && vecs.len() == batch.len()
        {
            for (offset, vec) in vecs.into_iter().enumerate() {
                out[start + offset] = Some(vec);
            }
        }
        start = end;
    }
    out
}

/// Walks every allowed folder incrementally and read-only, indexing into `store`.
pub fn index_selected_folders(
    store: &Store,
    parser: Option<&dyn DocumentParser>,
    embedder: Option<&dyn Embedder>,
    ids: &dyn IdGenerator,
    now: UtcMillis,
    limits: &RunLimits<'_>,
) -> PortResult<IndexSummary> {
    index_selected_folders_capped(store, parser, embedder, ids, now, limits, MAX_FILES_PER_PASS)
}

fn index_selected_folders_capped(
    store: &Store,
    parser: Option<&dyn DocumentParser>,
    embedder: Option<&dyn Embedder>,
    ids: &dyn IdGenerator,
    now: UtcMillis,
    limits: &RunLimits<'_>,
    max_files: u32,
) -> PortResult<IndexSummary> {
    let active_since = Instant::now();
    let rules = store.heritage_folders()?;
    let mut indexer = FolderIndexer {
        store,
        choices: folder_choices(&rules),
        rules: rules.clone(),
        parser,
        embedder,
        ids,
        now,
        limits,
        cpu: CpuBudget::new(limits.max_cpu_percent),
        active_since,
        max_files,
        stopped: false,
        pending: Vec::with_capacity(SQLITE_BATCH_FILES),
        summary: IndexSummary::default(),
    };
    indexer.walk();
    forget_what_left_since(store, &rules, limits.folder_list)?;
    if !indexer.stopped {
        if (limits.stop)() {
            indexer.stopped = true;
            indexer.summary.ended_early = true;
        } else {
            let _ = indexer.pace_active(Duration::ZERO);
        }
    }
    let mut summary = indexer.summary;
    if !indexer.stopped
        && let Some(embedder) = embedder
    {
        if (limits.stop)() {
            summary.ended_early = true;
        } else {
            summary.ended_early |= fill_missing_vectors(store, embedder, limits)?.is_break();
        }
    }
    Ok(summary)
}

fn fill_missing_vectors(store: &Store, embedder: &dyn Embedder, limits: &RunLimits<'_>) -> PortResult<ControlFlow<()>> {
    let cpu = CpuBudget::new(limits.max_cpu_percent);
    let waiting = store.chunks_without_vectors(FILL_MAX_CHUNKS)?;
    for batch in waiting.chunks(EMBED_MAX_CHUNKS) {
        if (limits.stop)() {
            return Ok(ControlFlow::Break(()));
        }
        let started = Instant::now();
        let texts: Vec<&str> = batch.iter().map(|(_, text)| text.as_str()).collect();
        let vectors = embed_sub_batched(Some(embedder), &texts, limits.stop);
        let answered: Vec<(i64, Vec<f32>)> =
            batch.iter().zip(vectors).filter_map(|((rowid, _), vector)| Some((*rowid, vector?))).collect();
        store.add_chunk_vectors(&answered)?;
        if (limits.stop)() {
            return Ok(ControlFlow::Break(()));
        }
        if cpu.pace(started.elapsed(), cpu.external_concurrency(), limits.stop).is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if answered.is_empty() {
            break;
        }
    }
    Ok(ControlFlow::Continue(()))
}

/// Re-indexes one changed file when it sits in an allowed folder (E-08).
pub fn index_changed_file(
    store: &Store,
    parser: Option<&dyn DocumentParser>,
    embedder: Option<&dyn Embedder>,
    ids: &dyn IdGenerator,
    now: UtcMillis,
    folder_list: &Mutex<()>,
    path: &Path,
) -> PortResult<IndexSummary> {
    // The file has just changed, so what an earlier version of it gave says nothing.
    let limits =
        RunLimits { stop: &|| false, without_text: &FilesWithoutText::default(), folder_list, max_cpu_percent: None };
    let rules = store.heritage_folders()?;
    let mut indexer = FolderIndexer {
        store,
        choices: folder_choices(&rules),
        rules: rules.clone(),
        parser,
        embedder,
        ids,
        now,
        limits: &limits,
        cpu: CpuBudget::new(None),
        active_since: Instant::now(),
        max_files: MAX_FILES_PER_PASS,
        stopped: false,
        pending: Vec::with_capacity(1),
        summary: IndexSummary::default(),
    };
    let canon = match fs::canonicalize(path) {
        Ok(canon) => canon,
        // The watcher joins the name to a folder that is canonical already, so this is the path the index knows.
        Err(gone) if gone.kind() == ErrorKind::NotFound => {
            store.remove_path(path)?;
            return Ok(indexer.summary);
        }
        Err(_) => return Ok(indexer.summary),
    };
    for rule in rules.iter().filter(|r| r.rule == FolderRuleKind::Allow) {
        let Ok(root) = fs::canonicalize(&rule.folder_path) else { continue };
        if canon.starts_with(&root) {
            indexer.index_one_file(resolve_folder_id(rule), &canon)?;
            indexer.flush_pending();
            break;
        }
    }
    forget_what_left_since(store, &rules, folder_list)?;
    Ok(indexer.summary)
}

enum ParseOutcome {
    Parsed(ParsedDocument),
    Locked,
    /// The file was read, and there is nothing to find in it.
    NoText,
    /// Nobody can tell yet: the worker stopped, or another program holds the file.
    NotNow,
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
            // The worker says the same of a damaged file and of one that it could not open. Without the parser for a
            // format, it knows nothing about the file at all.
            Err(err) if err.kind == PortErrorKind::Invalid && err != UNSUPPORTED_FORMAT && File::open(path).is_ok() => {
                ParseOutcome::NoText
            }
            Err(_) => ParseOutcome::NotNow,
        };
    }
    if !matches!(ext, "txt" | "text" | "md" | "markdown") {
        return ParseOutcome::NotNow;
    }
    let Ok(bytes) = fs::read(path) else { return ParseOutcome::NotNow };
    let Ok(sha256) = Sha256Hex::parse(&hex::encode(Sha256::digest(&bytes))) else {
        return ParseOutcome::NotNow;
    };
    let Ok(text) = String::from_utf8(bytes) else { return ParseOutcome::NoText };
    let pages = text
        .split('\u{c}')
        .enumerate()
        .filter_map(|(idx, page)| {
            let num = NonZeroU32::new(u32::try_from(idx + 1).ok()?)?;
            Some(ParsedPage {
                number: num,
                text: page.to_owned(),
                heading_path: Vec::new(),
                ocr_used: false,
                ocr_confidence: None,
                page_kind: kotev_app::ports::PageKind::Native,
                blocks: Vec::new(),
            })
        })
        .collect();
    ParseOutcome::Parsed(ParsedDocument { sha256, pages, margins: String::new(), ocr_provenance: None })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]
mod tests {
    use std::sync::Arc;

    use kotev_domain::time::UtcMillis;
    use kotev_store::{FolderRuleKind, Store};
    use kotev_testkit::fakes::{FakeDigest, SeqIds};

    use super::*;

    #[test]
    fn uc_03_indexing_pauses_when_the_battery_status_is_discharging() {
        assert!(power_supply_pauses(Some("Battery"), "Discharging"));
        assert!(power_supply_pauses(None, "Discharging"));
        assert!(!power_supply_pauses(Some("Mains"), "Discharging"));
        assert!(!power_supply_pauses(Some("USB"), "Discharging"));
        assert!(!power_supply_pauses(Some("Battery"), "Charging"));
        assert!(!power_supply_pauses(Some("Battery"), "Full"));
    }

    #[test]
    fn uc_03_fill_missing_vectors_stops_early_when_stop_signal_fires() {
        let store = Store::open_in_memory(Arc::new(FakeDigest)).unwrap();
        let now = UtcMillis::new(1_800_000_000_000).unwrap();
        let ids = SeqIds::from(1);
        let root = tempfile::tempdir().unwrap();
        for n in 0..20 {
            fs::write(root.path().join(format!("c-{n}.md")), "ISO 9001 quality management.").unwrap();
        }
        let folder = fs::canonicalize(root.path()).unwrap().to_string_lossy().into_owned();
        store.save_heritage_folder_with_id(Some(&ids.next().to_string()), &folder, FolderRuleKind::Allow, now).unwrap();
        let without_text = FilesWithoutText::default();
        let limits = RunLimits {
            stop: &|| false,
            without_text: &without_text,
            folder_list: &Mutex::default(),
            max_cpu_percent: None,
        };
        index_selected_folders(&store, None, None, &ids, now, &limits).unwrap();
        let model = Model { answers: true, asked: 0.into() };
        let stop_after_one = RunLimits {
            stop: &|| model.asked.load(std::sync::atomic::Ordering::Relaxed) >= 1,
            without_text: &without_text,
            folder_list: &Mutex::default(),
            max_cpu_percent: None,
        };
        assert!(fill_missing_vectors(&store, &model, &stop_after_one).unwrap().is_break());
        assert_eq!(model.asked.load(std::sync::atomic::Ordering::Relaxed), 1);
        assert_eq!(store.chunks_without_vectors(100).unwrap().len(), 12);
    }

    #[test]
    fn uc_03_embed_sub_batched_stops_before_next_request_and_backfill_paces_failures() {
        struct SlowFail;
        impl Embedder for SlowFail {
            fn embed(&self, _: &[&str]) -> PortResult<Vec<Vec<f32>>> {
                std::thread::sleep(Duration::from_millis(25));
                Err(kotev_app::ports::PortError::new(kotev_app::ports::PortErrorKind::Unavailable, "timeout"))
            }
        }
        let model = Model { answers: true, asked: 0.into() };
        let cjk = "中".repeat(1_200);
        let chunks: Vec<&str> = vec![cjk.as_str(); 4];
        let out =
            embed_sub_batched(Some(&model), &chunks, &|| model.asked.load(std::sync::atomic::Ordering::Relaxed) >= 1);
        assert_eq!(model.asked.load(std::sync::atomic::Ordering::Relaxed), 1);
        assert_eq!(out.iter().filter(|v| v.is_some()).count(), 1);
        let store = Store::open_in_memory(Arc::new(FakeDigest)).unwrap();
        let now = UtcMillis::new(1_800_000_000_000).unwrap();
        let ids = SeqIds::from(1);
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("f.md"), "ISO 9001 quality management.").unwrap();
        let folder = fs::canonicalize(root.path()).unwrap().to_string_lossy().into_owned();
        store.save_heritage_folder_with_id(Some(&ids.next().to_string()), &folder, FolderRuleKind::Allow, now).unwrap();
        let without_text = FilesWithoutText::default();
        let uncapped = RunLimits {
            stop: &|| false,
            without_text: &without_text,
            folder_list: &Mutex::default(),
            max_cpu_percent: None,
        };
        index_selected_folders(&store, None, None, &ids, now, &uncapped).unwrap();
        let capped = RunLimits {
            stop: &|| false,
            without_text: &without_text,
            folder_list: &Mutex::default(),
            max_cpu_percent: Some(15),
        };
        let started = Instant::now();
        assert!(fill_missing_vectors(&store, &SlowFail, &capped).unwrap().is_continue());
        assert!(started.elapsed() >= Duration::from_millis(120), "elapsed {:?}", started.elapsed());
    }

    #[test]
    fn uc_03_cpu_budget_preserves_full_rest_interval() {
        let budget = CpuBudget::new(Some(15));
        assert!(budget.rest_duration(Duration::from_secs(3), 1) >= Duration::from_secs(16));
    }

    #[test]
    fn uc_03_file_limit_still_backfills_missing_vectors() {
        let store = Store::open_in_memory(Arc::new(FakeDigest)).unwrap();
        let now = UtcMillis::new(1_800_000_000_000).unwrap();
        let ids = SeqIds::from(1);
        let root = tempfile::tempdir().unwrap();
        for n in 0..2 {
            fs::write(root.path().join(format!("c-{n}.md")), "ISO 9001 quality management.").unwrap();
        }
        let folder = fs::canonicalize(root.path()).unwrap().to_string_lossy().into_owned();
        store.save_heritage_folder_with_id(Some(&ids.next().to_string()), &folder, FolderRuleKind::Allow, now).unwrap();
        let without_text = FilesWithoutText::default();
        let limits = RunLimits {
            stop: &|| false,
            without_text: &without_text,
            folder_list: &Mutex::default(),
            max_cpu_percent: None,
        };
        index_selected_folders(&store, None, None, &ids, now, &limits).unwrap();
        assert_eq!(store.chunks_without_vectors(10).unwrap().len(), 2);

        let model = Model { answers: true, asked: 0.into() };
        let capped = index_selected_folders_capped(&store, None, Some(&model), &ids, now, &limits, 1).unwrap();
        assert!(capped.ended_early);
        assert_eq!(store.chunks_without_vectors(10).unwrap(), []);
        assert_eq!(model.asked.load(std::sync::atomic::Ordering::Relaxed), 1);

        fs::write(root.path().join("c-2.md"), "ISO 14001 environmental plan.").unwrap();
        index_selected_folders(&store, None, None, &ids, now, &limits).unwrap();
        let cancelled = RunLimits {
            stop: &|| true,
            without_text: &without_text,
            folder_list: &Mutex::default(),
            max_cpu_percent: None,
        };
        let stopped = index_selected_folders_capped(&store, None, Some(&model), &ids, now, &cancelled, 1).unwrap();
        assert!(stopped.ended_early);
        assert_eq!(store.chunks_without_vectors(10).unwrap().len(), 1);
    }

    #[test]
    fn uc_03_cpu_budget_aborts_sleep_promptly_on_stop() {
        let budget = CpuBudget::new(Some(15));
        let stop_flag = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(30));
                stop_flag.store(true, std::sync::atomic::Ordering::Relaxed);
            });
            let started = Instant::now();
            let stopped =
                budget.pace(Duration::from_millis(200), 1, &|| stop_flag.load(std::sync::atomic::Ordering::Relaxed));
            assert!(stopped.is_break());
            assert!(started.elapsed() < Duration::from_millis(200), "elapsed {:?}", started.elapsed());
        });
    }

    #[test]
    fn fr_11_and_uc_03_walker_indexes_allowed_folders_skips_private_prunes_deleted_and_is_incremental() {
        let root = tempfile::tempdir().unwrap();
        let allowed = root.path().join("Projects");
        let personal = allowed.join("Personal Banking");
        fs::create_dir_all(&personal).unwrap();
        let cert_path = allowed.join("iso_9001.md");
        fs::write(&cert_path, "Valid ISO 9001 quality management certificate.").unwrap();
        fs::write(personal.join("statement.txt"), "Private bank account statement.").unwrap();

        let store = Store::open_in_memory(Arc::new(FakeDigest)).unwrap();
        let now = UtcMillis::new(1_800_000_000_000).unwrap();
        let ids = SeqIds::from(1);
        let folder_id = ids.next().to_string();
        let folder = fs::canonicalize(&allowed).unwrap().to_string_lossy().into_owned();
        store.save_heritage_folder_with_id(Some(&folder_id), &folder, FolderRuleKind::Allow, now).unwrap();
        let without_text = FilesWithoutText::default();
        let limits = RunLimits {
            stop: &|| false,
            without_text: &without_text,
            folder_list: &Mutex::default(),
            max_cpu_percent: None,
        };
        let first = index_selected_folders(&store, None, None, &ids, now, &limits).unwrap();
        assert_eq!(first.files_indexed, 1);
        assert_eq!(first.files_skipped_private, 1);
        assert_eq!(first.chunks_written, 1);
        assert_eq!(first.files_failed, 0);

        let second = index_selected_folders(&store, None, None, &ids, now, &limits).unwrap();
        assert_eq!(second.files_indexed, 0);
        assert_eq!(second.files_skipped_unchanged, 1);

        fs::remove_file(&cert_path).unwrap();
        let third = index_selected_folders(&store, None, None, &ids, now, &limits).unwrap();
        assert_eq!(third.files_indexed, 0);
        let canon_cert = fs::canonicalize(&allowed).unwrap().join("iso_9001.md");
        assert!(store.indexed_file_stamp(&canon_cert.to_string_lossy()).unwrap().is_none());
    }

    struct Model {
        answers: bool,
        asked: std::sync::atomic::AtomicU32,
    }

    impl Embedder for Model {
        fn embed(&self, texts: &[&str]) -> PortResult<Vec<Vec<f32>>> {
            self.asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if self.answers {
                Ok(vec![vec![0.5; kotev_store::EMBEDDING_DIM]; texts.len()])
            } else {
                Err(kotev_app::ports::PortError::new(kotev_app::ports::PortErrorKind::Unavailable, "model"))
            }
        }
    }

    #[test]
    fn fr_11_text_read_before_the_local_model_was_ready_gets_its_vectors_on_a_later_pass() {
        let model = |answers| Model { answers, asked: 0.into() };
        let asked = |model: &Model| model.asked.load(std::sync::atomic::Ordering::Relaxed);
        let root = tempfile::tempdir().unwrap();
        for n in 0..20 {
            fs::write(root.path().join(format!("iso_{n}.md")), "Valid quality and safety certificate.").unwrap();
        }
        let store = Store::open_in_memory(Arc::new(FakeDigest)).unwrap();
        let now = UtcMillis::new(1_800_000_000_000).unwrap();
        let ids = SeqIds::from(1);
        let folder = fs::canonicalize(root.path()).unwrap().to_string_lossy().into_owned();
        store.save_heritage_folder_with_id(Some(&ids.next().to_string()), &folder, FolderRuleKind::Allow, now).unwrap();
        let without_text = FilesWithoutText::default();
        let limits = RunLimits {
            stop: &|| false,
            without_text: &without_text,
            folder_list: &Mutex::default(),
            max_cpu_percent: None,
        };
        let pass = |embedder: Option<&dyn Embedder>| {
            index_selected_folders(&store, None, embedder, &ids, now, &limits).unwrap()
        };
        let waiting = || store.chunks_without_vectors(100).unwrap();

        assert_eq!(pass(None).files_indexed, 20);
        let before = waiting();
        assert_eq!(before.len(), 20);
        let rated = before[0].0;
        store.replace_requirement_matches("req", &[(rated, 0.9)]).unwrap();

        let silent = model(false);
        pass(Some(&silent));
        assert_eq!(asked(&silent), 1, "a model that does not answer is asked once a pass");
        assert_eq!(waiting().len(), 20);

        let ready = model(true);
        assert_eq!(pass(Some(&ready)).files_indexed, 0, "no file is read again");
        assert_eq!(waiting(), []);
        assert_eq!(store.requirement_match_count("req").unwrap(), 1, "a match found earlier stays");
        let calls = asked(&ready);
        pass(Some(&ready));
        assert_eq!(asked(&ready), calls, "nothing is left to ask for");
    }

    /// Reads nothing from any file, and counts how often it was asked.
    #[derive(Default)]
    struct BlankScans(std::sync::atomic::AtomicU32);

    impl DocumentParser for BlankScans {
        fn preflight(&self, _: &Path) -> PortResult<kotev_domain::tender::ReadabilityReport> {
            Ok(kotev_domain::tender::ReadabilityReport::default())
        }

        fn parse(&self, _: &Path) -> PortResult<ParsedDocument> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Ok(ParsedDocument {
                sha256: Sha256Hex::parse(&"0".repeat(64)).unwrap(),
                pages: Vec::new(),
                margins: String::new(),
                ocr_provenance: None,
            })
        }
    }

    #[test]
    fn uc_03_a_run_ends_before_the_next_file_and_a_scan_without_text_is_read_once_until_it_changes() {
        let root = tempfile::tempdir().unwrap();
        for n in 0..3 {
            fs::write(root.path().join(format!("scan-{n}.pdf")), "%PDF-1.7").unwrap();
        }
        let store = Store::open_in_memory(Arc::new(FakeDigest)).unwrap();
        let now = UtcMillis::new(1_800_000_000_000).unwrap();
        let ids = SeqIds::from(1);
        let folder = fs::canonicalize(root.path()).unwrap().to_string_lossy().into_owned();
        store.save_heritage_folder_with_id(Some(&ids.next().to_string()), &folder, FolderRuleKind::Allow, now).unwrap();
        let parser = BlankScans::default();
        let read = || parser.0.load(std::sync::atomic::Ordering::Relaxed);
        let without_text = FilesWithoutText::default();
        let run = |stop: &dyn Fn() -> bool| {
            let limits =
                RunLimits { stop, without_text: &without_text, folder_list: &Mutex::default(), max_cpu_percent: None };
            index_selected_folders(&store, Some(&parser), None, &ids, now, &limits).unwrap()
        };

        assert!(run(&|| read() == 1).ended_early, "a person came back while the first file was read");
        assert_eq!(read(), 1);
        assert!(!run(&|| false).ended_early);
        assert_eq!(read(), 3, "the next run goes on with the other two");
        run(&|| false);
        assert_eq!(read(), 3, "nothing is read again");
        fs::write(root.path().join("scan-0.pdf"), "%PDF-1.7 with a text layer").unwrap();
        run(&|| false);
        assert_eq!(read(), 4);
        without_text.forget();
        run(&|| false);
        assert_eq!(read(), 7, "a person who asks for a run gets every file");
    }

    /// Answers for every file what the test tells it to.
    struct Worker(Mutex<PortResult<&'static str>>);

    impl DocumentParser for Worker {
        fn preflight(&self, _: &Path) -> PortResult<kotev_domain::tender::ReadabilityReport> {
            Ok(kotev_domain::tender::ReadabilityReport::default())
        }

        fn parse(&self, path: &Path) -> PortResult<ParsedDocument> {
            let text = (*self.0.lock().unwrap())?.to_owned();
            let page = ParsedPage {
                number: NonZeroU32::MIN,
                text,
                heading_path: Vec::new(),
                ocr_used: false,
                ocr_confidence: None,
                page_kind: kotev_app::ports::PageKind::Native,
                blocks: Vec::new(),
            };
            let sha256 = Sha256Hex::parse(&hex::encode(Sha256::digest(fs::read(path).unwrap()))).unwrap();
            Ok(ParsedDocument { sha256, pages: vec![page], margins: String::new(), ocr_provenance: None })
        }
    }

    #[test]
    fn fr_11_a_file_that_can_no_longer_be_read_leaves_the_index_and_one_that_the_worker_missed_stays() {
        use kotev_app::ports::{ChunkIndex as _, PortError};
        let refused = |kind| Err(PortError::new(kind, "test"));
        let root = tempfile::tempdir().unwrap();
        let file = fs::canonicalize(root.path()).unwrap().join("rates.pdf");
        let store = Store::open_in_memory(Arc::new(FakeDigest)).unwrap();
        let now = UtcMillis::new(1_800_000_000_000).unwrap();
        let ids = SeqIds::from(1);
        let folder = fs::canonicalize(root.path()).unwrap().to_string_lossy().into_owned();
        store.save_heritage_folder_with_id(Some(&ids.next().to_string()), &folder, FolderRuleKind::Allow, now).unwrap();
        let worker = Worker(Mutex::new(Ok("zanzibar rates")));
        let without_text = FilesWithoutText::default();
        let run = |answer: PortResult<&'static str>| {
            *worker.0.lock().unwrap() = answer;
            let limits = RunLimits {
                stop: &|| false,
                without_text: &without_text,
                folder_list: &Mutex::default(),
                max_cpu_percent: None,
            };
            index_selected_folders(&store, Some(&worker), None, &ids, now, &limits).unwrap()
        };
        let found = || store.keyword_search("zanzibar", 10).unwrap().len();
        let mut length = 8;
        let mut change = || {
            length += 1;
            fs::write(&file, vec![b'%'; length]).unwrap();
        };

        for gone in [refused(PortErrorKind::Invalid), Ok("")] {
            change();
            run(Ok("zanzibar rates"));
            assert_eq!(found(), 1);
            change();
            run(gone);
            assert_eq!(found(), 0, "the file does not show this text any more: {gone:?}");
        }

        change();
        run(Ok("zanzibar rates"));
        change();
        assert_eq!(run(refused(PortErrorKind::Unavailable)).files_failed, 1);
        assert_eq!(found(), 1, "a worker that stopped says nothing about the file");
        change();
        run(refused(PortErrorKind::Unavailable));
        run(refused(PortErrorKind::Unavailable));
        assert_eq!(found(), 1, "a new version of the file has its own three tries");
        run(refused(PortErrorKind::Unavailable));
        assert_eq!(found(), 0);
        assert_eq!(run(Ok("zanzibar rates")).files_scanned, 1);
        assert_eq!(found(), 0, "a file that failed three times waits for a change or for a person");
        without_text.forget();
        run(Ok("zanzibar rates"));
        assert_eq!(found(), 1);

        let big = fs::File::create(&file).unwrap();
        big.set_len(MAX_LOCAL_INDEX_BYTES + 1).unwrap();
        run(Ok("zanzibar rates"));
        assert_eq!(found(), 0, "a file that grew past the limit is not read again");
    }

    /// Reads a page from each file after `first` has done something to it, as a person or another program can.
    struct Meanwhile<F>(F);

    impl<F: Fn(&Path) -> PortResult<()> + Send + Sync> DocumentParser for Meanwhile<F> {
        fn preflight(&self, path: &Path) -> PortResult<kotev_domain::tender::ReadabilityReport> {
            Worker(Mutex::new(Ok(""))).preflight(path)
        }

        fn parse(&self, path: &Path) -> PortResult<ParsedDocument> {
            (self.0)(path)?;
            Worker(Mutex::new(Ok("zanzibar rates"))).parse(path)
        }
    }

    /// An index of a folder with these files in it, and the folder as the index spells it.
    fn index_of(files: &[&str]) -> (tempfile::TempDir, PathBuf, Store) {
        let root = tempfile::tempdir().unwrap();
        let folder = fs::canonicalize(root.path()).unwrap();
        for file in files {
            fs::create_dir_all(folder.join(file).parent().unwrap()).unwrap();
            fs::write(folder.join(file), "zanzibar rates").unwrap();
        }
        (root, folder, Store::open_in_memory(Arc::new(FakeDigest)).unwrap())
    }

    fn now() -> UtcMillis {
        UtcMillis::new(1_800_000_000_000).unwrap()
    }

    fn list(store: &Store, folder: &Path, rule: FolderRuleKind) {
        store.save_heritage_folder(folder.to_str().unwrap(), rule, now()).unwrap();
    }

    fn found(store: &Store) -> usize {
        use kotev_app::ports::ChunkIndex as _;
        store.keyword_search("zanzibar", 100).unwrap().len()
    }

    fn run_over(store: &Store, parser: Option<&dyn DocumentParser>, ids: &SeqIds) -> IndexSummary {
        let limits = RunLimits {
            stop: &|| false,
            without_text: &FilesWithoutText::default(),
            folder_list: &Mutex::default(),
            max_cpu_percent: None,
        };
        index_selected_folders(store, parser, None, ids, now(), &limits).unwrap()
    }

    #[test]
    fn fr_10_a_folder_that_leaves_the_list_during_a_run_adds_nothing_more_to_the_index() {
        let names: Vec<String> = (0..30).map(|n| format!("rates-{n}.pdf")).collect();
        let (_root, folder, store) = index_of(&names.iter().map(String::as_str).collect::<Vec<_>>());
        let read = std::sync::atomic::AtomicU32::new(0);
        let takes_it_off = Meanwhile(|_: &Path| {
            read.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            store.remove_heritage_folder(folder.to_str().unwrap(), FolderRuleKind::Allow)
        });
        let ids = SeqIds::from(1);
        list(&store, &folder, FolderRuleKind::Allow);
        assert_eq!(run_over(&store, Some(&takes_it_off), &ids).chunks_written, 0);
        let read_by_the_run = read.load(std::sync::atomic::Ordering::Relaxed);
        assert!((1..30).contains(&read_by_the_run), "the run went on through the folder: {read_by_the_run}");

        list(&store, &folder, FolderRuleKind::Allow);
        let one = index_changed_file(
            &store,
            Some(&takes_it_off),
            None,
            &ids,
            now(),
            &Mutex::default(),
            &folder.join("rates-0.pdf"),
        );
        assert_eq!(one.unwrap().chunks_written, 0);
        assert!(read.load(std::sync::atomic::Ordering::Relaxed) > read_by_the_run, "the file was read");
        assert_eq!(found(&store), 0);
    }

    #[test]
    fn fr_10_a_searched_folder_in_one_that_is_left_out_is_read_once() {
        let (_root, folder, store) = index_of(&["new.md", "old/2023.md", "old/2024/kept.md"]);
        let ids = SeqIds::from(1);
        list(&store, &folder, FolderRuleKind::Allow);
        list(&store, &folder.join("old"), FolderRuleKind::Exclude);
        list(&store, &folder.join("old").join("2024"), FolderRuleKind::Allow);
        assert_eq!(run_over(&store, None, &ids).files_indexed, 2);
        assert_eq!(run_over(&store, None, &ids).files_indexed, 0, "nothing changed, so nothing is read again");
        assert_eq!(found(&store), 2);

        fs::remove_dir_all(folder.join("old")).unwrap();
        run_over(&store, None, &ids);
        assert_eq!(found(&store), 1, "the folder is gone, and the one that holds it was read whole");
    }

    #[test]
    fn fr_10_a_folder_that_only_changed_its_capitals_is_in_the_index_once() {
        let (_root, folder, store) = index_of(&["Bids/rates.md"]);
        let ids = SeqIds::from(1);
        list(&store, &folder.join("Bids"), FolderRuleKind::Allow);
        run_over(&store, None, &ids);
        fs::rename(folder.join("Bids"), folder.join("bids")).unwrap();
        store.remove_heritage_folder(folder.join("Bids").to_str().unwrap(), FolderRuleKind::Allow).unwrap();
        list(&store, &folder.join("bids"), FolderRuleKind::Allow);
        run_over(&store, None, &ids);
        assert_eq!(found(&store), 1);
    }

    #[test]
    fn fr_11_a_file_that_the_worker_could_not_open_keeps_its_text_for_two_more_tries() {
        use kotev_app::ports::PortError;
        let (_root, folder, store) = index_of(&["rates.pdf"]);
        let file = folder.join("rates.pdf");
        let ids = SeqIds::from(1);
        list(&store, &folder, FolderRuleKind::Allow);
        run_over(&store, Some(&Meanwhile(|_: &Path| Ok(()))), &ids);
        // The worker gives this answer for a damaged file too.
        let held = Meanwhile(|path: &Path| {
            fs::remove_file(path).unwrap();
            Err(PortError::new(PortErrorKind::Invalid, "the file is unreadable"))
        });
        let no_parser = Meanwhile(|_: &Path| Err(UNSUPPORTED_FORMAT));
        let mut text = String::from("zanzibar");
        for worker in [&held as &dyn DocumentParser, &no_parser] {
            text.push('!');
            fs::write(&file, &text).unwrap();
            index_changed_file(&store, Some(worker), None, &ids, now(), &Mutex::default(), &file).unwrap();
            assert_eq!(found(&store), 1);
        }
    }

    #[test]
    fn e_08_a_folder_that_moves_away_takes_its_files_with_it() {
        let (_root, folder, store) = index_of(&["2024/a.md", "2024/deep/b.md", "2024.md", "2024-b/c.md"]);
        let ids = SeqIds::from(1);
        list(&store, &folder, FolderRuleKind::Allow);
        run_over(&store, None, &ids);
        assert_eq!(found(&store), 4);
        fs::remove_dir_all(folder.join("2024")).unwrap();
        index_changed_file(&store, None, None, &ids, now(), &Mutex::default(), &folder.join("2024")).unwrap();
        assert_eq!(found(&store), 2, "a name that only begins the same stays");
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
        store.save_heritage_folder(&linked_root.to_string_lossy(), FolderRuleKind::Allow, now).unwrap();
        let limits = RunLimits {
            stop: &|| false,
            without_text: &FilesWithoutText::default(),
            folder_list: &Mutex::default(),
            max_cpu_percent: None,
        };
        let summary = index_selected_folders(&store, None, None, &SeqIds::from(10), now, &limits).unwrap();
        assert_eq!(summary.files_indexed, 0);
        assert_eq!(summary.files_scanned, 0);
    }
}
