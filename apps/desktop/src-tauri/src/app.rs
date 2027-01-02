//! The application object: every adapter of one PC wired once, for the desktop shell and for
//! the headless reminder run alike.
//!
//! The encrypted store is the event store, audit log, local policy, key vault and pin store.
//! The fold takes no roster: the sync adapter's `OrgDirectory` checks who wrote each event
//! when it opens it, and names this PC's own key holder.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, RwLock, RwLockReadGuard};
use std::time::Duration;

use kotev_ai::{API_KEY_ENV, ApiKey, LlamaClient};
use kotev_app::ports::{
    AuditLog as _, Clock, Digest as _, DocumentParser as _, IdGenerator, LocalPolicy as _, ObjectKind, ObjectName,
    OwnHistory, ParsedDocument, PortError, PortErrorKind, PortResult, SectionFiles as _, TextGenerator, Transport,
    WorkPackStore as _,
};
use kotev_app::{AppError, Bus, Deps, TakeOverProposal, WorkPackService};
use kotev_audit::AuditError;
use kotev_crypto::content_key::{ContentKey, ContentKeyId};
use kotev_crypto::directory::{self, Directory, VerifiedDirectory};
use kotev_crypto::enrolment::{self, Pinned, RePin};
use kotev_crypto::grant::{self, GrantTo};
use kotev_crypto::object::seal_object_chunked;
use kotev_crypto::recovery::{RecoveryKey, RecoveryPublic, RecoveryShare, WRONG_FINGERPRINT};
use kotev_crypto::{
    DeviceIdentity, DevicePublic, Entropy, KeyVault as _, OsEntropy, Sha256Digest, Sha256Names, VerifyingKey, envelope,
    readable,
};
use kotev_domain::DomainError;
use kotev_domain::event::{
    DocumentAdded, EventBody, HandOver, OutcomeRecorded, RecordedEvent, SectionSeed, SectionVersionPublished,
    ShredReason, TakeOver, TenderCreated, TenderShredRequested, TenderSubmitted,
};
use kotev_domain::fold::Fold;
use kotev_domain::ids::{DeviceId, DocId, EventId, Salt, SectionId, Uuid7, VersionId, WorkpackId};
use kotev_domain::learning::LossReason;
use kotev_domain::org::{Actor, Package};
use kotev_domain::state::TenderState;
use kotev_domain::suggestion::Suggestion;
use kotev_domain::tender::{DocKind, NonEmptyText, Outcome, ReadabilityReport, Score, Sha256Hex, TenderStatus};
use kotev_domain::time::{TzName, UtcMillis};
use kotev_licensing::{
    ActivationChallenge, LicenceError, LicenceStanding, VerifiedLicence, verify as verify_licence_doc,
};
use kotev_readiness::Rail;
use kotev_sectionalizer::{
    AddendumScope, Answer, ClauseVectorCache, Extraction, Question,
    answer_with_embedder_cached as answer_question_with_embedder_cached, diff_addendum, draft_tender_record, extract,
    scan, scan_addendum,
};
use kotev_store::{NewChunk, SourceFile, Store, SuccessLogEntry, TenderOutcome};
use kotev_sync::hosted::{CLOCK_OFF, HostedTransport};
use kotev_sync::round::{EPOCH_CONTESTED, UNREACHABLE_AFTER_MS};
use kotev_sync::{FolderTransport, OrgDirectory, PullReport, PushReport, Recovered, WorkPackSync};
use kotev_worker_client::{WorkerClient, WorkerCommand};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::alert_detail::{AlertDetail, new_in_app_alert};
use crate::app_lock::{AppLockState, AppLockStatus, configure_passcode, verify_passcode};
use crate::ceremonies::WaitingKit;
use crate::diagnostics::Diagnostics;
use crate::disk_encryption::{DiskEncryptionStatus, check_disk_encryption};
use crate::error::{CommandError, ErrorCode};
use crate::files::write_atomically;
use crate::indexer::{
    IndexSummary, RunLimits, SharedByRuns, forget_files_outside, index_selected_folders, indexing_paused_on_battery,
};
use crate::owners::{owned_sections, visible_requirements};
use crate::place::WorkPackPlace;
use crate::secrets::{SecretName, SecretStore, os_secret_store};
use crate::views::PassView;

/// How long the worker may take to read one file. PROVISIONAL
const DOCUMENT_TIMEOUT: Duration = Duration::from_mins(30);

/// The data folder cannot be created, read or written.
pub const DATA_DIR_UNAVAILABLE: PortError = PortError::new(PortErrorKind::Unavailable, "data folder unavailable");
/// A file in the data folder is not one this app wrote.
pub const LOCAL_FILE_CORRUPT: PortError = PortError::new(PortErrorKind::Corrupt, "local app file does not parse");
/// A stored secret has the wrong length or shape.
pub const SECRET_CORRUPT: PortError = PortError::new(PortErrorKind::Corrupt, "stored secret has the wrong shape");
/// This PC is enrolled, but the directory in force does not list it.
pub const NOT_LISTED: PortError = PortError::new(PortErrorKind::Denied, "this PC is not in the device directory");
/// A new tender and a section version each need their key or their file first.
pub const USE_A_DEDICATED_COMMAND: PortError =
    PortError::new(PortErrorKind::Invalid, "open a work pack and publish a version through their own commands");
/// The tender has no section for any department.
pub const NO_SECTIONS: PortError = PortError::new(PortErrorKind::Invalid, "the tender has no sections");
/// The sequencer's PC does not go on without its last own event: it re-anchors with two shares
/// of the recovery kit ([`App::reanchor`]).
pub const REANCHOR_INSTEAD: PortError =
    PortError::new(PortErrorKind::Denied, "the sequencer re-anchors with two shares of the recovery kit");
/// A retention shred is confirmed only from the PC that created the tender (ADR-0044).
pub const ONLY_THE_CREATORS_PC_CONFIRMS: PortError =
    PortError::new(PortErrorKind::Denied, "only the PC that created the tender confirms its deletion");
/// A take-over on the PC that is already the tender's sequencer.
pub const ALREADY_THE_SEQUENCER: PortError =
    PortError::new(PortErrorKind::Invalid, "this PC is already the tender's sequencer");

const KEEP_CODE_PURPOSE: &str = "KotevIQ/take-over-keep/v1";
/// An event's name is a SHA-256 hash, so no event is named by these bytes.
const NOTHING_KEPT: [u8; 32] = [0; 32];

/// The `keep` of a take-over proposal as a code the team PC's key holder reads aloud to the new
/// Authority PC's: Crockford base32 with a checksum, as the recovery shares typed in the same
/// ceremony (ADR-0049).
pub fn keep_code(keep: Option<EventId>) -> String {
    readable::encode(KEEP_CODE_PURPOSE, &keep.map_or(NOTHING_KEPT, EventId::to_bytes)).to_string()
}

/// The `keep` a code typed from [`keep_code`] names. A typing error is refused with
/// [`readable::CODE_CHECKSUM`], a code that is not one with [`readable::CODE_MALFORMED`].
pub fn keep_from_code(code: &str) -> PortResult<Option<EventId>> {
    let bytes = *readable::decode::<32>(KEEP_CODE_PURPOSE, code)?;
    Ok((bytes != NOTHING_KEPT).then(|| EventId::from_bytes(bytes)))
}

const STORE_FILE: &str = "kotev.db";
const LOCAL_FILE: &str = "local.json";
const SETTINGS_FILE: &str = "settings.json";
const LOCK_FILE: &str = "kotev.lock";
const MAX_LOCAL_FILE_BYTES: u64 = 1024 * 1024;

/// Where one PC keeps its data, and where its organisation keeps the Work Packs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// This PC's own folder: the encrypted store, which also holds the section files. It is under Local
    /// app data, never Roaming, so no profile sync carries it off the PC.
    pub data_dir: PathBuf,
    /// The shared Work Pack folder the organisation chose.
    pub workpack_dir: PathBuf,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    workpack_dir: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    workpack_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    library_notice_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    embedder_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    generator_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    worker_program: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    worker_args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    require_disk_encryption: Option<bool>,
}

impl Settings {
    fn worker(&self) -> Option<WorkerCommand> {
        let program = self.worker_program.clone()?;
        Some(WorkerCommand { program, args: self.worker_args.iter().map(Into::into).collect() })
    }
}

impl Settings {
    fn with_folder(workpack_dir: PathBuf) -> Self {
        Self {
            workpack_dir,
            workpack_url: None,
            library_notice_url: None,
            embedder_url: None,
            generator_url: None,
            worker_program: None,
            worker_args: Vec::new(),
            require_disk_encryption: None,
        }
    }
}

impl Config {
    /// Reads `settings.json` in `data_dir`, which names the Work Pack folder.
    pub fn load(data_dir: &Path) -> PortResult<Self> {
        let settings: Settings = read_local_json(&data_dir.join(SETTINGS_FILE))?.ok_or(DATA_DIR_UNAVAILABLE)?;
        Ok(Self { data_dir: data_dir.to_path_buf(), workpack_dir: settings.workpack_dir })
    }

    /// Reads `settings.json`, or on a first run, when there is none, writes one whose Work Pack
    /// folder is `workpacks` in the data folder, so the PC starts on its own and can later be
    /// pointed at the shared folder. A `settings.json` that does not parse is refused, never
    /// replaced.
    pub fn load_or_create(data_dir: &Path) -> PortResult<Self> {
        let path = data_dir.join(SETTINGS_FILE);
        if read_local_json::<Settings>(&path)?.is_none() {
            let settings = Settings::with_folder(data_dir.join("workpacks"));
            fs::create_dir_all(&settings.workpack_dir).map_err(|_| DATA_DIR_UNAVAILABLE)?;
            let json = serde_json::to_vec_pretty(&settings).map_err(|_| LOCAL_FILE_CORRUPT)?;
            write_atomically(&path, &json).map_err(|_| DATA_DIR_UNAVAILABLE)?;
        }
        Self::load(data_dir)
    }
}

/// Names `dir` as the Work Pack folder in `settings.json`, keeping every other setting.
pub(crate) fn save_work_pack_folder(data_dir: &Path, dir: &Path) -> PortResult<()> {
    let path = data_dir.join(SETTINGS_FILE);
    let settings = match read_local_json::<Settings>(&path)? {
        Some(settings) => Settings { workpack_dir: dir.to_path_buf(), ..settings },
        None => Settings::with_folder(dir.to_path_buf()),
    };
    let json = serde_json::to_vec_pretty(&settings).map_err(|_| LOCAL_FILE_CORRUPT)?;
    write_atomically(&path, &json).map_err(|_| DATA_DIR_UNAVAILABLE)
}

/// What the app takes from the machine. Tests pass fixed ones.
#[expect(missing_debug_implementations, reason = "every field but the zone is a trait object")]
pub struct Platform {
    pub secrets: Arc<dyn SecretStore>,
    pub clock: Arc<dyn Clock>,
    pub ids: Arc<dyn IdGenerator>,
    pub entropy: Arc<dyn Entropy>,
    /// The key holder's own zone, as the operating system reports it.
    pub time_zone: TzName,
}

const NOT_ENCRYPTED: PortError =
    PortError::new(PortErrorKind::Denied, "operating-system disk encryption is required (FR-101)");

/// Why the app did not start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum StartError {
    /// The operating system has no secret store the product supports. The app never falls
    /// back to keeping its keys in a file (ADR-0020).
    #[error("this operating system has no secret store the app supports")]
    NoSecretStore,
    /// The window or the headless reminder run already has this data folder open (ADR-0045).
    #[error("another KotevIQ process is using this data folder")]
    DataFolderInUse,
    #[error(transparent)]
    Port(#[from] PortError),
}

impl Platform {
    /// The machine as it is: the OS secret store, the system clock, UUIDv7 IDs, the OS random
    /// source and the OS time zone. Refused where there is no OS secret store.
    pub fn os(data_dir: &Path) -> Result<Self, StartError> {
        let secrets = os_secret_store(data_dir).ok_or(StartError::NoSecretStore)?;
        let system = jiff::tz::TimeZone::system();
        let time_zone = system
            .iana_name()
            .and_then(|name| TzName::parse(name).ok())
            .map_or_else(|| TzName::parse("UTC"), Ok)
            .map_err(|_| PortError::new(PortErrorKind::Unavailable, "time zone database"))?;
        Ok(Self {
            secrets,
            clock: Arc::new(
                SystemClock::new().map_err(|_| PortError::new(PortErrorKind::Unavailable, "system clock"))?,
            ),
            ids: Arc::new(Uuid7Ids),
            entropy: Arc::new(OsEntropy),
            time_zone,
        })
    }
}

/// The system clock, in UTC milliseconds.
#[derive(Debug, Clone, Copy)]
pub struct SystemClock {
    epoch: UtcMillis,
}

impl SystemClock {
    pub fn new() -> Result<Self, DomainError> {
        Ok(Self { epoch: UtcMillis::new(0)? })
    }
}

impl Clock for SystemClock {
    fn now(&self) -> UtcMillis {
        // UtcMillis and jiff share one range, so the fallback keeps `now` total and is never taken.
        UtcMillis::new(jiff::Timestamp::now().as_millisecond()).unwrap_or(self.epoch)
    }
}

/// Fresh UUIDv7 identifiers (C-20), monotonic within a millisecond, and event salts from the
/// operating system's random source.
#[derive(Debug, Clone, Copy, Default)]
pub struct Uuid7Ids;

impl IdGenerator for Uuid7Ids {
    fn next(&self) -> Uuid7 {
        let uuid = uuid::Uuid::now_v7();
        // `now_v7` always gives version 7, so the fallback keeps `next` total and is never taken.
        Uuid7::new(uuid).unwrap_or_else(|_| {
            let mut random = [0u8; 10];
            random.copy_from_slice(&uuid.as_bytes()[6..]);
            Uuid7::from_parts(jiff::Timestamp::now().as_millisecond().unsigned_abs(), &random)
        })
    }

    fn salt(&self) -> PortResult<Salt> {
        let mut bytes = [0u8; 16];
        OsEntropy.fill(&mut bytes)?;
        Ok(Salt::from_bytes(bytes))
    }
}

/// What this PC remembers outside the store. It holds identifiers and a time, never content.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LocalState {
    /// The Work Packs this PC takes part in. The store cannot list them, and the shared
    /// folder may be offline, so this list is what lets a lead keep working offline.
    workpacks: BTreeSet<WorkpackId>,
    /// When a round last pushed and pulled without the Work Pack folder failing.
    last_synced_at: Option<UtcMillis>,
    /// The Work Packs whose recovery grants a change of the recovery kit has not reached yet. With each, the epochs
    /// that no event here names and whose grant was about to be replaced: once it is gone, nothing else tells of them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) waits_for_the_kit: BTreeMap<WorkpackId, BTreeSet<u32>>,
    /// The PCs whose key a person revoked or handed over on this PC. Each stays inactive in the directory.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    removed_here: BTreeSet<DeviceId>,
}

/// Anyone who can write to the shared folder can make folders without a tender; this keeps them
/// from slowing every sync.
#[derive(Default)]
struct WithoutATender {
    pinned: Option<Pinned>,
    listings: BTreeMap<WorkpackId, Sha256Hex>,
}

/// What one sync round did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncReport {
    pub pushed: PushReport,
    pub pulled: BTreeMap<WorkpackId, PullReport>,
    /// Work Packs whose pull failed for a reason other than an unreachable folder, and deleted ones of which this PC
    /// could not delete a file. The round went on with the others. Each raises N-17, and the next round tries it again.
    pub failed: BTreeMap<WorkpackId, AppError>,
    /// The Work Pack folder could not be reached this round.
    pub offline: bool,
    /// No round has succeeded for more than an hour.
    pub unreachable_for_over_an_hour: bool,
    /// The median over the other PCs that wrote in the last day of how far ahead of this PC's
    /// clock each wrote ([`WorkPackService::clock_offset`]). `None` when none did.
    pub clock_offset_ms: Option<i64>,
    /// Pulls made since the last round outside one, before a first write or to confirm a shred.
    /// What they found is raised with this round.
    pub earlier_pulls: Vec<(WorkpackId, PullReport)>,
}

/// How far this PC got with what a deleted tender left behind.
struct Cleared {
    /// The files on this PC.
    files: PortResult<()>,
    /// What lies among the sealed keys and no listing shows.
    unlisted: PortResult<()>,
    /// The sealed keys: whether none is left, for this PC or another.
    listed: PortResult<bool>,
}

impl SyncReport {
    /// The events that a newer version of the app wrote. They come in by themselves once this PC has that version, so
    /// they raise no N-17 (ADR-0096).
    pub fn from_a_newer_app(&self) -> BTreeSet<&ObjectName> {
        self.pull_reports().flat_map(|report| report.from_a_newer_app.keys()).collect()
    }

    /// The objects that were refused for good.
    pub fn refused_for_good(&self) -> BTreeSet<&ObjectName> {
        self.pull_reports().flat_map(|report| &report.refused).map(|(name, _)| name).collect()
    }

    /// N-17: something synced was refused for good or by the tender rules, a removed PC is
    /// still writing, the fold reports something new (a fork, a contested statement, a change
    /// of sequencer, a cut or an invalid order), a Work Pack's pull failed, or the Work Pack has
    /// been out of reach for more than an hour. A round that was refused for this PC's clock is N-19.
    pub fn raises_n_17(&self) -> bool {
        (self.unreachable_for_over_an_hour && !self.was_refused_for_the_clock()) || self.left_something_out()
    }

    /// N-17 for another reason than a Work Pack that is out of reach.
    pub fn left_something_out(&self) -> bool {
        self.failed.values().any(|error| *error != AppError::Port(CLOCK_OFF))
            || !self.refused_for_good().is_empty()
            || self
                .pull_reports()
                .any(|report| !report.rejected.is_empty() || !report.removed.is_empty() || !report.reports.is_empty())
    }

    /// The changes of sequencer the fold newly left unchecked in this round's pulls, a sign that a
    /// device floods hand-overs (ADR-0048). They raise N-17.
    pub fn succession_unchecked(&self) -> BTreeSet<EventId> {
        self.pull_reports().flat_map(|report| report.reports.succession_unchecked.iter().copied()).collect()
    }

    fn pull_reports(&self) -> impl Iterator<Item = &PullReport> {
        self.pulled.values().chain(self.earlier_pulls.iter().map(|(_, report)| report))
    }

    /// N-19: this PC's clock looks wrong against the PCs that wrote in the last day, or the hosted Work Pack refused
    /// this PC for it. It blocks no write by itself. After a start, the sequencer's PC writes only once it has pulled.
    pub fn raises_n_19(&self) -> bool {
        self.clock_offset_ms.is_some_and(kotev_app::clock_looks_wrong) || self.was_refused_for_the_clock()
    }

    fn was_refused_for_the_clock(&self) -> bool {
        self.pushed.stopped == Some(CLOCK_OFF)
            || self.failed.values().any(|error| *error == AppError::Port(CLOCK_OFF))
            || self.waits_for().any(|error| error == CLOCK_OFF)
    }

    /// Why this round left a listed object for the next one.
    pub(crate) fn waits_for(&self) -> impl Iterator<Item = PortError> {
        self.pulled.values().flat_map(|report| &report.waiting).map(|(_, error)| *error)
    }
}

// The shell shares one App between the commands it runs on blocking threads.
const _: fn() = || {
    fn shared<T: Send + Sync>() {}
    shared::<App>();
};

const MAX_CACHED_WORKPACKS: usize = 16;

#[derive(Default)]
struct InterrogationCache {
    epoch: u64,
    clock_seq: u64,
    dim: Option<usize>,
    workpacks: BTreeMap<WorkpackId, (u64, ClauseVectorCache)>,
}

impl InterrogationCache {
    fn clear_all(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.dim = None;
        self.workpacks.clear();
    }

    fn remove(&mut self, workpack_id: WorkpackId) {
        self.epoch = self.epoch.wrapping_add(1);
        self.workpacks.remove(&workpack_id);
    }

    fn snapshot_subset(
        &mut self,
        workpack_id: WorkpackId,
        keep: &BTreeSet<kotev_domain::ids::ReqId>,
    ) -> (u64, ClauseVectorCache) {
        if let Some((last_used, cache)) = self.workpacks.get_mut(&workpack_id) {
            self.clock_seq = self.clock_seq.wrapping_add(1);
            *last_used = self.clock_seq;
            (self.epoch, cache.subset(keep))
        } else {
            (self.epoch, ClauseVectorCache::new())
        }
    }

    fn merge_if_current(&mut self, expected_epoch: u64, workpack_id: WorkpackId, incoming: &ClauseVectorCache) {
        if self.epoch != expected_epoch {
            return;
        }
        let Some(new_dim) = incoming.dimension() else {
            return;
        };
        if self.dim != Some(new_dim) {
            self.epoch = self.epoch.wrapping_add(1);
            self.dim = Some(new_dim);
            self.workpacks.clear();
        }
        self.clock_seq = self.clock_seq.wrapping_add(1);
        let seq = self.clock_seq;
        if let Some((last_used, cache)) = self.workpacks.get_mut(&workpack_id) {
            *last_used = seq;
            cache.merge_from(incoming);
            return;
        }
        if self.workpacks.len() >= MAX_CACHED_WORKPACKS
            && let Some((&oldest, _)) = self.workpacks.iter().min_by_key(|(_, (used, _))| *used)
        {
            self.workpacks.remove(&oldest);
        }
        self.workpacks.insert(workpack_id, (seq, incoming.clone()));
    }
}

const MAX_CACHED_DRAFTS: usize = 32;
const MAX_DRAFT_CACHE_BYTES: usize = 16 << 20;
const MAX_DRAFT_PARSE_BYTES: usize = 32 << 20;

#[derive(Default)]
struct DraftTextCache {
    epoch: u64,
    clock_seq: u64,
    total_bytes: usize,
    entries: BTreeMap<(WorkpackId, VersionId, Sha256Hex), (u64, zeroize::Zeroizing<String>)>,
}

impl DraftTextCache {
    fn lookup(&mut self, key: &(WorkpackId, VersionId, Sha256Hex)) -> (u64, Option<String>) {
        let epoch = self.epoch;
        let Some(entry) = self.entries.get_mut(key) else {
            return (epoch, None);
        };
        self.clock_seq = self.clock_seq.wrapping_add(1);
        entry.0 = self.clock_seq;
        (epoch, Some(entry.1.as_str().to_owned()))
    }

    fn insert_if_current(&mut self, expected_epoch: u64, key: (WorkpackId, VersionId, Sha256Hex), text: String) {
        if self.epoch != expected_epoch || text.len() > MAX_DRAFT_CACHE_BYTES {
            return;
        }
        let incoming = text.len();
        self.clock_seq = self.clock_seq.wrapping_add(1);
        let seq = self.clock_seq;
        if let Some((_, old)) = self.entries.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(old.len());
        }
        while (self.entries.len() >= MAX_CACHED_DRAFTS
            || self.total_bytes.saturating_add(incoming) > MAX_DRAFT_CACHE_BYTES)
            && let Some(oldest) = self.entries.iter().min_by_key(|(_, (used, _))| *used).map(|(k, _)| k.clone())
        {
            if let Some((_, evicted)) = self.entries.remove(&oldest) {
                self.total_bytes = self.total_bytes.saturating_sub(evicted.len());
            }
        }
        self.total_bytes = self.total_bytes.saturating_add(incoming);
        self.entries.insert(key, (seq, zeroize::Zeroizing::new(text)));
    }

    fn remove_workpack(&mut self, workpack_id: WorkpackId) {
        self.epoch = self.epoch.wrapping_add(1);
        let mut freed = 0usize;
        self.entries.retain(|(wp, _, _), (_, text)| {
            if *wp == workpack_id {
                freed = freed.saturating_add(text.len());
                false
            } else {
                true
            }
        });
        self.total_bytes = self.total_bytes.saturating_sub(freed);
    }

    fn clear_all(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.total_bytes = 0;
        self.entries.clear();
    }
}

/// One PC's KotevIQ.
#[expect(missing_debug_implementations, reason = "most fields are trait objects with nothing useful to print")]
pub struct App {
    diagnostics: Diagnostics,
    data_dir: PathBuf,
    pub(crate) place: Arc<WorkPackPlace>,
    pub(crate) library_notice_url: Option<String>,
    embedder_url: Mutex<(Option<String>, Option<u32>)>,
    generator_url: Mutex<(Option<String>, Option<u32>)>,
    generator_model: Mutex<Option<String>>,
    mode_a_key: Mutex<Option<zeroize::Zeroizing<String>>>,
    interrogation_cache: Mutex<InterrogationCache>,
    draft_text_cache: Mutex<DraftTextCache>,
    /// The generation server answers one request at a time. A request that waited there would use up its own
    /// time limit, so it waits here.
    pub(crate) model_turn: Mutex<()>,
    active_generators: AtomicUsize,
    /// The release reads the accepted suggestions, and the bid is ready a while later. What the Authority decides
    /// meanwhile, in the other window, waits here and then finds the bid released.
    pub(crate) bid_text: Mutex<()>,
    /// The names of other clients, and what the Bid Managers offer and hold back. An approval looks at both last, and
    /// neither changes until it is written.
    pub(crate) what_is_held: Mutex<()>,
    /// Tender files are read one after the other, so the number of an addendum and the requirements that it replaces
    /// follow from everything read before it.
    pub(crate) intake: Mutex<()>,
    /// Held while a pass reads the alert addresses of the listed PCs, and while another PC takes the place of one.
    pub(crate) alert_addresses: Mutex<()>,
    /// Held while the list of offered passages is read and written.
    pub(crate) offer_list: Mutex<()>,
    pub(crate) reminder_attempts_state:
        Mutex<std::collections::BTreeMap<WorkpackId, crate::reminders::PublishedAttemptsState>>,
    pub(crate) skipped_hosted_objects:
        Mutex<std::collections::BTreeSet<(WorkpackId, kotev_app::ports::ObjectName, u64)>>,
    /// Held from the draw of the packs for a blind test until the file of one is in its folder.
    pub(crate) blind_draw: Mutex<()>,
    /// Held while a line of the archive is read and written.
    pub(crate) archive: Mutex<()>,
    worker_command: Option<WorkerCommand>,
    worker_slot: OnceLock<Arc<WorkerClient>>,
    indexing: SharedByRuns,
    require_disk_encryption: bool,
    pub(crate) store: Arc<Store>,
    pub(crate) secrets: Arc<dyn SecretStore>,
    pub(crate) identity: Arc<DeviceIdentity>,
    pub(crate) org: Arc<OrgDirectory>,
    pub(crate) service: WorkPackService,
    pub(crate) sync: WorkPackSync,
    history: Arc<KeyStoreHistory>,
    earlier_pulls: Mutex<Vec<(WorkpackId, PullReport)>>,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) ids: Arc<dyn IdGenerator>,
    pub(crate) entropy: Arc<dyn Entropy>,
    pub(crate) time_zone: TzName,
    local: Mutex<LocalState>,
    without_a_tender: Mutex<WithoutATender>,
    last_pass: Mutex<Option<PassView>>,
    last_clock_offset_ms: Mutex<Option<i64>>,
    last_sync_offline: Mutex<bool>,
    /// Whether this run has already looked for sealed keys of the tenders that were deleted, on the hosted service.
    asked_for_the_deleted: AtomicBool,
    /// The public half of a recovery kit made on this PC for an organisation it has not started yet.
    waiting_kit: Mutex<Option<WaitingKit>>,
    /// Held while the next directory is made and signed.
    directory_change: Mutex<()>,
    /// Shared by those who read events from a Work Pack. A change of the kit holds it alone, and takes it before
    /// `directory_change`: an event that a pull has checked and not yet stored would miss the list that the new kit
    /// signs (ADR-0091).
    pub(crate) kit_change: RwLock<()>,
    passcode_lock: Mutex<AppLockState>,
    #[cfg(feature = "mode-b")]
    pub(crate) pending_mode_b_preview: Mutex<Option<crate::mode_b::PendingModeBPreview>>,
    _data_dir_lock_released_after_the_store: DataDirLock,
}

impl App {
    /// Starts the app on this machine. Refused, before anything is written, where the
    /// operating system has no secret store.
    pub fn start(config: &Config) -> Result<Self, StartError> {
        Self::open(config, Platform::os(&config.data_dir)?)
    }

    /// Starts the app for a single headless Layer 3 `--deliver-due` pass using the OS secret store,
    /// without engaging the UI passcode seal.
    ///
    /// A folder another process already holds is refused with [`StartError::DataFolderInUse`]
    /// before the secret store is asked, so that run can exit 75 and try later (ADR-0045).
    pub fn start_headless(config: &Config) -> Result<Self, StartError> {
        crate::files::create_private_dir(&config.data_dir).map_err(|_| DATA_DIR_UNAVAILABLE)?;
        drop(lock_data_dir(&config.data_dir)?);
        Self::open_headless(config, Platform::os(&config.data_dir)?)
    }

    /// Opens, or on the first run creates, this PC's store and identity.
    ///
    /// Refused with [`StartError::DataFolderInUse`] while another `App`, in this process or
    /// another, has the data folder open, before a secret, the store or any file but the lock
    /// file is touched.
    ///
    /// The first run makes the store key and the device identity from the platform's random
    /// source and keeps them in its secret store. Later runs load them. A store file that the
    /// stored key does not open is refused, never replaced.
    pub fn open(config: &Config, platform: Platform) -> Result<Self, StartError> {
        Self::open_with_lock_policy(config, platform, true)
    }

    /// Opens the store without sealing SQLCipher on startup, for headless `--deliver-due` passes.
    pub fn open_headless(config: &Config, platform: Platform) -> Result<Self, StartError> {
        Self::open_with_lock_policy(config, platform, false)
    }

    fn open_with_lock_policy(config: &Config, platform: Platform, seal_when_locked: bool) -> Result<Self, StartError> {
        let data_dir_lock = prepare_data_dir(&config.data_dir)?;
        let db_key = store_key(platform.secrets.as_ref(), platform.entropy.as_ref())?;
        let identity =
            Arc::new(device_identity(platform.secrets.as_ref(), platform.ids.as_ref(), platform.entropy.as_ref())?);
        let store = Arc::new(Store::open(&config.data_dir.join(STORE_FILE), &db_key, Arc::new(Sha256Digest))?);
        let org = Arc::new(OrgDirectory::new(store.clone(), store.clone(), platform.clock.clone(), identity.public()?));
        let history = Arc::new(KeyStoreHistory { secrets: platform.secrets.clone(), pulled: Mutex::default() });
        let deps = Deps {
            store: store.clone(),
            clock: platform.clock.clone(),
            ids: platform.ids.clone(),
            names: Arc::new(Sha256Names),
            digest: Arc::new(Sha256Digest),
            readiness: Arc::new(Rail),
            policy: store.clone(),
            own_history: history.clone(),
        };
        let service = WorkPackService::new(deps, Bus::default());
        let settings = read_local_json::<Settings>(&config.data_dir.join(SETTINGS_FILE))?;
        let place = open_place(&config.workpack_dir, settings.as_ref(), &identity, &platform.clock)?;
        let library_notice_url = settings.as_ref().and_then(|s| s.library_notice_url.clone());
        let embedder_url = settings.as_ref().and_then(|s| s.embedder_url.clone());
        let generator_url = initial_generator_url(settings.as_ref());
        let worker_command = settings.as_ref().and_then(Settings::worker).or_else(discover_bundled_worker);
        let require_disk_encryption = settings.and_then(|s| s.require_disk_encryption).unwrap_or(false);
        if require_disk_encryption && !check_disk_encryption(&config.data_dir, true).encrypted {
            return Err(NOT_ENCRYPTED.into());
        }
        let sync = WorkPackSync {
            service: service.clone(),
            store: store.clone(),
            transport: place.clone(),
            files: store.clone(),
            envelopes: store.clone(),
            identity: identity.clone(),
            directory: org.clone(),
            vault: store.clone(),
            entropy: platform.entropy.clone(),
            shared: Arc::default(),
        };
        let local = read_local_json(&config.data_dir.join(LOCAL_FILE))?.unwrap_or_default();
        let lock_state = AppLockState::load(platform.secrets.as_ref(), platform.clock.now())?;
        if seal_when_locked && lock_state.status_snapshot().locked {
            store.seal_connection()?;
        }
        let app = Self {
            diagnostics: Diagnostics::in_folder(&config.data_dir),
            data_dir: config.data_dir.clone(),
            place,
            library_notice_url,
            embedder_url: Mutex::new((embedder_url, None)),
            generator_url: Mutex::new((generator_url, None)),
            generator_model: Mutex::new(None),
            mode_a_key: Mutex::new(None),
            interrogation_cache: Mutex::default(),
            draft_text_cache: Mutex::default(),
            model_turn: Mutex::new(()),
            active_generators: AtomicUsize::new(0),
            bid_text: Mutex::new(()),
            what_is_held: Mutex::new(()),
            intake: Mutex::new(()),
            alert_addresses: Mutex::new(()),
            offer_list: Mutex::default(),
            reminder_attempts_state: Mutex::default(),
            skipped_hosted_objects: Mutex::default(),
            blind_draw: Mutex::default(),
            archive: Mutex::new(()),
            worker_command,
            worker_slot: OnceLock::new(),
            indexing: SharedByRuns::default(),
            require_disk_encryption,
            store,
            secrets: platform.secrets,
            identity,
            org,
            service,
            sync,
            history,
            earlier_pulls: Mutex::default(),
            clock: platform.clock,
            ids: platform.ids,
            entropy: platform.entropy,
            time_zone: platform.time_zone,
            local: Mutex::new(local),
            without_a_tender: Mutex::default(),
            last_pass: Mutex::default(),
            last_clock_offset_ms: Mutex::default(),
            last_sync_offline: Mutex::default(),
            asked_for_the_deleted: AtomicBool::new(false),
            waiting_kit: Mutex::default(),
            directory_change: Mutex::default(),
            kit_change: RwLock::default(),
            passcode_lock: Mutex::new(lock_state),
            #[cfg(feature = "mode-b")]
            pending_mode_b_preview: Mutex::default(),
            _data_dir_lock_released_after_the_store: data_dir_lock,
        };
        app.check_licence();
        Ok(app)
    }

    /// Raises N-14 when this PC's licence is about to run out or has. The app can stay open for weeks, so each pass
    /// looks.
    pub(crate) fn check_licence(&self) {
        if !self.store_is_sealed()
            && let Some(vendor_key) = crate::licence::vendor_key()
        {
            let _ = self.check_stored_licence(&vendor_key);
        }
    }

    pub(crate) const fn diagnostics(&self) -> &Diagnostics {
        &self.diagnostics
    }

    /// This PC's public keys, for the Authority to list in the device directory.
    pub fn device_public(&self) -> PortResult<DevicePublic> {
        self.identity.public()
    }

    /// The short code of this PC's signing key, which the Authority reads out to each key
    /// holder who enrols (ADR-0015).
    pub fn fingerprint_code(&self) -> PortResult<String> {
        Ok(self.identity.public()?.ed25519_public.fingerprint_code())
    }

    /// The Authority's PC signs the next device directory and takes it up itself. The bytes
    /// go to each team PC once, and through the Work Pack after that (ADR-0016). A list with
    /// more active PCs than the organisation's licence `package` has keys is refused (C-01).
    pub fn sign_directory(&self, listed: &Directory, package: Package) -> PortResult<Vec<u8>> {
        let signed = directory::sign(listed, &self.identity, package)?;
        if self.org.pinned().is_ok() {
            self.org.adopt(&signed)?;
        } else {
            self.org.enrol(&signed, &self.fingerprint_code()?, RePin::Refuse)?;
        }
        Ok(signed)
    }

    /// Pins the Authority's key, once the key holder has typed the code the Authority read out.
    /// `RePin::Confirmed` replaces the key this PC trusts, after the Authority's PC was replaced
    /// and its key holder confirmed the new code (UC-13).
    pub fn enrol(&self, directory_bytes: &[u8], fingerprint_code: &str, re_pin: RePin) -> PortResult<()> {
        self.org.enrol(directory_bytes, fingerprint_code, re_pin).map(|_| ())
    }

    /// The key holder of this PC, as the directory in force names them.
    pub fn actor(&self) -> PortResult<Actor> {
        let directory = self.org.current()?;
        let device_id = self.identity.device_id();
        let entry = directory.entries().iter().find(|e| e.device.device_id == device_id).ok_or(NOT_LISTED)?;
        Ok(Actor { key_id: entry.key_id, device_id, role: entry.role })
    }

    /// This PC's device ID.
    pub fn device_id(&self) -> DeviceId {
        self.identity.device_id()
    }

    /// Opens a new Work Pack for a tender and makes its first content key. Works offline: the
    /// next sync grants the key to every active PC before it uploads the tender.
    ///
    /// The Work Pack ID is the name of the tender's creation event, a hash of its content and
    /// of this PC, so no other PC can write a creation event for it.
    pub fn open_work_pack(&self, tender: TenderCreated) -> Result<WorkpackId, AppError> {
        let workpack_id = self.sync.open_work_pack(&self.actor()?, tender)?;
        self.remember(workpack_id)?;
        Ok(workpack_id)
    }

    /// Joins an existing Work Pack by its 64-hex ID (essential for hosted Work Pack API mode
    /// where Work Pack IDs cannot be directory-listed, and also works with shared folders).
    /// Pulls the directory, key grants, events, and section files, then remembers the Work Pack
    /// only once a live decrypted tender is present in the store.
    pub fn join_work_pack(&self, workpack_id: WorkpackId) -> Result<PullReport, AppError> {
        let _ = self.actor()?;
        if self.store.shredded(workpack_id)?.is_some() {
            self.leave_shredded(workpack_id)?;
            return Err(PortError::new(PortErrorKind::NotFound, "work pack was shredded").into());
        }
        let pulled = self.take_in(workpack_id)?;
        if self.store.shredded(workpack_id)?.is_some() {
            self.leave_shredded(workpack_id)?;
            return Err(PortError::new(PortErrorKind::NotFound, "work pack was shredded").into());
        }
        let state = self.service.view(workpack_id)?.state;
        if state.tender.is_none() {
            if pulled.waiting.iter().any(|(_, e)| e.kind == PortErrorKind::Unavailable) {
                return Err(PortError::new(PortErrorKind::Unavailable, "work pack transport unavailable").into());
            }
            return Err(PortError::new(PortErrorKind::NotFound, "work pack not found or no key grant yet").into());
        }
        self.remember(workpack_id)?;
        let mut local = self.lock_local()?;
        local.last_synced_at = Some(self.clock.now());
        save_local(&self.data_dir, &local)?;
        *self.lock_last_sync_offline() = false;
        Ok(pulled)
    }

    /// Runs one command as this PC's key holder. A new tender and a section version have
    /// commands of their own, because each needs a key or a file before its event.
    pub fn execute(&self, workpack_id: WorkpackId, body: EventBody) -> Result<EventId, AppError> {
        if matches!(body, EventBody::TenderCreated(_) | EventBody::SectionVersionPublished(_)) {
            return Err(USE_A_DEDICATED_COMMAND.into());
        }
        self.service.execute(workpack_id, &self.actor_after_first_pull(workpack_id)?, body)
    }

    /// Splits a parsed tender document into requirements with the rules alone, no model, and
    /// publishes the extraction. Every quote is checked word for word against its page (C-03).
    pub fn extract_requirements(
        &self,
        workpack_id: WorkpackId,
        doc_id: DocId,
        document: &ParsedDocument,
    ) -> Result<Extraction, AppError> {
        let state = self.service.view(workpack_id)?.state;
        let sections = state.sections.values().map(|s| (s.department, s.section_id)).collect();
        let extraction = extract(doc_id, document, &scan(document), &sections, None, self.ids.as_ref())
            .map_err(|_| AppError::from(NO_SECTIONS))?;
        self.execute(workpack_id, EventBody::RequirementsExtracted(extraction.event.clone()))?;
        Ok(extraction)
    }

    /// The owner marks a section publishable or private. Private work never leaves the PC (FR-86).
    pub fn set_section_publishable(&self, section_id: SectionId, publishable: bool) -> PortResult<()> {
        self.store.set_section_publishable(section_id, publishable)
    }

    /// Publishes the next version of a section this key owns: seals the draft under the
    /// tender's current key, keeps both copies, then writes the event that names the sealed
    /// bytes by their hash. Works offline; the next sync uploads the file before its event.
    pub fn publish_version(
        &self,
        workpack_id: WorkpackId,
        section_id: SectionId,
        draft: &[u8],
    ) -> Result<VersionId, AppError> {
        let actor = self.actor_after_first_pull(workpack_id)?;
        let state = self.service.view(workpack_id)?.state;
        let key = self.current_content_key(workpack_id, &state)?;
        let last = state.sections.get(&section_id).ok_or(DomainError::UnknownReference)?.versions.last();
        let sealed = seal_object_chunked(draft, &key, self.entropy.as_ref())?;
        let version_id = sealed.version_id;
        let body = SectionVersionPublished {
            version_id,
            section_id,
            seq: last.map_or(1, |v| v.seq.saturating_add(1)),
            parent_version_id: last.map(|v| v.version_id),
        };
        // The push refuses a version whose sealed file is missing, so the file comes first.
        self.store.keep(workpack_id, version_id, &sealed.bytes, draft)?;
        match self.service.execute(workpack_id, &actor, EventBody::SectionVersionPublished(body)) {
            Ok(_) => Ok(version_id),
            Err(error) => {
                self.store.forget_section(workpack_id, version_id)?;
                Err(error)
            }
        }
    }

    /// The key that everything written for the tender now is sealed with.
    pub(crate) fn current_content_key(
        &self,
        workpack_id: WorkpackId,
        state: &TenderState,
    ) -> Result<ContentKey, AppError> {
        let epoch = state.tender.as_ref().map(|t| t.key_epoch).ok_or(DomainError::NoTender)?;
        Ok(self.store.load(ContentKeyId { workpack_id, epoch })?.ok_or(envelope::UNKNOWN_EPOCH)?)
    }

    /// The decrypted draft of a section version this PC holds. It is read from the encrypted
    /// store, the only place a draft is kept.
    pub fn section_draft(&self, workpack_id: WorkpackId, version_id: VersionId) -> PortResult<Option<Vec<u8>>> {
        self.store.section_draft(workpack_id, version_id)
    }

    /// Pushes this PC's outbox, then pulls every Work Pack it takes part in and every one in
    /// the shared folder it has not seen yet, unless that folder held no tender at its last pull
    /// and its listing has not changed since. An offline folder is reported, not an error, and so
    /// is a Work Pack whose pull fails: the others are still pulled.
    ///
    /// Each pull also puts back what the folder lost. After the pulls this PC writes each
    /// retention confirmation that has come due and pushes it, and measures its clock against
    /// the PCs that wrote in the last day (N-19).
    ///
    /// The Authority's PC also ends what a crash or an outage cut short: the removal of a PC, and
    /// a change of the recovery kit (ADR-0085).
    pub fn sync(&self) -> Result<SyncReport, AppError> {
        let now = self.clock.now();
        // First, so this sync carries the directory to the team. A failure waits for the next one.
        let _ = self.finish_removals();
        let trail_failures = self.flush_decision_trail_outbox(None)?;
        let mut report = SyncReport { pushed: self.sync.push(), ..SyncReport::default() };
        report.offline = report.pushed.stopped.is_some_and(|e| e.kind == PortErrorKind::Unavailable);
        for (workpack_id, err) in trail_failures {
            if err.kind == PortErrorKind::Unavailable {
                report.offline = true;
            } else {
                report.failed.entry(workpack_id).or_insert_with(|| err.into());
            }
        }
        let remembered = self.lock_local()?.workpacks.clone();
        let new_workpacks: BTreeSet<WorkpackId> = if self.place.is_hosted() {
            BTreeSet::new()
        } else {
            discover(&self.place.dir()).into_iter().filter(|id| !remembered.contains(id)).collect()
        };
        let mut has_read_one = false;
        let mut without_a_tender = self.lock_without_a_tender()?;
        let pinned = self.org.pinned().ok();
        if without_a_tender.pinned != pinned {
            *without_a_tender = WithoutATender { pinned, listings: BTreeMap::new() };
        }
        for workpack_id in remembered.union(&new_workpacks).copied() {
            if self.store.shredded(workpack_id)?.is_some() {
                report.pulled.insert(workpack_id, PullReport::default());
                continue;
            }
            let listing = new_workpacks.contains(&workpack_id).then(|| self.listing(workpack_id)).flatten();
            if listing.is_some() && listing.as_ref() == without_a_tender.listings.get(&workpack_id) {
                continue;
            }
            let read_everything = match self.take_in(workpack_id) {
                Ok(pulled) => {
                    has_read_one = true;
                    let read = !pulled.waiting.iter().any(|(_, error)| error.kind == PortErrorKind::Unavailable);
                    report.pulled.insert(workpack_id, pulled);
                    read
                }
                Err(AppError::Port(error)) if error.kind == PortErrorKind::Unavailable => {
                    report.offline = true;
                    false
                }
                Err(error) => {
                    report.failed.insert(workpack_id, error);
                    continue;
                }
            };
            if new_workpacks.contains(&workpack_id) {
                if self.service.view(workpack_id)?.state.tender.is_some() {
                    self.remember(workpack_id)?;
                } else if let Some(listing) = listing.filter(|_| read_everything) {
                    without_a_tender.listings.insert(workpack_id, listing);
                } else {
                    without_a_tender.listings.remove(&workpack_id);
                }
            }
        }
        drop(without_a_tender);
        let was_refused_everywhere = !has_read_one && !report.failed.is_empty();
        self.move_tenders_to_the_kit(&report.pulled)?;
        let held: Vec<WorkpackId> = self.lock_local()?.workpacks.iter().copied().collect();
        report.clock_offset_ms = self.service.clock_offset(&held, self.device_id())?;
        if self.confirm_due_shreds(report.pulled.keys().copied())? {
            let again = self.sync.push();
            report.pushed.uploaded.extend(again.uploaded);
            report.pushed.stopped = report.pushed.stopped.or(again.stopped);
        }
        // A backup or a sync client can bring the sealed keys of a deleted tender back long after this PC forgot it.
        let mut look_at: BTreeSet<WorkpackId> = held.into_iter().collect();
        look_at.extend(report.pulled.keys().copied().filter(|id| self.place.has_key_files(*id)));
        // The hosted service lists no Work Pack by itself, so this PC asks once after each start.
        let asks_for_the_deleted = self.place.is_hosted() && !self.asked_for_the_deleted.load(Ordering::Relaxed);
        if asks_for_the_deleted {
            look_at.extend(self.store.shredded_work_packs()?);
        }
        self.leave_those_shredded(look_at, &mut report)?;
        let _ = self.collect_decision_trails(None, None);
        if asks_for_the_deleted {
            self.asked_for_the_deleted.store(true, Ordering::Relaxed);
        }
        report.earlier_pulls = std::mem::take(&mut *self.lock_earlier_pulls()?);
        let mut local = self.lock_local()?;
        let is_cut_short = report.offline || report.pushed.stopped.is_some() || report.was_refused_for_the_clock();
        if is_cut_short || was_refused_everywhere {
            let since = local.last_synced_at.unwrap_or(now);
            report.unreachable_for_over_an_hour = now.get().saturating_sub(since.get()) > UNREACHABLE_AFTER_MS;
        } else {
            local.last_synced_at = Some(now);
            save_local(&self.data_dir, &local)?;
        }
        Ok(report)
    }

    /// Writes this PC's confirmation of each pulled tender's retention shred that is due, and
    /// says whether it wrote or holds one. A refusal by the rule only means not now.
    fn confirm_due_shreds(&self, pulled: impl Iterator<Item = WorkpackId>) -> Result<bool, AppError> {
        let Ok(actor) = self.actor() else { return Ok(false) };
        let mut confirmed = false;
        for workpack_id in pulled {
            match self.service.confirm_retention_shred(workpack_id, &actor) {
                Ok(_) => confirmed = true,
                Err(
                    AppError::Domain(_)
                    | AppError::OwnHistoryBehind
                    | AppError::OwnEventWaits
                    | AppError::NotPulledSinceStart,
                ) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(confirmed)
    }

    /// The Authority asks to destroy a closed tender after retention (FR-23): writes the
    /// request only when none is pending, so a retry never makes a second final request, and
    /// uploads it. Another PC confirms it once retention has passed on that PC's own clock, and
    /// then this PC and every other remove the tender on their next sync: keys, events, read
    /// models and section copies. Safe to run again after a failure. The Authority's PC runs this
    /// by itself on a pass once the date has come (ADR-0066).
    pub fn request_retention_shred(&self, workpack_id: WorkpackId) -> Result<(), AppError> {
        self.request_shred(workpack_id, |actor, fold| {
            if self.applied_shred_request(workpack_id, fold)?.is_none() {
                let reason = ShredReason::RetentionReached;
                let body = EventBody::TenderShredRequested(TenderShredRequested { reason });
                self.service.execute(workpack_id, actor, body)?;
            }
            Ok(())
        })
    }

    /// FR-88: the Authority destroys a closed tender before retention ends, with two shares of
    /// the recovery kit. The rebuilt recovery key attests the request and lives only for this
    /// call. The request is final on its own: this PC purges the tender once it is uploaded,
    /// and every other PC on its next sync. Shares that do not rebuild the organisation's key
    /// are refused before anything is written. A retention request that waits for its confirmation does
    /// not stand in the way.
    pub fn request_early_shred(
        &self,
        workpack_id: WorkpackId,
        first: &RecoveryShare,
        second: &RecoveryShare,
    ) -> Result<(), AppError> {
        // Wrong sheets are refused first, whatever became of the tender.
        self.with_recovery_key(first, second, |_| Ok(()))?;
        self.request_shred(workpack_id, |actor, _| {
            self.attest(first, second, |recovery| self.sync.request_early_shred(workpack_id, actor, recovery))
                .map(|_| ())
        })
    }

    fn request_shred(
        &self,
        workpack_id: WorkpackId,
        write: impl FnOnce(&Actor, &Fold) -> Result<(), AppError>,
    ) -> Result<(), AppError> {
        let actor = self.actor_after_first_pull(workpack_id)?;
        if self.store.shredded(workpack_id)?.is_some() {
            self.leave_shredded(workpack_id)?;
            return Ok(());
        }
        let fold = self.service.view(workpack_id)?;
        if fold.shredded.is_none() {
            write(&actor, &fold)?;
        }
        self.push()?;
        let outcome =
            if self.service.view(workpack_id)?.shredded.is_some() { self.sync.shred(workpack_id) } else { Ok(()) };
        if self.store.shredded(workpack_id)?.is_some() {
            self.leave_shredded(workpack_id)?;
        }
        outcome
    }

    /// UC-13: this PC, the Authority key's new PC, takes back a tender's keys with two shares of
    /// the recovery kit. `old_directory` is the last directory the lost PC signed, from the Work
    /// Pack or a team PC, and `old_code` the code of the Authority key a team PC has pinned, read
    /// aloud: a key is kept only from a grant that directory allows. The rebuilt recovery key
    /// lives only for this call. Sheets of an earlier kit count too, because a tender that a change of the kit did
    /// not reach opens only with them.
    pub fn recover_keys(
        &self,
        workpack_id: WorkpackId,
        old_directory: &[u8],
        old_code: &str,
        first: &RecoveryShare,
        second: &RecoveryShare,
    ) -> Result<Recovered, AppError> {
        let old_authority = directory::claimed_authority(old_directory)?;
        if !old_authority.has_fingerprint_code(old_code)? {
            return Err(enrolment::CODE_MISMATCH.into());
        }
        let granted_under = directory::verify(old_directory, &old_authority, 0)?;
        let listed = self.org.current()?;
        let mut kits = vec![listed.recovery_public()];
        kits.extend(listed.recovery_changes().into_iter().rev().map(|change| change.previous));
        with_key_of(&kits, first, second, |recovery| {
            // Held across the keys' arrival, so a sync under way cannot then record this folder.
            let mut without_a_tender = self.lock_without_a_tender()?;
            let recovered = {
                let _reading = self.reading_events();
                self.sync.recover_keys(workpack_id, recovery, &granted_under)?
            };
            if recovered.epochs.is_empty() && recovery.public()? != listed.recovery_public() {
                return Err(WRONG_FINGERPRINT.into());
            }
            without_a_tender.listings.remove(&workpack_id);
            if self.store.shredded(workpack_id)?.is_some() {
                self.leave_shredded(workpack_id)?;
            }
            Ok(recovered)
        })
    }

    /// UC-13: this PC, the Authority key's new PC, takes over the tender's sequencer with two
    /// shares of the recovery kit, and uploads it. It takes over from the sequencer of its own
    /// view, to which a thief may have handed the role. `keep` is the lost PC's last event
    /// before the loss, as a team PC proposed it ([`Self::take_over_proposal`]) and the person
    /// typed it ([`keep_from_code`]): everything on the spine after it, and every PC that held the
    /// role after it, then changes nothing on any PC (ADR-0041). `removed` names the further PCs
    /// that leave with the same cut: the lost PC and each PC the proposal lists for review that
    /// the person did not recognise (ADR-0044, ADR-0049). Refused once this PC is the sequencer,
    /// because a second take-over would cut back its own acts, and with
    /// `kotev_sync::round::TAKE_OVER_UNSEALABLE` when the kept state's key epoch is one this PC
    /// lacks or the last. The rebuilt recovery key lives only for this call.
    pub fn take_over(
        &self,
        workpack_id: WorkpackId,
        keep: Option<EventId>,
        removed: BTreeSet<DeviceId>,
        first: &RecoveryShare,
        second: &RecoveryShare,
    ) -> Result<EventId, AppError> {
        let actor = self.actor_after_first_pull(workpack_id)?;
        let from = self.service.view(workpack_id)?.sequencer.ok_or(DomainError::NoTender)?;
        if from == actor.device_id {
            return Err(ALREADY_THE_SEQUENCER.into());
        }
        let take_over = self.attest(first, second, |recovery| {
            self.sync.take_over_removing(workpack_id, &actor, TakeOver { from, keep, removed }, recovery)
        })?;
        self.push()?;
        Ok(take_over)
    }

    /// UC-13, on a team PC that synced before the loss: what to keep with a take-over from `lost`,
    /// lost at `lost_at`, and which PCs to remove, read from this PC's own clock, which a thief
    /// cannot set (ADR-0048). It pulls first. `successor` is the new Authority PC, never listed
    /// for review. The key holder reads [`keep_code`] of `keep` aloud to the new PC's, who types
    /// it there for [`Self::take_over`] (ADR-0049). Refused with
    /// [`kotev_app::NOT_SYNCED_BEFORE_THE_LOSS`] on a PC that did not see `lost` listed before the
    /// loss, such as the new PC itself.
    pub fn take_over_proposal(
        &self,
        workpack_id: WorkpackId,
        lost: DeviceId,
        lost_at: UtcMillis,
        successor: DeviceId,
    ) -> Result<TakeOverProposal, AppError> {
        self.pull(workpack_id)?;
        // It pulls once more, and a change of the kit must wait for that pull too.
        let _reading = self.reading_events();
        self.sync.take_over_proposal(workpack_id, lost, lost_at, successor)
    }

    /// UC-13, UC-16: the sequencer's PC moves the tender to a new key that the PCs in `removed`
    /// are not granted, writes the rotation that removes them, and uploads both. It pulls first,
    /// so each removed PC keeps exactly what it wrote before the rotation. Sign a directory that
    /// lists each of them as inactive first. The new epoch skips every epoch a held event, a key
    /// grant or this PC's vault used, so a thief cut by a take-over never holds it (ADR-0044).
    pub fn rotate_key(&self, workpack_id: WorkpackId, removed: BTreeSet<DeviceId>) -> Result<EventId, AppError> {
        self.pull(workpack_id)?;
        let rotation = self.sync.rotate_key(workpack_id, &self.actor()?, removed)?;
        self.push()?;
        let alert = new_in_app_alert(
            self.ids.next(),
            Some(workpack_id),
            "N-13",
            None,
            &AlertDetail::KeyRotatedHere,
            self.clock.now(),
            format!("N-13/{workpack_id}/{rotation}"),
        )?;
        let _ = self.store.record_in_app_alert(&alert);
        Ok(rotation)
    }

    /// A trusted move of the sequencer to another Authority PC while this one still works: no
    /// recovery ceremony, a hand-over this PC writes and uploads.
    pub fn hand_over(&self, workpack_id: WorkpackId, to: DeviceId) -> Result<EventId, AppError> {
        let hand_over = self.execute(workpack_id, EventBody::HandOver(HandOver { to }))?;
        self.push()?;
        Ok(hand_over)
    }

    /// After a sync found the last of this PC's own events neither in the Work Pack nor on any
    /// other PC, the key holder chooses, once warned, to go on without it. The PC's next event
    /// forks its own history and every PC reports it. The sequencer's PC may not: it is refused
    /// with [`REANCHOR_INSTEAD`] and re-anchors with [`Self::reanchor`].
    pub fn continue_without_own_event(&self, workpack_id: WorkpackId) -> Result<(), AppError> {
        match self.service.continue_without_own_event(workpack_id, self.device_id()) {
            Err(AppError::Domain(DomainError::NotAllowed)) => Err(REANCHOR_INSTEAD.into()),
            done => done,
        }
    }

    /// F9: this PC, the sequencer, restored from a backup that lacks its last own event, which no
    /// PC and no folder holds any more, re-anchors with two shares of the recovery kit: a
    /// take-over from itself that keeps the spine tip it holds, uploaded at once. A copy of the
    /// lost event that turns up later changes nothing. The rebuilt recovery key lives only for
    /// this call.
    pub fn reanchor(
        &self,
        workpack_id: WorkpackId,
        first: &RecoveryShare,
        second: &RecoveryShare,
    ) -> Result<EventId, AppError> {
        let actor = self.actor_after_first_pull(workpack_id)?;
        let anchor = self.attest(first, second, |recovery| self.sync.reanchor(workpack_id, &actor, recovery))?;
        self.push()?;
        Ok(anchor)
    }

    /// Runs `write`, which writes an attested event, with the key of the kit in force. No change of the kit comes in
    /// between, because an event of the kit before that is not on the list of the new one counts nowhere (ADR-0091).
    fn attest<T>(
        &self,
        first: &RecoveryShare,
        second: &RecoveryShare,
        write: impl FnOnce(&RecoveryKey) -> Result<T, AppError>,
    ) -> Result<T, AppError> {
        let _turn = self.lock_directory_change();
        self.with_recovery_key(first, second, write)
    }

    /// Runs `ceremony` with the key of the kit in force ([`with_key_of`]).
    pub(crate) fn with_recovery_key<T>(
        &self,
        first: &RecoveryShare,
        second: &RecoveryShare,
        ceremony: impl FnOnce(&RecoveryKey) -> Result<T, AppError>,
    ) -> Result<T, AppError> {
        with_key_of(&[self.org.current()?.recovery_public()], first, second, ceremony)
    }

    /// Notes, before the kit changes, that every tender has to follow. A crash after that loses no tender.
    pub(crate) fn every_tender_waits_for_the_kit(&self) -> PortResult<()> {
        let mut local = self.lock_local()?;
        let LocalState { workpacks, waits_for_the_kit, .. } = &mut *local;
        waits_for_the_kit.retain(|workpack_id, _| workpacks.contains(workpack_id));
        for workpack_id in &*workpacks {
            waits_for_the_kit.entry(*workpack_id).or_default();
        }
        save_local(&self.data_dir, &local)
    }

    /// The PCs that a person removed on this PC, or began to.
    pub(crate) fn removals(&self) -> PortResult<BTreeSet<DeviceId>> {
        Ok(self.lock_local()?.removed_here.clone())
    }

    pub(crate) fn remember_removals(&self, devices: impl Iterator<Item = DeviceId>) -> PortResult<()> {
        let mut local = self.lock_local()?;
        local.removed_here.extend(devices);
        save_local(&self.data_dir, &local)
    }

    /// Moves each tender that waits for the kit, and that this sync could read, to the kit now in force.
    fn move_tenders_to_the_kit(&self, pulled: &BTreeMap<WorkpackId, PullReport>) -> PortResult<()> {
        let waiting: Vec<WorkpackId> = self.lock_local()?.waits_for_the_kit.keys().copied().collect();
        if waiting.is_empty() || !self.actor()?.is_authority() {
            return Ok(());
        }
        for workpack_id in waiting {
            // Held until the tender is off the list. If the kit changed in between, or another sync moved the tender
            // too, a grant for the kit before could take the place of the one for the kit in force.
            let _turn = self.lock_directory_change();
            let Some(epochs) = self.lock_local()?.waits_for_the_kit.get(&workpack_id).cloned() else { continue };
            // A rotation that this PC has not read can say that another key of its epoch is the right one, and that
            // key can be left in the grant alone.
            let read_all = |report| self.sync.may_lack_a_rotation(workpack_id, report).is_ok_and(|lacks| !lacks);
            let moved = self.store.shredded(workpack_id)?.is_some()
                || pulled.get(&workpack_id).is_some_and(read_all)
                    && self.rewrite_recovery_grants_of(workpack_id, epochs).is_ok();
            if moved {
                let mut local = self.lock_local()?;
                local.waits_for_the_kit.remove(&workpack_id);
                save_local(&self.data_dir, &local)?;
            }
        }
        Ok(())
    }

    /// Rewrites each epoch's recovery grant to the recovery key the directory now lists: of the first epoch, of those
    /// that an event names, and of `epochs`. One epoch that cannot be moved holds none of the others back.
    fn rewrite_recovery_grants_of(&self, workpack_id: WorkpackId, mut epochs: BTreeSet<u32>) -> Result<(), AppError> {
        let directory = self.org.current()?;
        let recovery = directory.recovery_public();
        let listed = self.sync.transport.list(workpack_id)?;
        let fold = self.service.view(workpack_id)?;
        epochs.insert(ContentKeyId::FIRST_EPOCH);
        for event in self.store.events_of_type(workpack_id, "KeyEpochRotated")? {
            if let EventBody::KeyEpochRotated(rotated) = &event.payload.body
                && fold.key_commitment(rotated.new_epoch).is_some()
            {
                epochs.insert(rotated.new_epoch);
            }
        }
        let mut moved = Ok(());
        // The old kit also opens a grant this PC made whose event it does not hold, after a restore. A grant of
        // another PC for a key that no rotation names proves nothing, and must not hold the tender back. Nor does
        // anything that is no grant at all, such as a folder or a huge file under the name of one.
        for name in &listed {
            let Some(ObjectKind::RecoveryGrant { epoch }) = name.kind() else { continue };
            if epochs.contains(&epoch) {
                continue;
            }
            match self.sync.transport.get(workpack_id, name) {
                Ok(bytes) => {
                    let made_here = grant::verify(&bytes, name, workpack_id, &directory)
                        .is_ok_and(|meta| meta.granted_by == self.device_id());
                    if made_here {
                        epochs.insert(epoch);
                    }
                }
                Err(error) if error.kind == PortErrorKind::Unavailable => moved = Err(error.into()),
                // Taken away since the listing. Nobody can say whose it was, and a grant of a key held here does no harm.
                Err(error) if error.kind == PortErrorKind::NotFound => {
                    if self.sync.vault.load(ContentKeyId { workpack_id, epoch })?.is_some() {
                        epochs.insert(epoch);
                    }
                }
                Err(_) => {}
            }
        }
        for epoch in epochs {
            if let Err(error) = self.rewrite_one_recovery_grant(workpack_id, epoch, &directory, &recovery) {
                moved = Err(error);
            }
        }
        moved
    }

    /// A grant already in the slot is destroyed first, because a taken name refuses different bytes and because the
    /// old kit opens it. A PC that stops between the two leaves an empty slot. The next pull fills it, or the next sync
    /// for an epoch that no event names.
    fn rewrite_one_recovery_grant(
        &self,
        workpack_id: WorkpackId,
        epoch: u32,
        directory: &VerifiedDirectory,
        recovery: &RecoveryPublic,
    ) -> Result<(), AppError> {
        let name = ObjectName::recovery_grant(epoch);
        let _granting = self.sync.granting();
        let existing = match self.sync.transport.get(workpack_id, &name) {
            Err(error) if error.kind == PortErrorKind::NotFound => None,
            read => Some(read?),
        };
        let Some(key) = self.sync.vault.load(ContentKeyId { workpack_id, epoch })? else {
            if existing.is_some() {
                return Err(AppError::Port(PortError::new(
                    PortErrorKind::Unavailable,
                    "this PC does not hold the tender key needed to rewrite a recovery grant",
                )));
            }
            return Ok(());
        };
        let signed = existing.as_ref().and_then(|bytes| grant::verify(bytes, &name, workpack_id, directory).ok());
        // While the start of an epoch is contested, the grant in the slot can be the only one of the right key. After a
        // restore this PC can lack the event that names the key, and then its own grant is of the key it holds.
        let made_here = signed.as_ref().is_some_and(|meta| meta.granted_by == self.device_id());
        let unnamed = made_here && self.service.view(workpack_id)?.key_commitment(epoch).is_none();
        if existing.is_some() && !unnamed && !self.sync.holds_committed_key(workpack_id, epoch)? {
            return Err(EPOCH_CONTESTED.into());
        }
        let creation = signed.and_then(|meta| meta.creation);
        let issued = grant::issue(&key, GrantTo::Recovery(recovery), &self.identity, creation, self.entropy.as_ref())?;
        if let Some(bytes) = existing {
            if unnamed {
                let mut local = self.lock_local()?;
                local.waits_for_the_kit.entry(workpack_id).or_default().insert(epoch);
                save_local(&self.data_dir, &local)?;
            }
            self.sync.transport.destroy(workpack_id, &name, &bytes)?;
        }
        self.sync.transport.put(workpack_id, &issued.name, &issued.bytes)?;
        Ok(())
    }

    pub(crate) fn actor_after_first_pull(&self, workpack_id: WorkpackId) -> Result<Actor, AppError> {
        if !self.history.pulled_since_start(workpack_id)? {
            match self.pull(workpack_id) {
                Err(AppError::Port(error)) if error.kind == PortErrorKind::Unavailable => {}
                // The sequencer's PC may not write before it has pulled, and is told that its clock is why it could not.
                Err(AppError::Port(CLOCK_OFF))
                    if self.service.view(workpack_id)?.sequencer != Some(self.device_id()) => {}
                pulled => pulled?,
            }
        }
        Ok(self.actor()?)
    }

    fn take_in(&self, workpack_id: WorkpackId) -> Result<PullReport, AppError> {
        let _reading = self.reading_events();
        self.sync.pull(workpack_id)
    }

    fn reading_events(&self) -> RwLockReadGuard<'_, ()> {
        self.kit_change.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn pull(&self, workpack_id: WorkpackId) -> Result<(), AppError> {
        let pulled = self.take_in(workpack_id)?;
        if self.store.shredded(workpack_id)?.is_some() {
            self.leave_shredded(workpack_id)?;
        }
        self.lock_earlier_pulls()?.push((workpack_id, pulled));
        Ok(())
    }

    pub(crate) fn push(&self) -> Result<(), AppError> {
        self.sync.push().stopped.map_or(Ok(()), |error| Err(error.into()))
    }

    /// Confirms the tender's retention shred request from this PC, after a pull, once the
    /// software rule allows it: this PC's own clock is past retention counted from the moment it
    /// first held the close ([`WorkPackService::confirm_retention_shred`]). Every sync does this
    /// by itself when the time comes; this runs it now, and before then it is refused with
    /// `RetentionNotReached`. A PC that did not create the tender is refused with
    /// [`ONLY_THE_CREATORS_PC_CONFIRMS`].
    pub fn confirm_shred(&self, workpack_id: WorkpackId) -> Result<EventId, AppError> {
        self.pull(workpack_id)?;
        let created_here = |e: &RecordedEvent| e.meta.device_id == self.device_id();
        let confirmation = match self.service.confirm_retention_shred(workpack_id, &self.actor()?) {
            Err(AppError::Domain(DomainError::NotAllowed))
                if !self.store.events_of_type(workpack_id, "TenderCreated")?.iter().any(created_here) =>
            {
                Err(ONLY_THE_CREATORS_PC_CONFIRMS.into())
            }
            done => done,
        }?;
        self.push()?;
        if self.store.shredded(workpack_id)?.is_some() {
            self.leave_shredded(workpack_id)?;
        }
        Ok(confirmation)
    }

    pub(crate) fn applied_shred_request(
        &self,
        workpack_id: WorkpackId,
        fold: &Fold,
    ) -> Result<Option<EventId>, AppError> {
        let applied: BTreeSet<EventId> = fold.applied().collect();
        Ok(self
            .store
            .events(workpack_id)?
            .into_iter()
            .find(|e| {
                applied.contains(&e.meta.event_id) && matches!(e.payload.body, EventBody::TenderShredRequested(_))
            })
            .map(|e| e.meta.event_id))
    }

    /// Whether this PC still holds a tender's key of one epoch.
    pub fn holds_key(&self, workpack_id: WorkpackId, epoch: u32) -> PortResult<bool> {
        Ok(self.store.load(ContentKeyId { workpack_id, epoch })?.is_some())
    }

    /// The Work Packs this PC takes part in.
    pub fn workpacks(&self) -> PortResult<Vec<WorkpackId>> {
        Ok(self.lock_local()?.workpacks.iter().copied().collect())
    }

    /// Checks this PC's hash-chained audit log (C-14).
    pub fn verify_audit_log(&self) -> Result<(), AuditError> {
        kotev_audit::verify_log(self.store.as_ref())
    }

    /// The audit log as a report signed by this PC, for a client's auditor.
    pub fn export_audit_log(&self) -> Result<Vec<u8>, AuditError> {
        kotev_audit::export(self.store.as_ref(), &self.identity, self.clock.now())
    }

    pub(crate) fn lock_local(&self) -> PortResult<MutexGuard<'_, LocalState>> {
        self.local.lock().map_err(|_| PortError::new(PortErrorKind::Unavailable, "local state lock poisoned"))
    }

    fn lock_without_a_tender(&self) -> PortResult<MutexGuard<'_, WithoutATender>> {
        self.without_a_tender
            .lock()
            .map_err(|_| PortError::new(PortErrorKind::Unavailable, "folder record lock poisoned"))
    }

    /// Directories are left out: every pull files this PC's own, and a new one counts only once
    /// adopted, which changes the pin.
    fn listing(&self, workpack_id: WorkpackId) -> Option<Sha256Hex> {
        let folder = self.place.dir().join(workpack_id.to_string());
        let mut names = self.sync.transport.list(workpack_id).ok()?;
        names.sort_unstable();
        let mut listed = Vec::new();
        for name in names.iter().filter(|name| !matches!(name.kind(), Some(ObjectKind::Directory { .. }))) {
            let file = fs::symlink_metadata(folder.join(name.as_str())).ok()?;
            listed.push(format!("{} {} {:?}", name.as_str(), file.len(), file.modified().ok()?));
        }
        Some(Sha256Digest.sha256(listed.join("\n").as_bytes()))
    }

    fn lock_earlier_pulls(&self) -> PortResult<MutexGuard<'_, Vec<(WorkpackId, PullReport)>>> {
        self.earlier_pulls.lock().map_err(|_| PortError::new(PortErrorKind::Unavailable, "pull report lock poisoned"))
    }

    /// Indexes one local file's chunks into this PC's private FTS5 + sqlite-vec Heritage index.
    pub fn index_local_file(&self, file: &SourceFile<'_>, chunks: &[NewChunk<'_>]) -> PortResult<Vec<i64>> {
        self.store.index_file(file, chunks)
    }

    /// Saves a verified Final Polish suggestion to this PC's local encrypted store.
    pub fn save_suggestion(&self, workpack_id: WorkpackId, suggestion: &Suggestion) -> Result<(), CommandError> {
        let said = serde_json::to_vec(suggestion).map_err(|_| CommandError::new(ErrorCode::Invalid))?;
        let change = self.entry_over("SuggestionDrafted", &suggestion.suggestion_id.to_string(), &said)?;
        Ok(self.store.save_suggestion(workpack_id, suggestion, Some(self.clock.now()), change)?)
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// The shared Work Pack folder. Paths stay in Rust (C-19).
    pub(crate) fn workpack_dir(&self) -> PathBuf {
        self.place.dir()
    }

    /// Drops what this PC remembers about the listings of the place it used before: a new place
    /// with the same listing may hold other files.
    pub(crate) fn forget_what_the_last_folder_held(&self) -> PortResult<()> {
        *self.lock_without_a_tender()? = WithoutATender::default();
        self.lock_earlier_pulls()?.clear();
        Ok(())
    }

    /// Reads an encrypted Final Polish release artifact stored inside SQLCipher (FR-35).
    pub fn release_file(
        &self,
        workpack_id: WorkpackId,
        round: u32,
    ) -> PortResult<Option<kotev_store::StoredReleaseFile>> {
        self.store.release_file(workpack_id, round)
    }

    /// Reads local OCR provenance for one ingested tender page (never synced).
    pub fn tender_page_provenance(
        &self,
        tender_id: WorkpackId,
        doc_id: DocId,
        page: kotev_domain::tender::PageNo,
    ) -> PortResult<Option<kotev_store::TenderPageProvenance>> {
        self.store.tender_page_provenance(tender_id, doc_id, page)
    }

    /// Lists local OCR/parsing ledger rows recorded for one tender (never synced).
    pub fn ocr_runs_for_tender(&self, tender_id: WorkpackId) -> PortResult<Vec<kotev_store::StoredOcrRun>> {
        self.store.ocr_runs_for_tender(tender_id)
    }

    /// Whether the underlying file-backed SQLCipher connection is currently closed in RAM (FR-74).
    pub fn store_is_sealed(&self) -> bool {
        self.store.is_sealed()
    }

    /// Returns the shared `WorkerClient` when a parsing worker executable is configured in
    /// `settings.json` or discovered via `discover_bundled_worker`.
    pub fn worker_client(&self) -> Option<Arc<WorkerClient>> {
        let cmd = self.worker_command.as_ref()?;
        let client = self.worker_slot.get_or_init(|| {
            let idle = crate::mode_a::worker_idle_timeout_for(crate::mode_a::detected_hardware_tier());
            Arc::new(
                WorkerClient::new(cmd.clone(), Duration::from_secs(60))
                    .with_document_timeout(DOCUMENT_TIMEOUT)
                    .with_idle_timeout(idle),
            )
        });
        Some(Arc::clone(client))
    }

    /// Stops the shared parsing worker subprocess if one is alive; returns `true` only when a live
    /// child was stopped.
    pub fn stop_worker(&self) -> bool {
        self.worker_slot.get().is_some_and(|worker| worker.stop_worker())
    }

    /// Stops the shared parsing worker subprocess without blocking on an active request.
    fn try_stop_worker(&self) -> bool {
        self.worker_slot.get().is_some_and(|worker| worker.try_stop_worker())
    }

    /// Evicts the shared parsing worker subprocess when it has been idle past its RAM-tier timeout.
    pub fn evict_idle_worker(&self) -> bool {
        self.worker_slot.get().is_some_and(|worker| worker.evict_if_idle())
    }

    /// Offline activation challenge code carrying only `key_id` and `DeviceHash` (FR-70).
    pub fn activation_challenge(&self) -> PortResult<String> {
        let actor = self.actor()?;
        Ok(ActivationChallenge::for_device(actor.key_id, self.device_id()).code())
    }

    /// Verifies a signed offline licence file against `vendor_key` and raises N-14 when expiring (FR-70, FR-104, E-11).
    pub fn verify_licence(
        &self,
        bytes: &[u8],
        vendor_key: &VerifyingKey,
    ) -> PortResult<Result<(VerifiedLicence, LicenceStanding), LicenceError>> {
        let now = self.clock.now();
        let verified = match verify_licence_doc(bytes, vendor_key, self.device_id(), now) {
            Ok(verified) => verified,
            Err(err) => return Ok(Err(err)),
        };
        let standing = verified.standing(now);
        if matches!(standing, LicenceStanding::ExpiresWithin30Days | LicenceStanding::ExpiresWithin7Days) {
            let days_left = u32::try_from(verified.days_to_expiry(now).max(0)).unwrap_or(u32::MAX);
            let alert = new_in_app_alert(
                self.ids.next(),
                None,
                "N-14",
                Some(verified.licence().key_id),
                &AlertDetail::LicenceExpiring { days_left },
                now,
                // Once at 30 days and once at 7, not once a day.
                format!("N-14/{}/{standing:?}", verified.licence().licence_id),
            )?;
            let _ = self.store.record_in_app_alert(&alert);
        }
        Ok(Ok((verified, standing)))
    }

    /// Verifies and persists a signed offline licence inside SQLCipher so startup checks run automatically.
    pub fn install_licence(
        &self,
        bytes: &[u8],
        vendor_key: &VerifyingKey,
    ) -> PortResult<Result<(VerifiedLicence, LicenceStanding), LicenceError>> {
        match self.verify_licence(bytes, vendor_key)? {
            Ok(verified) => {
                self.store.save_local_licence(bytes, self.clock.now())?;
                Ok(Ok(verified))
            }
            Err(err) => Ok(Err(err)),
        }
    }

    /// Verifies the persisted offline licence (if installed), emitting N-14 when within 30 days of expiry.
    pub fn check_stored_licence(
        &self,
        vendor_key: &VerifyingKey,
    ) -> PortResult<Option<Result<(VerifiedLicence, LicenceStanding), LicenceError>>> {
        let Some(bytes) = self.store.local_licence()? else {
            return Ok(None);
        };
        let checked = self.verify_licence(&bytes, vendor_key)?;
        if checked == Err(LicenceError::Expired) {
            let _ = self.store.record_in_app_alert(&new_in_app_alert(
                self.ids.next(),
                None,
                "N-14",
                self.actor().ok().map(|actor| actor.key_id),
                &AlertDetail::LicenceExpired,
                self.clock.now(),
                format!("N-14/expired/{}", hex::encode(<sha2::Sha256 as sha2::Digest>::digest(&bytes))),
            )?);
        }
        Ok(Some(checked))
    }

    /// Walks allowed local folders incrementally and records N-15 when complete (FR-10, FR-11, FR-12, UC-03).
    pub fn index_heritage_folders(&self) -> PortResult<IndexSummary> {
        self.indexing.without_text.forget();
        self.index_folders_until(&|| false, None)
    }

    /// The same walk in the background. It ends before the next file once a person uses the app, the
    /// PC runs on its battery or the app is `closing`, and the next run goes on from there (UC-03).
    pub fn index_heritage_folders_while_idle(&self, closing: &AtomicBool) -> PortResult<IndexSummary> {
        self.index_folders_until(
            &|| {
                closing.load(Ordering::Relaxed)
                    || self.user_recently_active()
                    || indexing_paused_on_battery()
                    || self.generation_conflicts_with_worker()
            },
            Some(15),
        )
    }

    fn index_folders_until(&self, stop: &dyn Fn() -> bool, max_cpu_percent: Option<u8>) -> PortResult<IndexSummary> {
        let now = self.clock.now();
        // Also finishes a removal that a crash cut short.
        let (rules, _) = forget_files_outside(&self.store, &self.indexing.folder_list)?;
        if !rules.iter().any(|rule| rule.rule == kotev_store::FolderRuleKind::Allow) {
            self.store.tidy_word_index(stop)?;
            return Ok(IndexSummary::default());
        }
        let worker = self.worker_client();
        let embedder = self.embedder_client();
        let measured_embedder =
            embedder.as_ref().map(|(e, pid)| crate::analytics::TelemetryEmbedder::new(e, self, *pid));
        let summary = index_selected_folders(
            self.store.as_ref(),
            worker.as_deref().map(|w| w as &dyn kotev_app::ports::DocumentParser),
            measured_embedder.as_ref().map(|e| e as &dyn kotev_app::ports::Embedder),
            self.ids.as_ref(),
            now,
            &RunLimits {
                stop,
                without_text: &self.indexing.without_text,
                folder_list: &self.indexing.folder_list,
                max_cpu_percent,
            },
        )?;
        self.store.tidy_word_index(stop)?;
        if summary.ended_early {
            return Ok(summary);
        }
        let alert = new_in_app_alert(
            self.ids.next(),
            None,
            "N-15",
            self.actor().ok().map(|a| a.key_id),
            &AlertDetail::IndexingFinished { files_indexed: summary.files_indexed, files_locked: summary.files_locked },
            now,
            "N-15/first-run".to_owned(),
        )?;
        let _ = self.store.record_in_app_alert(&alert);
        Ok(summary)
    }

    /// Re-indexes one changed heritage file and re-runs matches for open requirements (E-08).
    pub fn index_changed_heritage_file(&self, path: &std::path::Path) -> PortResult<IndexSummary> {
        if self.generation_conflicts_with_worker() {
            return Ok(IndexSummary::default());
        }
        let now = self.clock.now();
        let worker = self.worker_client();
        let embedder = self.embedder_client();
        let measured_embedder =
            embedder.as_ref().map(|(e, pid)| crate::analytics::TelemetryEmbedder::new(e, self, *pid));
        let summary = crate::indexer::index_changed_file(
            self.store.as_ref(),
            worker.as_deref().map(|w| w as &dyn kotev_app::ports::DocumentParser),
            measured_embedder.as_ref().map(|e| e as &dyn kotev_app::ports::Embedder),
            self.ids.as_ref(),
            now,
            &self.indexing.folder_list,
            path,
        )?;
        self.rerun_open_matches()?;
        Ok(summary)
    }

    /// Re-runs heritage matches for open requirements in this key holder's own sections (E-08).
    pub fn rerun_open_matches(&self) -> PortResult<()> {
        let Ok(actor) = self.actor() else { return Ok(()) };
        for workpack_id in self.workpacks()? {
            let Ok(view) = self.service.view(workpack_id) else { continue };
            let mine: BTreeSet<_> = owned_sections(&view.state, actor.key_id).map(|s| s.section_id).collect();
            let today = view.state.today(self.clock.now());
            for req in view.state.requirements.values() {
                // "Met" whose document is still missing needs the search as much as an open one.
                if !mine.contains(&req.section_id) || req.score(today) == Score::Full {
                    continue;
                }
                let hits = kotev_heritage::hybrid_search(self.store.as_ref(), None, req.quote.as_str(), 5)?;
                let stored: Vec<(i64, f64)> = hits.iter().map(|hit| (hit.chunk_rowid, hit.score)).collect();
                self.store.replace_requirement_matches(&req.req_id.to_string(), &stored)?;
            }
        }
        Ok(())
    }

    /// Makes the index hold no file that the rules leave out, down to the words of it (FR-10, FR-16).
    pub(crate) fn apply_heritage_rules(&self) -> PortResult<()> {
        let (_, forgotten) = forget_files_outside(&self.store, &self.indexing.folder_list)?;
        if forgotten > 0 {
            self.store.tidy_word_index(&|| false)?;
        }
        Ok(())
    }

    /// The heritage folder rules this PC holds.
    pub fn heritage_folder_rules(&self) -> PortResult<Vec<kotev_store::HeritageFolderRule>> {
        self.store.heritage_folders()
    }

    /// Wipes this PC's heritage index so a later search finds nothing.
    pub fn wipe_heritage_index(&self) -> PortResult<()> {
        self.store.wipe_heritage_index()
    }

    /// Grants the tender keys in use to every active PC (enrol a PC, step 2 of key delivery).
    pub fn deliver_keys(&self, workpack_id: WorkpackId) -> Result<(), AppError> {
        if !self.actor()?.is_authority() {
            return Err(DomainError::NotAllowed.into());
        }
        let epoch =
            self.service.view(workpack_id)?.state.tender.as_ref().map(|t| t.key_epoch).ok_or(DomainError::NoTender)?;
        self.sync.deliver_keys(workpack_id, epoch)?;
        Ok(())
    }

    /// OS disk encryption posture for `data_dir` (FR-101).
    pub fn disk_encryption_status(&self) -> DiskEncryptionStatus {
        check_disk_encryption(&self.data_dir, self.require_disk_encryption)
    }

    /// True when a user command touched this PC in the last 30 seconds, so indexing can pause.
    pub fn user_recently_active(&self) -> bool {
        const ACTIVE_MS: i64 = 30_000;
        let lock = self.passcode_lock.lock().unwrap_or_else(PoisonError::into_inner);
        self.clock.now().get().saturating_sub(lock.last_activity().get()) < ACTIVE_MS
    }

    pub(crate) fn draft_staging_dir(&self) -> PathBuf {
        self.data_dir.join("draft-staging")
    }

    pub(crate) fn extract_draft_text(
        &self,
        tender_id: WorkpackId,
        version_id: VersionId,
        bytes: &[u8],
    ) -> Option<String> {
        let ext = match crate::bid_pack::DraftContent::of(bytes) {
            crate::bid_pack::DraftContent::Text(text) => return Some(text),
            crate::bid_pack::DraftContent::File(ext)
                if matches!(ext, "docx" | "pdf" | "xlsx" | "pptx" | "png" | "jpg") =>
            {
                ext
            }
            crate::bid_pack::DraftContent::File(_) => return None,
        };
        if bytes.len() > MAX_DRAFT_PARSE_BYTES {
            return None;
        }
        let sha = crate::bid_pack::sha256_of(bytes).ok()?;
        let key = (tender_id, version_id, sha);
        let (expected_epoch, cached) =
            self.draft_text_cache.lock().unwrap_or_else(PoisonError::into_inner).lookup(&key);
        if let Some(cached) = cached {
            return Some(cached);
        }
        if self.generation_conflicts_with_worker() {
            return None;
        }
        let worker = self.worker_client()?;
        let tender_dir = self.draft_staging_dir().join(tender_id.to_string());
        let name = format!("{}.{ext}", self.ids.next());
        let staged = crate::files::stage_private_file(&tender_dir, &name, bytes).ok()?;
        let parsed = worker.parse(staged.path());
        drop(staged);
        let parsed = parsed.ok()?;
        let joined = parsed
            .pages
            .into_iter()
            .map(|page| page.text)
            .filter(|text| !text.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");
        if joined.trim().is_empty() {
            return None;
        }
        if !self.store.is_sealed() && matches!(self.store.shredded(tender_id), Ok(None)) {
            self.draft_text_cache.lock().unwrap_or_else(PoisonError::into_inner).insert_if_current(
                expected_epoch,
                key,
                joined.clone(),
            );
        }
        Some(joined)
    }

    pub(crate) fn clear_draft_text_cache(&self) {
        self.draft_text_cache.lock().unwrap_or_else(PoisonError::into_inner).clear_all();
    }

    pub(crate) fn clear_interrogation_cache(&self) {
        self.interrogation_cache.lock().unwrap_or_else(PoisonError::into_inner).clear_all();
    }

    fn seal_locked_store(&self) -> PortResult<bool> {
        let was_sealed = self.store.is_sealed();
        self.clear_interrogation_cache();
        self.clear_draft_text_cache();
        crate::files::purge_private_dir(&self.draft_staging_dir());
        let res = self.store.seal_connection();
        self.clear_draft_text_cache();
        res?;
        Ok(!was_sealed)
    }

    fn stop_worker_on_lock(&self, just_sealed: bool) {
        if just_sealed {
            let _ = self.stop_worker();
        } else {
            let _ = self.try_stop_worker();
        }
    }

    /// Current passcode lock status with idle timeout check (FR-74).
    pub fn app_lock_status(&self) -> PortResult<AppLockStatus> {
        let (status, sealed_transition) = {
            let mut lock = self.passcode_lock.lock().unwrap_or_else(PoisonError::into_inner);
            let status = lock.status(self.clock.now());
            let transition = if status.locked { Some(self.seal_locked_store()?) } else { None };
            (status, transition)
        };
        if let Some(just_sealed) = sealed_transition {
            self.stop_worker_on_lock(just_sealed);
        }
        Ok(status)
    }

    /// Passive lock check for background polling (e.g. `sync_status`): enforces idle expiry
    /// without extending the idle timer (FR-74).
    pub fn check_unlocked(&self) -> Result<(), crate::error::CommandError> {
        let sealed_transition = {
            let mut lock = self.passcode_lock.lock().unwrap_or_else(PoisonError::into_inner);
            if lock.status(self.clock.now()).locked { Some(self.seal_locked_store()?) } else { None }
        };
        if let Some(just_sealed) = sealed_transition {
            self.stop_worker_on_lock(just_sealed);
            return Err(crate::error::CommandError::new(crate::error::ErrorCode::Denied));
        }
        Ok(())
    }

    /// Rejects access while the local passcode lock is engaged and refreshes the idle timer
    /// for user-initiated commands (FR-74).
    pub fn ensure_unlocked(&self) -> Result<(), crate::error::CommandError> {
        let now = self.clock.now();
        let sealed_transition = {
            let mut lock = self.passcode_lock.lock().unwrap_or_else(PoisonError::into_inner);
            if lock.status(now).locked {
                Some(self.seal_locked_store()?)
            } else {
                lock.touch(now);
                None
            }
        };
        if let Some(just_sealed) = sealed_transition {
            self.stop_worker_on_lock(just_sealed);
            return Err(crate::error::CommandError::new(crate::error::ErrorCode::Denied));
        }
        Ok(())
    }

    pub fn configure_app_lock(&self, passcode: &str, timeout_minutes: u32) -> PortResult<AppLockStatus> {
        let now = self.clock.now();
        let outcome = {
            let mut lock = self.passcode_lock.lock().unwrap_or_else(PoisonError::into_inner);
            if lock.status(now).locked {
                Err(self.seal_locked_store()?)
            } else {
                let applied_timeout =
                    configure_passcode(self.secrets.as_ref(), passcode, timeout_minutes, self.entropy.as_ref())?;
                lock.mark_configured(applied_timeout, now);
                Ok(lock.status(now))
            }
        };
        match outcome {
            Ok(status) => Ok(status),
            Err(just_sealed) => {
                self.stop_worker_on_lock(just_sealed);
                Err(PortError::new(PortErrorKind::Denied, "unlock before changing passcode"))
            }
        }
    }

    pub fn unlock_app(&self, passcode: &str) -> PortResult<bool> {
        let now = self.clock.now();
        if !verify_passcode(self.secrets.as_ref(), passcode, now, self.entropy.as_ref())? {
            return Ok(false);
        }
        let db_key = store_key(self.secrets.as_ref(), self.entropy.as_ref())?;
        {
            let mut lock = self.passcode_lock.lock().unwrap_or_else(PoisonError::into_inner);
            self.store.reopen_connection(&db_key)?;
            lock.unlock(self.clock.now());
        }
        self.check_licence();
        Ok(true)
    }

    pub fn lock_app_now(&self) -> PortResult<AppLockStatus> {
        let (status, sealed_transition) = {
            let mut lock = self.passcode_lock.lock().unwrap_or_else(PoisonError::into_inner);
            lock.lock_now();
            let status = lock.status(self.clock.now());
            let transition = if status.locked { Some(self.seal_locked_store()?) } else { None };
            (status, transition)
        };
        if let Some(just_sealed) = sealed_transition {
            self.stop_worker_on_lock(just_sealed);
        }
        Ok(status)
    }

    /// [`Self::clear_shredded`]. A file on this PC that another program holds open is an error. What stands in the way of
    /// a sealed key is not: the next sync goes on with it, and reports it.
    fn leave_shredded(&self, workpack_id: WorkpackId) -> PortResult<()> {
        self.clear_shredded(workpack_id)?.files
    }

    /// Deletes the files a shredded tender left on this PC, and the sealed copies of its keys. The tender stays on
    /// this PC's list for as long as one of them is left, so each sync goes on with it.
    fn clear_shredded(&self, workpack_id: WorkpackId) -> PortResult<Cleared> {
        self.interrogation_cache.lock().unwrap_or_else(PoisonError::into_inner).remove(workpack_id);
        self.draft_text_cache.lock().unwrap_or_else(PoisonError::into_inner).remove_workpack(workpack_id);
        crate::files::purge_private_dir(&self.draft_staging_dir().join(workpack_id.to_string()));
        let _ = self.stop_worker();
        let trail_files = if self.place.is_hosted() { Ok(()) } else { self.purge_decision_trail_files(workpack_id) };
        let files = purge_release_files(&self.data_dir, workpack_id).and(trail_files);
        let unlisted = self.place.destroy_unlisted_keys(workpack_id);
        let listed = self.sync.destroy_grants(workpack_id, self.place.is_hosted());
        let mut local = self.lock_local()?;
        let changed = if listed == Ok(true) && unlisted.is_ok() && files.is_ok() {
            local.workpacks.remove(&workpack_id)
        } else {
            local.workpacks.insert(workpack_id)
        };
        if changed {
            save_local(&self.data_dir, &local)?;
        }
        Ok(Cleared { files, unlisted, listed })
    }

    /// [`Self::clear_shredded`] for each of these that was deleted. The report gets what failed, but not the keys that
    /// wait for another PC. An operator takes a deleted tender off the hosted service, which then refuses every PC, so a
    /// refusal there is no failure.
    fn leave_those_shredded(&self, workpacks: BTreeSet<WorkpackId>, report: &mut SyncReport) -> PortResult<()> {
        for workpack_id in workpacks {
            if self.store.shredded(workpack_id)?.is_none() {
                continue;
            }
            let cleared = self.clear_shredded(workpack_id).and_then(|Cleared { files, unlisted, listed }| {
                let is_away = listed.is_err_and(|error| error.kind == PortErrorKind::Unavailable);
                report.offline |= is_away;
                let keys = if is_away || self.place.is_hosted() { Ok(()) } else { unlisted.and(listed.map(|_| ())) };
                files.and(keys)
            });
            if let Err(error) = cleared {
                report.failed.insert(workpack_id, error.into());
            }
        }
        Ok(())
    }

    /// Answers a free-text question over live tender state (FR-97, UC-14) without fabricating status.
    /// Department Leads see only their own section and clauses explicitly shared with them (C-11).
    pub fn interrogate_tender(&self, workpack_id: WorkpackId, question: &str) -> Result<Answer, AppError> {
        let actor = self.actor()?;
        if self.store.shredded(workpack_id)?.is_some() {
            self.leave_shredded(workpack_id)?;
            return Err(PortError::new(PortErrorKind::NotFound, "work pack was shredded").into());
        }
        let mut state = self.service.view(workpack_id)?.state;
        if !actor.runs_the_bid() {
            let visible: BTreeSet<_> = visible_requirements(&state, actor.key_id)
                .map_err(|_| DomainError::NotAllowed)?
                .into_iter()
                .map(|r| r.req_id)
                .collect();
            state.requirements.retain(|req_id, _| visible.contains(req_id));
            state.missing_items.retain(|_, m| state.requirements.contains_key(&m.req_id));
        }
        let today = state.today(self.clock.now());
        let embedder = self.embedder_client();
        let measured = embedder.as_ref().map(|(e, pid)| crate::analytics::TelemetryEmbedder::new(e, self, *pid));
        let visible_ids: BTreeSet<_> = state.requirements.keys().copied().collect();
        let (cache_epoch, mut local_cache) = if measured.is_some() {
            self.interrogation_cache
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .snapshot_subset(workpack_id, &visible_ids)
        } else {
            (0, ClauseVectorCache::new())
        };
        let answer = answer_question_with_embedder_cached(
            &state,
            Question::Text(question),
            today,
            measured.as_ref().map(|m| m as &dyn kotev_app::ports::Embedder),
            measured.is_some().then_some(&mut local_cache),
        );
        if measured.is_some() && !local_cache.is_empty() && self.store.shredded(workpack_id)?.is_none() {
            self.interrogation_cache.lock().unwrap_or_else(PoisonError::into_inner).merge_if_current(
                cache_epoch,
                workpack_id,
                &local_cache,
            );
        }
        self.store.append(kotev_domain::audit::AuditEntry {
            ts: self.clock.now(),
            actor_key_id: actor.key_id,
            event_type: NonEmptyText::new("TenderSearch")?,
            object_id: Some(workpack_id.to_string()),
            payload_hash: Sha256Hex::parse(&hex::encode(<sha2::Sha256 as sha2::Digest>::digest(question.as_bytes())))?,
        })?;
        Ok(answer)
    }

    /// Ingests a parsed tender document or addendum, extracts requirements, runs addendum diff (E-03/N-08),
    /// and returns `(doc_id, requirements_added, superseded_count)`.
    pub fn ingest_tender_document(
        &self,
        workpack_id: WorkpackId,
        file_name: NonEmptyText,
        kind: DocKind,
        parsed: &ParsedDocument,
        readability: ReadabilityReport,
        model: Option<&dyn TextGenerator>,
    ) -> Result<(DocId, usize, usize), AppError> {
        self.ingest_tender_document_input(TenderDocumentInput {
            workpack_id,
            file_name,
            kind,
            parsed,
            readability,
            model,
            local_path: None,
        })
    }

    /// Ingests a parsed tender document described by [`TenderDocumentInput`], optionally storing its
    /// local file path strictly on this PC (never synced or sent over IPC).
    pub fn ingest_tender_document_input(
        &self,
        input: TenderDocumentInput<'_>,
    ) -> Result<(DocId, usize, usize), AppError> {
        let TenderDocumentInput { workpack_id, file_name, kind, parsed, readability, model, local_path } = input;
        let doc_id: DocId = self.ids.next().into();
        // `parsed` holds only the pages that could be read.
        let pages =
            u32::try_from(parsed.pages.len()).ok().map(|read| read.saturating_add(readability.pages_unreadable));
        let added_doc = DocumentAdded { doc_id, file_name, sha256: parsed.sha256.clone(), pages, kind, readability };
        let sections: BTreeMap<_, _> =
            self.service.view(workpack_id)?.state.sections.iter().map(|(&id, s)| (s.department, id)).collect();
        let mut alerts = Vec::new();
        // The requirements come first, because the model takes minutes. An app that locks or closes meanwhile then
        // leaves no document without them, and the user can choose the file again.
        let scanned = if matches!(kind, DocKind::Addendum { .. }) { scan_addendum(parsed) } else { scan(parsed) };
        let extracted = extract(doc_id, parsed, &scanned, &sections, model, self.ids.as_ref())
            .map_err(|_| AppError::Port(PortError::new(PortErrorKind::Invalid, "extraction failed")))?;
        // A sync during those minutes can replace a clause, so the addendum is compared with what counts now. A clause
        // replaced after this point refuses the whole document, and the user can choose the file again.
        let actor = self.actor_after_first_pull(workpack_id)?;
        let state = self.service.view(workpack_id)?.state;
        let (event, added_count, superseded_count) = match kind {
            DocKind::Addendum { .. } => {
                let live: Vec<_> =
                    state.requirements.values().filter(|r| r.doc_id != doc_id && r.is_live()).cloned().collect();
                let confirmed = state.tender.as_ref().and_then(|t| t.confirmed.as_ref().map(|c| &c.deadline));
                let draft = draft_tender_record(parsed);
                let diff = diff_addendum(&live, &extracted, &draft, AddendumScope::Partial, confirmed);
                let affected_sections: BTreeSet<SectionId> =
                    diff.event.requirements.iter().map(|r| r.section_id).collect();
                for sid in affected_sections {
                    if let Some(sec) = state.sections.get(&sid) {
                        alerts.push(new_in_app_alert(
                            self.ids.next(),
                            Some(workpack_id),
                            "N-08",
                            Some(sec.owner_key_id),
                            &AlertDetail::AddendumUpdated {
                                added: u32::try_from(diff.added.len()).unwrap_or(u32::MAX),
                                changed: u32::try_from(diff.changed.len()).unwrap_or(u32::MAX),
                                removed: u32::try_from(diff.removed.len()).unwrap_or(u32::MAX),
                            },
                            self.clock.now(),
                            format!("N-08/{doc_id}/{sid}"),
                        )?);
                    }
                }
                let added = diff.added.len() + diff.changed.len();
                let sup = diff.event.superseded.len();
                (diff.event, added, sup)
            }
            DocKind::Main | DocKind::Annex => {
                let added = extracted.event.requirements.len();
                (extracted.event, added, 0)
            }
        };
        // Nobody may have asked for the status since the idle limit passed, and then the store is still open (FR-74).
        self.check_unlocked()
            .map_err(|_| AppError::Port(PortError::new(PortErrorKind::Denied, "the app is locked")))?;
        let pages: Vec<kotev_app::ports::StoredTenderPage> = parsed
            .pages
            .iter()
            .map(|p| {
                Ok(kotev_app::ports::StoredTenderPage {
                    number: p.number.get(),
                    text: p.text.clone(),
                    ocr_used: p.ocr_used,
                    ocr_confidence: p.ocr_confidence,
                    page_kind: p.page_kind,
                    blocks_json: serialize_page_blocks(&p.blocks)?,
                })
            })
            .collect::<Result<Vec<_>, AppError>>()?;
        let ocr_run = parsed.ocr_provenance.as_ref().map(|prov| kotev_app::ports::TenderOcrRun {
            run_id: self.ids.next(),
            doc_sha256: parsed.sha256.clone(),
            engine: prov.engine.clone(),
            model_manifest_sha256: prov.model_manifest_sha256.clone(),
            languages: prov.languages.clone(),
            pages_total: u32::try_from(parsed.pages.len()).unwrap_or(u32::MAX),
            pages_ocr: prov.pages_ocr,
            mean_confidence: prov.mean_confidence,
            min_confidence: prov.min_confidence,
            created_at: self.clock.now(),
        });
        let reviews = build_requirement_reviews(&event, &extracted.review, &extracted.critical_fields)?;
        let source_path = local_path.and_then(Path::to_str);
        let artifacts = kotev_app::ports::LocalDocumentArtifacts {
            pages: &pages,
            ocr_run: ocr_run.as_ref(),
            reviews: &reviews,
            source_path,
        };
        self.service.add_document(workpack_id, &actor, added_doc, event, &artifacts)?;
        for alert in &alerts {
            let _ = self.store.record_in_app_alert(alert);
        }
        Ok((doc_id, added_count, superseded_count))
    }

    /// Records the final tender outcome on the Work Pack and archives the Success Log entry (FR-50, FR-98, E-05).
    pub fn record_outcome_and_archive(
        &self,
        workpack_id: WorkpackId,
        outcome: TenderOutcome,
        debrief: String,
        baseline_hours: u32,
        actual_hours: u32,
    ) -> Result<SuccessLogEntry, AppError> {
        self.record_outcome_and_archive_detailed(
            workpack_id,
            outcome,
            debrief,
            baseline_hours,
            actual_hours,
            None,
            None,
            None,
        )
    }

    /// Records the final tender outcome with optional structured EPC win/loss attributes.
    #[expect(clippy::too_many_arguments, reason = "structured optional outcome metadata fields")]
    pub fn record_outcome_and_archive_detailed(
        &self,
        workpack_id: WorkpackId,
        outcome: TenderOutcome,
        debrief: String,
        baseline_hours: u32,
        actual_hours: u32,
        contract_value_band: Option<String>,
        currency: Option<String>,
        because: Option<LossReason>,
    ) -> Result<SuccessLogEntry, AppError> {
        let state = self.service.view(workpack_id)?.state;
        let tender = state
            .tender
            .as_ref()
            .ok_or_else(|| AppError::Port(PortError::new(PortErrorKind::NotFound, "tender not found")))?;
        let policy = self.store.org_policy()?;
        let domain_outcome = match outcome {
            TenderOutcome::Won => Outcome::Won,
            TenderOutcome::Lost => Outcome::Lost,
            TenderOutcome::Withdrawn => Outcome::Withdrawn,
            TenderOutcome::NoBid => Outcome::NoBid,
        };
        if outcome == TenderOutcome::NoBid && tender.status == TenderStatus::Submitted {
            return Err(DomainError::WrongTenderState.into());
        }
        if tender.status == TenderStatus::Approved && matches!(outcome, TenderOutcome::Won | TenderOutcome::Lost) {
            let _ = self.execute(workpack_id, EventBody::TenderSubmitted(TenderSubmitted {}))?;
        }
        let retention_days = policy.retention_days_after_close;
        self.close_tender(workpack_id, OutcomeRecorded { outcome: domain_outcome, because, retention_days }, |line| {
            SuccessLogEntry { debrief, baseline_hours, actual_hours, contract_value_band, currency, ..line }
        })
    }

    /// Opens a fresh tender for the pinned organisation with the supplied section assignments.
    /// Names the organisation's active Authority PC as the tender's sequencer so Authority acts
    /// (`DeadlineConfirmed`, `ApprovalReleased`, key rotations) are valid even when a Bid Manager
    /// opens the Work Pack.
    pub fn create_tender_for_org(
        &self,
        title: NonEmptyText,
        buyer: Option<String>,
        reference_no: Option<String>,
        jurisdiction: Option<String>,
        sections: Vec<SectionSeed>,
    ) -> Result<WorkpackId, AppError> {
        let dir = self.org.current()?;
        let sequencer = dir
            .entries()
            .iter()
            .find(|e| {
                e.status == kotev_crypto::directory::DeviceStatus::Active
                    && e.role == kotev_domain::org::Role::Authority
            })
            .map_or_else(|| self.device_id(), |e| e.device.device_id);
        let created =
            TenderCreated { org_id: dir.org_id(), sequencer, title, buyer, reference_no, jurisdiction, sections };
        self.open_work_pack(created)
    }

    /// A pass that panicked while holding the lock left a whole value or none, so poison is ignored.
    pub(crate) fn lock_last_pass(&self) -> MutexGuard<'_, Option<PassView>> {
        self.last_pass.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn lock_waiting_kit(&self) -> MutexGuard<'_, Option<WaitingKit>> {
        self.waiting_kit.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn lock_directory_change(&self) -> MutexGuard<'_, ()> {
        self.directory_change.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn lock_last_clock_offset(&self) -> MutexGuard<'_, Option<i64>> {
        self.last_clock_offset_ms.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn lock_last_sync_offline(&self) -> MutexGuard<'_, bool> {
        self.last_sync_offline.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Points Mode A at the sidecars this run started. The session key stays in this process.
    pub fn attach_mode_a(
        &self,
        generator_url: Option<String>,
        generator_model: Option<&str>,
        embedder_url: Option<String>,
        session_key: String,
    ) {
        self.attach_mode_a_with_pids(generator_url, generator_model, None, embedder_url, None, session_key);
    }

    pub fn attach_mode_a_with_pids(
        &self,
        generator_url: Option<String>,
        generator_model: Option<&str>,
        generator_pid: Option<u32>,
        embedder_url: Option<String>,
        embedder_pid: Option<u32>,
        session_key: String,
    ) {
        *self.generator_url.lock().unwrap_or_else(PoisonError::into_inner) = (generator_url, generator_pid);
        *self.generator_model.lock().unwrap_or_else(PoisonError::into_inner) = generator_model.map(str::to_owned);
        *self.embedder_url.lock().unwrap_or_else(PoisonError::into_inner) = (embedder_url, embedder_pid);
        *self.mode_a_key.lock().unwrap_or_else(PoisonError::into_inner) = Some(zeroize::Zeroizing::new(session_key));
        self.interrogation_cache.lock().unwrap_or_else(PoisonError::into_inner).clear_all();
    }

    pub(crate) fn generator_model_name(&self) -> String {
        self.generator_model.lock().unwrap_or_else(PoisonError::into_inner).clone().unwrap_or_else(|| {
            kotev_ai::model_for(kotev_ai::ModelRole::Generation(kotev_ai::Tier::Ram16Gb))
                .map_or("generation", |entry| entry.file_name)
                .to_owned()
        })
    }

    fn mode_a_secret(&self) -> Option<String> {
        if let Some(key) = self.mode_a_key.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
            return Some(key.to_string());
        }
        std::env::var(API_KEY_ENV).ok().filter(|k| !k.is_empty())
    }

    pub(crate) fn embedder_client(&self) -> Option<(LlamaClient, Option<u32>)> {
        let (url, pid) = self.embedder_url.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let key = ApiKey::new(self.mode_a_secret()?).ok()?;
        Some((LlamaClient::new(&url?, key, Duration::from_secs(60)).ok()?, pid))
    }

    /// Tracks one active local generation turn and evicts the parsing worker on RAM-constrained tiers.
    pub(crate) fn begin_generation(&self) -> GenerationTurn<'_> {
        self.begin_generation_for_tier(crate::mode_a::detected_hardware_tier())
    }

    pub(crate) fn begin_generation_for_tier(&self, tier: kotev_ai::Tier) -> GenerationTurn<'_> {
        self.active_generators.fetch_add(1, Ordering::AcqRel);
        if crate::mode_a::worker_conflicts_with_generator(tier) {
            let _ = self.stop_worker();
        }
        GenerationTurn(self)
    }

    pub(crate) fn generation_conflicts_with_worker(&self) -> bool {
        self.active_generators.load(Ordering::Acquire) > 0
            && crate::mode_a::worker_conflicts_with_generator(crate::mode_a::detected_hardware_tier())
    }

    /// None while no local model runs. `timeout` bounds each whole request.
    pub(crate) fn generator_client(&self, timeout: Duration) -> Option<(LlamaClient, Option<u32>)> {
        let (url, pid) = self.generator_url.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let key = ApiKey::new(self.mode_a_secret()?).ok()?;
        let client = LlamaClient::new(&url?, key, timeout).ok()?;
        Some((client, pid))
    }

    pub(crate) fn last_synced_at(&self) -> PortResult<Option<UtcMillis>> {
        Ok(self.lock_local()?.last_synced_at)
    }

    pub(crate) fn workpack_folder_reachable(&self) -> bool {
        if self.place.is_hosted() {
            !*self.lock_last_sync_offline()
        } else {
            FolderTransport::new(self.place.dir()).is_ok()
        }
    }

    /// The PC that opened the tender may not have heard of the last change of the kit, so the Authority's PC then
    /// moves the tender to the kit in force.
    fn remember(&self, workpack_id: WorkpackId) -> PortResult<()> {
        // A change of the kit marks the tenders it knows and only then takes effect, so it must not fall in between.
        let _turn = self.lock_directory_change();
        let directory = self.org.current()?;
        let follows_a_change =
            directory.recovery_change().is_some() && directory.authority_device() == Some(self.identity.device_id());
        let mut local = self.lock_local()?;
        if local.workpacks.insert(workpack_id) {
            if follows_a_change {
                local.waits_for_the_kit.entry(workpack_id).or_default();
            }
            save_local(&self.data_dir, &local)?;
        }
        Ok(())
    }
}

/// Inputs for [`App::ingest_tender_document_input`].
pub struct TenderDocumentInput<'a> {
    pub workpack_id: WorkpackId,
    pub file_name: NonEmptyText,
    pub kind: DocKind,
    pub parsed: &'a ParsedDocument,
    pub readability: ReadabilityReport,
    pub model: Option<&'a dyn TextGenerator>,
    pub local_path: Option<&'a Path>,
}

impl std::fmt::Debug for TenderDocumentInput<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TenderDocumentInput")
            .field("workpack_id", &self.workpack_id)
            .field("file_name", &self.file_name)
            .field("kind", &self.kind)
            .field("readability", &self.readability)
            .field("has_model", &self.model.is_some())
            .field("has_local_path", &self.local_path.is_some())
            .finish_non_exhaustive()
    }
}

pub(crate) struct GenerationTurn<'a>(&'a App);

impl Drop for GenerationTurn<'_> {
    fn drop(&mut self) {
        self.0.active_generators.fetch_sub(1, Ordering::AcqRel);
    }
}

fn build_requirement_reviews(
    event: &kotev_domain::event::RequirementsExtracted,
    review_map: &BTreeMap<kotev_domain::ids::ReqId, BTreeSet<kotev_sectionalizer::ReviewReason>>,
    critical_map: &BTreeMap<kotev_domain::ids::ReqId, Vec<kotev_sectionalizer::CriticalField>>,
) -> Result<Vec<kotev_app::ports::StoredRequirementReview>, AppError> {
    event
        .requirements
        .iter()
        .filter_map(|req| {
            let reasons: Vec<String> =
                review_map.get(&req.req_id).map_or_default(|set| set.iter().map(|r| r.as_str().to_owned()).collect());
            let fields = critical_map.get(&req.req_id).map_or(&[][..], Vec::as_slice);
            if reasons.is_empty() && fields.is_empty() {
                return None;
            }
            Some(serialize_critical_fields(fields).map(|critical_fields_json| {
                kotev_app::ports::StoredRequirementReview { req_id: req.req_id, reasons, critical_fields_json }
            }))
        })
        .collect()
}

fn serialize_critical_fields(fields: &[kotev_sectionalizer::CriticalField]) -> Result<String, AppError> {
    let items: Vec<serde_json::Value> = fields
        .iter()
        .map(|field| {
            serde_json::json!({
                "kind": field.kind.as_str(),
                "value": field.value,
                "char_start": field.char_start,
                "char_end": field.char_end,
                "lookalike": field.lookalike,
            })
        })
        .collect();
    serde_json::to_string(&items)
        .map_err(|_| AppError::Port(PortError::new(PortErrorKind::Invalid, "serialize critical fields")))
}

fn serialize_page_blocks(blocks: &[kotev_app::ports::PageBlock]) -> Result<Option<String>, AppError> {
    if blocks.is_empty() {
        return Ok(None);
    }
    let items: Vec<serde_json::Value> = blocks
        .iter()
        .map(|block| {
            serde_json::json!({
                "kind": block.kind.as_str(),
                "char_start": block.char_start,
                "char_end": block.char_end,
                "bbox": block.bbox.map(kotev_app::ports::NormalizedBbox::to_unit_f64),
                "confidence": block.confidence,
            })
        })
        .collect();
    serde_json::to_string(&items)
        .map(Some)
        .map_err(|_| AppError::Port(PortError::new(PortErrorKind::Invalid, "serialize page blocks")))
}

fn initial_generator_url(settings: Option<&Settings>) -> Option<String> {
    settings
        .and_then(|s| s.generator_url.clone())
        .or_else(|| std::env::var("KOTEV_LLAMA_URL").ok().filter(|v| !v.trim().is_empty()))
}

/// Runs `ceremony` with the key that two shares rebuild, when it is the key of one of `kits`. The key is wiped when
/// the ceremony ends, and so is the stack that the rebuild ran on, where it leaves copies that nothing else wipes.
pub(crate) fn with_key_of<T>(
    kits: &[RecoveryPublic],
    first: &RecoveryShare,
    second: &RecoveryShare,
    ceremony: impl FnOnce(&RecoveryKey) -> Result<T, AppError>,
) -> Result<T, AppError> {
    let done = recovery_ceremony(kits, first, second, ceremony);
    zeroize::zeroize_stack::<{ 64 * 1024 }>();
    done
}

/// In a frame of its own below the caller's, so the wipe that follows can reach its copies.
#[inline(never)]
fn recovery_ceremony<T>(
    kits: &[RecoveryPublic],
    first: &RecoveryShare,
    second: &RecoveryShare,
    ceremony: impl FnOnce(&RecoveryKey) -> Result<T, AppError>,
) -> Result<T, AppError> {
    for kit in kits {
        match RecoveryKey::recover_listed(first, second, kit) {
            Err(error) if error == WRONG_FINGERPRINT => {}
            rebuilt => return ceremony(&rebuilt?),
        }
    }
    Err(WRONG_FINGERPRINT.into())
}

/// This PC's own-history record in the operating system's secret store, and the Work Packs
/// pulled since the app started. On Windows the record sits in the data folder, so a restore of
/// that folder rolls it back there (ADR-0043).
struct KeyStoreHistory {
    secrets: Arc<dyn SecretStore>,
    pulled: Mutex<BTreeSet<WorkpackId>>,
}

impl KeyStoreHistory {
    fn read(&self) -> PortResult<BTreeMap<WorkpackId, EventId>> {
        let Some(stored) = self.secrets.load(SecretName::OwnHistory)? else { return Ok(BTreeMap::new()) };
        let (halves, rest) = stored.as_chunks::<32>();
        let (pairs, odd) = halves.as_chunks::<2>();
        if !rest.is_empty() || !odd.is_empty() {
            return Err(SECRET_CORRUPT);
        }
        Ok(pairs
            .iter()
            .map(|[workpack, event]| (WorkpackId::from_bytes(*workpack), EventId::from_bytes(*event)))
            .collect())
    }

    fn lock_pulled(&self) -> PortResult<MutexGuard<'_, BTreeSet<WorkpackId>>> {
        self.pulled.lock().map_err(|_| PortError::new(PortErrorKind::Unavailable, "pull record lock poisoned"))
    }
}

impl OwnHistory for KeyStoreHistory {
    fn last_listed(&self, workpack_id: WorkpackId) -> PortResult<Option<EventId>> {
        Ok(self.read()?.get(&workpack_id).copied())
    }

    fn record_listed(&self, workpack_id: WorkpackId, event_id: Option<EventId>) -> PortResult<()> {
        // Held across the read and the write, so two pulls at once do not lose each other's record.
        let _one_writer = self.lock_pulled()?;
        let mut record = self.read()?;
        match event_id {
            Some(event_id) => record.insert(workpack_id, event_id),
            None => record.remove(&workpack_id),
        };
        let bytes: Vec<u8> = record.iter().flat_map(|(w, e)| w.to_bytes().into_iter().chain(e.to_bytes())).collect();
        self.secrets.store(SecretName::OwnHistory, &bytes)
    }

    fn pulled_since_start(&self, workpack_id: WorkpackId) -> PortResult<bool> {
        Ok(self.lock_pulled()?.contains(&workpack_id))
    }

    fn mark_pulled(&self, workpack_id: WorkpackId) -> PortResult<()> {
        self.lock_pulled()?.insert(workpack_id);
        Ok(())
    }
}

/// The Work Pack IDs of the folders in the shared folder, spelled exactly as this app writes them.
/// Nothing else in the folder is looked at: a file or a link with such a name is not a Work Pack.
fn discover(root: &Path) -> Vec<WorkpackId> {
    let Ok(entries) = fs::read_dir(root) else { return Vec::new() };
    entries
        .filter_map(|entry| {
            // `file_type` does not follow a link.
            let entry = entry.ok().filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))?;
            let name = entry.file_name().into_string().ok()?;
            name.parse::<WorkpackId>().ok().filter(|id| id.to_string() == name)
        })
        .collect()
}

struct DataDirLock(File);

impl Drop for DataDirLock {
    fn drop(&mut self) {
        // Unlock before close so a concurrent fork before execve cannot hold the flock past drop.
        let _ = self.0.unlock();
    }
}

/// One process per data folder: the own-history record lives in the OS secret store, which has
/// no compare-and-set (ADR-0045). The operating system releases the lock when the process ends,
/// so a crash never leaves the folder locked.
fn prepare_data_dir(data_dir: &Path) -> Result<DataDirLock, StartError> {
    crate::files::create_private_dir(data_dir).map_err(|_| DATA_DIR_UNAVAILABLE)?;
    let lock = lock_data_dir(data_dir)?;
    crate::files::purge_private_dir(&data_dir.join("draft-staging"));
    Ok(lock)
}

fn lock_data_dir(data_dir: &Path) -> Result<DataDirLock, StartError> {
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(data_dir.join(LOCK_FILE))
        .map_err(|_| DATA_DIR_UNAVAILABLE)?;
    match file.try_lock() {
        Ok(()) => Ok(DataDirLock(file)),
        Err(TryLockError::WouldBlock) => Err(StartError::DataFolderInUse),
        Err(TryLockError::Error(_)) => Err(DATA_DIR_UNAVAILABLE.into()),
    }
}

fn store_key(secrets: &dyn SecretStore, entropy: &dyn Entropy) -> PortResult<Zeroizing<[u8; 32]>> {
    let mut key = Zeroizing::new([0u8; 32]);
    if let Some(stored) = secrets.load(SecretName::StoreKey)? {
        key.copy_from_slice(stored.get(..32).filter(|_| stored.len() == 32).ok_or(SECRET_CORRUPT)?);
        return Ok(key);
    }
    entropy.fill(key.as_mut())?;
    secrets.store(SecretName::StoreKey, key.as_ref())?;
    Ok(key)
}

fn device_identity(
    secrets: &dyn SecretStore,
    ids: &dyn IdGenerator,
    entropy: &dyn Entropy,
) -> PortResult<DeviceIdentity> {
    if let Some(stored) = secrets.load(SecretName::DeviceIdentity)? {
        let (id, keys) = stored.split_at_checked(16).filter(|(_, keys)| keys.len() == 64).ok_or(SECRET_CORRUPT)?;
        let uuid = uuid::Uuid::from_slice(id).map_err(|_| SECRET_CORRUPT)?;
        let device_id: DeviceId = Uuid7::new(uuid).map_err(|_| SECRET_CORRUPT)?.into();
        let mut bytes = Zeroizing::new([0u8; 64]);
        bytes.copy_from_slice(keys);
        return Ok(DeviceIdentity::from_keystore_bytes(device_id, &bytes));
    }
    let device_id: DeviceId = ids.next().into();
    let identity = DeviceIdentity::generate(device_id, entropy)?;
    let mut stored = Zeroizing::new(Vec::with_capacity(80));
    stored.extend_from_slice(device_id.get().get().as_bytes());
    stored.extend_from_slice(identity.to_keystore_bytes().as_ref());
    secrets.store(SecretName::DeviceIdentity, &stored)?;
    Ok(identity)
}

fn open_place(
    workpack_dir: &Path,
    settings: Option<&Settings>,
    identity: &Arc<DeviceIdentity>,
    clock: &Arc<dyn Clock>,
) -> PortResult<Arc<WorkPackPlace>> {
    let hosted = settings
        .and_then(|s| s.workpack_url.as_deref())
        .map(|url| HostedTransport::new(url, identity.clone(), clock.clone(), Duration::from_secs(30)))
        .transpose()?
        .map(|hosted| Arc::new(hosted) as Arc<dyn Transport>);
    Ok(Arc::new(WorkPackPlace::new(workpack_dir.to_path_buf(), hosted)))
}

pub(crate) fn read_local_json<T: for<'de> Deserialize<'de>>(path: &Path) -> PortResult<Option<T>> {
    let Some(bytes) = read_local_bytes(path)? else {
        return Ok(None);
    };
    serde_json::from_slice(&bytes).map(Some).map_err(|_| LOCAL_FILE_CORRUPT)
}

fn read_local_bytes(path: &Path) -> PortResult<Option<Vec<u8>>> {
    #[cfg(unix)]
    {
        read_local_bytes_unix(path)
    }
    #[cfg(not(unix))]
    {
        match fs::metadata(path) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(DATA_DIR_UNAVAILABLE),
            Ok(meta) if !meta.is_file() || meta.len() > MAX_LOCAL_FILE_BYTES => return Err(LOCAL_FILE_CORRUPT),
            Ok(_) => {}
        }
        fs::read(path).map(Some).map_err(|_| DATA_DIR_UNAVAILABLE)
    }
}

#[cfg(unix)]
fn read_local_bytes_unix(path: &Path) -> PortResult<Option<Vec<u8>>> {
    use std::io::Read as _;
    let parent = path.parent().ok_or(DATA_DIR_UNAVAILABLE)?;
    let name = path.file_name().ok_or(DATA_DIR_UNAVAILABLE)?;
    let folder = match rustix::fs::open(
        parent,
        rustix::fs::OFlags::RDONLY
            | rustix::fs::OFlags::DIRECTORY
            | rustix::fs::OFlags::NOFOLLOW
            | rustix::fs::OFlags::CLOEXEC,
        rustix::fs::Mode::empty(),
    ) {
        Ok(fd) => File::from(fd),
        Err(rustix::io::Errno::NOENT) => return Ok(None),
        Err(_) => return Err(DATA_DIR_UNAVAILABLE),
    };
    let fd = match rustix::fs::openat(
        &folder,
        name,
        rustix::fs::OFlags::RDONLY | rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::CLOEXEC,
        rustix::fs::Mode::empty(),
    ) {
        Ok(fd) => fd,
        Err(rustix::io::Errno::NOENT) => return Ok(None),
        Err(_) => return Err(DATA_DIR_UNAVAILABLE),
    };
    let mut file = File::from(fd);
    let meta = file.metadata().map_err(|_| DATA_DIR_UNAVAILABLE)?;
    if !meta.is_file() || meta.len() > MAX_LOCAL_FILE_BYTES {
        return Err(LOCAL_FILE_CORRUPT);
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(|_| DATA_DIR_UNAVAILABLE)?;
    Ok(Some(bytes))
}

fn purge_release_files(data_dir: &Path, workpack_id: WorkpackId) -> PortResult<()> {
    let releases = data_dir.join("releases");
    let entries = match fs::read_dir(&releases) {
        Ok(entries) => entries,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err(DATA_DIR_UNAVAILABLE),
    };
    let prefix = format!("{workpack_id}-");
    for entry in entries {
        let entry = entry.map_err(|_| DATA_DIR_UNAVAILABLE)?;
        let name = entry.file_name();
        if name.to_string_lossy().starts_with(&prefix) {
            fs::remove_file(entry.path()).map_err(|_| {
                PortError::new(
                    PortErrorKind::Unavailable,
                    "a legacy plaintext release file could not be removed during shred",
                )
            })?;
        }
    }
    Ok(())
}

pub(crate) fn discover_bundled_library_notice() -> Option<PathBuf> {
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let candidates = [
        exe_dir.join("reference-library.notice.json"),
        exe_dir.join("resources").join("reference-library.notice.json"),
        #[cfg(target_os = "linux")]
        PathBuf::from("/usr/lib/KotevIQ/reference-library.notice.json"),
    ];
    candidates.into_iter().find(|path| path.is_file())
}

fn discover_bundled_worker() -> Option<WorkerCommand> {
    if let Some(explicit) = std::env::var_os("KOTEV_WORKER") {
        let path = PathBuf::from(explicit);
        if path.is_file() {
            return Some(WorkerCommand { program: path, args: Vec::new() });
        }
    }
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let bin = if cfg!(windows) { "kotev-worker.exe" } else { "kotev-worker" };
    if let Some(program) = worker_beside(&exe_dir, bin) {
        return Some(WorkerCommand { program, args: Vec::new() });
    }
    if let Some(path) = std::env::var_os("PATH")
        && let Some(program) =
            std::env::split_paths(&path).map(|dir| dir.join(bin)).find(|candidate| candidate.is_file())
    {
        return Some(WorkerCommand { program, args: Vec::new() });
    }
    discover_python_worker()
}

/// The packaged worker, in each place an installer puts it: beside the app on Windows, under `lib` on
/// Linux and under `Resources` in a macOS bundle.
fn worker_beside(exe_dir: &Path, bin: &str) -> Option<PathBuf> {
    ["", "kotev-worker", "resources/kotev-worker", "../lib/KotevIQ/kotev-worker", "../Resources/kotev-worker"]
        .into_iter()
        .map(|folder| exe_dir.join(folder).join(bin))
        .find(|path| path.is_file())
}

/// Starts the development worker from `worker/main.py` when no packaged binary is on this PC.
fn discover_python_worker() -> Option<WorkerCommand> {
    let main = find_worker_main()?;
    let python = worker_python(&main)?;
    Some(WorkerCommand { program: python, args: vec![main.into_os_string()] })
}

fn find_worker_main() -> Option<PathBuf> {
    if let Some(explicit) = std::env::var_os("KOTEV_WORKER_MAIN") {
        let path = PathBuf::from(explicit);
        if path.is_file() {
            return Some(path);
        }
    }
    let mut dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    for _ in 0..12 {
        let candidate = dir.join("worker").join("main.py");
        if candidate.is_file() {
            return Some(candidate);
        }
        if !dir.pop() {
            break;
        }
    }
    #[cfg(debug_assertions)]
    {
        let from_manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../worker/main.py");
        if from_manifest.is_file() {
            return Some(from_manifest);
        }
    }
    None
}

fn find_uv() -> Option<PathBuf> {
    let bin = if cfg!(windows) { "uv.exe" } else { "uv" };
    if let Some(path) = std::env::var_os("PATH")
        && let Some(found) = std::env::split_paths(&path).map(|dir| dir.join(bin)).find(|candidate| candidate.is_file())
    {
        return Some(found);
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    let candidate = PathBuf::from(home).join(".local").join("bin").join(bin);
    candidate.is_file().then_some(candidate)
}

fn probe_python(program: &std::ffi::OsStr) -> Option<PathBuf> {
    let output = Command::new(program)
        .args(["-c", "import sys; sys.exit(1) if sys.version_info < (3, 12) else print(sys.executable)"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let path = PathBuf::from(String::from_utf8(output.stdout).ok()?.trim());
    path.is_file().then_some(path)
}

fn worker_python(main: &Path) -> Option<PathBuf> {
    static PYTHON: OnceLock<Option<PathBuf>> = OnceLock::new();
    PYTHON
        .get_or_init(|| {
            let worker_dir = main.parent()?;
            let venv_python = if cfg!(windows) {
                worker_dir.join(".venv").join("Scripts").join("python.exe")
            } else {
                worker_dir.join(".venv").join("bin").join("python")
            };
            if venv_python.is_file() {
                return Some(venv_python);
            }
            if let Some(uv) = find_uv() {
                for prefix in
                    [&["run", "--offline", "--directory"][..], &["run", "--offline", "--no-project", "--directory"][..]]
                {
                    let Ok(output) = Command::new(&uv)
                        .args(prefix)
                        .arg(worker_dir)
                        .args(["python", "-c", "import sys; print(sys.executable)"])
                        .output()
                    else {
                        continue;
                    };
                    if output.status.success()
                        && let Ok(stdout) = String::from_utf8(output.stdout)
                    {
                        let path = PathBuf::from(stdout.trim());
                        if path.is_file() {
                            return Some(path);
                        }
                    }
                }
            }
            for candidate in ["python3", "python"] {
                if let Some(path) = probe_python(std::ffi::OsStr::new(candidate)) {
                    return Some(path);
                }
            }
            None
        })
        .clone()
}

fn save_local(data_dir: &Path, local: &LocalState) -> PortResult<()> {
    let json = serde_json::to_vec_pretty(local).map_err(|_| LOCAL_FILE_CORRUPT)?;
    write_atomically(&data_dir.join(LOCAL_FILE), &json).map_err(|_| DATA_DIR_UNAVAILABLE)
}

#[cfg(test)]
mod tests {
    use kotev_domain::fold::Reports;

    use super::*;

    fn pulled(report: PullReport) -> SyncReport {
        SyncReport { pulled: BTreeMap::from([(WorkpackId::from_bytes([1; 32]), report)]), ..SyncReport::default() }
    }

    #[test]
    fn n_17_is_raised_when_a_removed_pc_still_writes_or_the_fold_reports_something_new() {
        let event = EventId::from_bytes([2; 32]);
        let device: DeviceId = Uuid7::from_parts(1, &[0; 10]).into();
        assert!(!pulled(PullReport::default()).raises_n_17());
        assert!(pulled(PullReport { removed: vec![event], ..PullReport::default() }).raises_n_17());
        let forked = Reports { forked: BTreeMap::from([(device, BTreeSet::from([event]))]), ..Reports::default() };
        assert!(pulled(PullReport { reports: forked, ..PullReport::default() }).raises_n_17());
        let order = Reports { order_invalid: BTreeSet::from([event]), ..Reports::default() };
        assert!(pulled(PullReport { reports: order, ..PullReport::default() }).raises_n_17());
    }

    #[test]
    fn adr_0049_a_change_of_sequencer_left_unchecked_raises_n_17_and_is_named_from_every_pull() {
        let unchecked =
            |n| Reports { succession_unchecked: BTreeSet::from([EventId::from_bytes([n; 32])]), ..Reports::default() };
        let mut report = pulled(PullReport { reports: unchecked(2), ..PullReport::default() });
        let earlier = PullReport { reports: unchecked(4), ..PullReport::default() };
        report.earlier_pulls.push((WorkpackId::from_bytes([3; 32]), earlier));
        assert!(report.raises_n_17());
        let named = BTreeSet::from([EventId::from_bytes([2; 32]), EventId::from_bytes([4; 32])]);
        assert_eq!(report.succession_unchecked(), named);
    }

    #[test]
    fn adr_0049_a_keep_read_aloud_names_the_same_event_and_a_typing_error_is_refused() {
        let event = EventId::from_bytes([7; 32]);
        for keep in [Some(event), None] {
            assert_eq!(keep_from_code(&keep_code(keep).to_lowercase()), Ok(keep));
        }
        let code = keep_code(Some(event));
        let slip = format!("{}{}", if code.starts_with('0') { '1' } else { '0' }, &code[1..]);
        assert_eq!(keep_from_code(&slip), Err(readable::CODE_CHECKSUM));
        assert_eq!(keep_from_code("not a code"), Err(readable::CODE_MALFORMED));
    }

    #[test]
    fn the_packaged_worker_is_found_where_each_installer_puts_it() {
        let product: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let linux = format!("usr/lib/{}/kotev-worker/kotev-worker", product["productName"].as_str().unwrap());
        for (app, worker) in [
            ("usr/bin", linux.as_str()),
            ("KotevIQ.app/Contents/MacOS", "KotevIQ.app/Contents/Resources/kotev-worker/kotev-worker"),
            ("Program Files/KotevIQ", "Program Files/KotevIQ/kotev-worker/kotev-worker"),
        ] {
            let root = tempfile::tempdir().unwrap();
            let (app, worker) = (root.path().join(app), root.path().join(worker));
            fs::create_dir_all(&app).unwrap();
            assert_eq!(worker_beside(&app, "kotev-worker"), None);
            fs::create_dir_all(worker.parent().unwrap()).unwrap();
            fs::write(&worker, "").unwrap();
            let found = worker_beside(&app, "kotev-worker").unwrap();
            assert_eq!(found.canonicalize().unwrap(), worker.canonicalize().unwrap());
        }
    }

    #[test]
    fn n_19_is_raised_only_outside_an_hour_behind_to_ten_minutes_ahead() {
        let at = |offset_ms| SyncReport { clock_offset_ms: offset_ms, ..SyncReport::default() };
        assert!(!at(None).raises_n_19(), "nobody wrote in the last day");
        assert!(!at(Some(-60 * 60_000)).raises_n_19());
        assert!(at(Some(-60 * 60_000 - 1)).raises_n_19());
        assert!(at(Some(10 * 60_000 + 1)).raises_n_19());
    }

    fn sample_clause_cache(dim: usize) -> (kotev_domain::ids::ReqId, ClauseVectorCache) {
        struct FixedDimEmbedder(usize);
        impl kotev_app::ports::Embedder for FixedDimEmbedder {
            fn embed(&self, texts: &[&str]) -> PortResult<Vec<Vec<f32>>> {
                let mut vec = vec![0.0_f32; self.0];
                vec[0] = 1.0;
                Ok(vec![vec; texts.len()])
            }
        }
        let req_id = kotev_domain::ids::ReqId::from(Uuid7::from_parts(1, &[1; 10]));
        let req = kotev_domain::tender::Requirement {
            req_id,
            doc_id: DocId::from(Uuid7::from_parts(2, &[2; 10])),
            section_id: SectionId::from(Uuid7::from_parts(3, &[3; 10])),
            shared_with: BTreeSet::new(),
            clause_ref: Some("4.1".to_owned()),
            page: kotev_domain::tender::PageNo::new(1).unwrap(),
            quote: NonEmptyText::new("Works shall be fabricated within 50 km of the plant.").unwrap(),
            kind: kotev_domain::tender::RequirementKind::Requirement,
            mandatory: true,
            pass_fail: false,
            listed_as: None,
            read_before: Vec::new(),
            gate_ruling: None,
            counting_ruling: None,
            condition: None,
            weight: kotev_domain::tender::Weight::ONE,
            confidence: Some(kotev_domain::tender::Confidence::High),
            status: kotev_domain::tender::RequirementStatus::Extracted,
            override_reason: None,
            evidence: Vec::new(),
            superseded: None,
            extracted_at: UtcMillis::new(0).unwrap(),
        };
        let state = TenderState { requirements: BTreeMap::from([(req_id, req)]), ..TenderState::default() };
        let mut cache = ClauseVectorCache::new();
        let today = kotev_domain::time::PlainDate::new(2027, 2, 1).unwrap();
        let _ = answer_question_with_embedder_cached(
            &state,
            Question::Text("Must work be done locally?"),
            today,
            Some(&FixedDimEmbedder(dim)),
            Some(&mut cache),
        );
        (req_id, cache)
    }

    #[test]
    fn c_08_interrogation_cache_evicts_lru_drops_stale_epoch_and_removes_shredded_workpack() {
        let wp = |n: u8| WorkpackId::from_bytes([n; 32]);
        let (req_id, populated) = sample_clause_cache(2);
        let (_, dim3) = sample_clause_cache(3);
        assert_eq!(populated.len(), 1);
        assert_eq!(dim3.dimension(), Some(3));

        let mut cache = InterrogationCache::default();
        let keep = BTreeSet::from([req_id]);
        let (stale_epoch, _) = cache.snapshot_subset(wp(1), &keep);
        cache.remove(wp(1));
        cache.merge_if_current(stale_epoch, wp(1), &populated);
        assert!(cache.workpacks.is_empty(), "in-flight merge after remove must be dropped");

        let (epoch, _) = cache.snapshot_subset(wp(1), &keep);
        cache.merge_if_current(epoch, wp(1), &populated);
        assert_eq!(cache.workpacks.len(), 1);
        cache.remove(wp(1));
        assert!(cache.workpacks.is_empty());

        for idx in 1..=16_u8 {
            let (ep, _) = cache.snapshot_subset(wp(idx), &keep);
            cache.merge_if_current(ep, wp(idx), &populated);
        }
        assert_eq!(cache.workpacks.len(), MAX_CACHED_WORKPACKS);
        let _ = cache.snapshot_subset(wp(1), &keep);
        let (ep17, _) = cache.snapshot_subset(wp(17), &keep);
        cache.merge_if_current(ep17, wp(17), &populated);
        assert_eq!(cache.workpacks.len(), MAX_CACHED_WORKPACKS);
        assert!(cache.workpacks.contains_key(&wp(1)), "recently used wp(1) must stay cached");
        assert!(!cache.workpacks.contains_key(&wp(2)), "oldest wp(2) must be evicted");

        let (pre_swap_epoch, _) = cache.snapshot_subset(wp(1), &keep);
        cache.merge_if_current(pre_swap_epoch, wp(1), &dim3);
        assert_eq!(cache.workpacks.len(), 1, "dim change must clear stale workpacks");
        assert_eq!(
            cache.workpacks.get(&wp(1)).and_then(|(_, c)| c.dimension()),
            Some(3),
            "shared cache must adopt the new dimension"
        );
        cache.merge_if_current(pre_swap_epoch, wp(1), &populated);
        assert_eq!(
            cache.workpacks.get(&wp(1)).and_then(|(_, c)| c.dimension()),
            Some(3),
            "stale pre-swap dim merge must be dropped"
        );

        cache.clear_all();
        assert!(cache.workpacks.is_empty());

        let (epoch_a, _) = cache.snapshot_subset(wp(1), &keep);
        let (epoch_b, _) = cache.snapshot_subset(wp(1), &keep);
        cache.merge_if_current(epoch_b, wp(1), &dim3);
        cache.merge_if_current(epoch_a, wp(1), &populated);
        assert_eq!(
            cache.workpacks.get(&wp(1)).and_then(|(_, c)| c.dimension()),
            Some(3),
            "stale concurrent merge from empty cache must not restore old dimension"
        );
    }

    #[test]
    fn fr_74_and_c_15_draft_text_cache_enforces_epoch_byte_cap_and_lru_eviction() {
        let wp = |n: u8| WorkpackId::from_bytes([n; 32]);
        let key = |n: u8| (wp(n), kotev_testkit::fixtures::version(u64::from(n)), kotev_testkit::fixtures::sha(n));
        let mut cache = DraftTextCache::default();

        let (stale_epoch, hit) = cache.lookup(&key(1));
        assert!(hit.is_none());
        cache.clear_all();
        cache.insert_if_current(stale_epoch, key(1), "secret after lock".to_owned());
        assert!(cache.entries.is_empty(), "stale post-lock insert must be dropped");

        let (shred_epoch, _) = cache.lookup(&key(2));
        cache.remove_workpack(wp(2));
        cache.insert_if_current(shred_epoch, key(2), "secret after shred".to_owned());
        assert!(cache.entries.is_empty(), "stale post-shred insert must be dropped");

        let (oversized_epoch, _) = cache.lookup(&key(3));
        cache.insert_if_current(oversized_epoch, key(3), "x".repeat(MAX_DRAFT_CACHE_BYTES + 1));
        assert!(cache.entries.is_empty(), "draft above byte cap must not be cached");
        assert_eq!(cache.total_bytes, 0);

        for idx in 1..=32_u8 {
            let (ep, _) = cache.lookup(&key(idx));
            cache.insert_if_current(ep, key(idx), format!("draft-{idx}"));
        }
        assert_eq!(cache.entries.len(), MAX_CACHED_DRAFTS);
        assert_eq!(cache.lookup(&key(1)).1.as_deref(), Some("draft-1"));
        let (ep33, _) = cache.lookup(&key(33));
        cache.insert_if_current(ep33, key(33), "draft-33".to_owned());
        assert_eq!(cache.entries.len(), MAX_CACHED_DRAFTS);
        assert!(cache.entries.contains_key(&key(1)), "recently read draft must stay cached");
        assert!(!cache.entries.contains_key(&key(2)), "oldest draft must be evicted");

        let half = "a".repeat(MAX_DRAFT_CACHE_BYTES / 2 + 1);
        cache.clear_all();
        let (ep_a, _) = cache.lookup(&key(10));
        cache.insert_if_current(ep_a, key(10), half.clone());
        let (ep_b, _) = cache.lookup(&key(11));
        cache.insert_if_current(ep_b, key(11), half);
        assert_eq!(cache.entries.len(), 1, "byte cap must evict older entries");
        assert!(cache.entries.contains_key(&key(11)));
        assert_eq!(cache.total_bytes, MAX_DRAFT_CACHE_BYTES / 2 + 1);
    }
}
