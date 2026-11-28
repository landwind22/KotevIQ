//! The application object: every adapter of one PC wired once, for the desktop shell and for
//! the headless reminder run alike.
//!
//! The encrypted store is the event store, audit log, local policy, key vault and pin store.
//! The fold takes no roster: the sync adapter's `OrgDirectory` checks who wrote each event
//! when it opens it, and names this PC's own key holder.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use kotev_app::ports::{
    Clock, IdGenerator, ObjectName, ParsedDocument, PortError, PortErrorKind, PortResult, SectionFiles as _, Transport,
    WorkPackStore as _,
};
use kotev_app::{AppError, Bus, Deps, WorkPackService};
use kotev_audit::AuditError;
use kotev_crypto::content_key::ContentKeyId;
use kotev_crypto::directory::{self, Directory};
use kotev_crypto::enrolment::RePin;
use kotev_crypto::object::seal_object;
use kotev_crypto::{
    DeviceIdentity, DevicePublic, Entropy, KeyVault as _, OsEntropy, Sha256Digest, Sha256Names, envelope,
};
use kotev_domain::DomainError;
use kotev_domain::event::{
    EventBody, SectionVersionPublished, ShredConfirmed, ShredReason, TenderCreated, TenderShredRequested,
};
use kotev_domain::fold::{Fold, Standing};
use kotev_domain::ids::{DeviceId, DocId, EventId, Salt, SectionId, Uuid7, VersionId, WorkpackId};
use kotev_domain::org::{Actor, Package};
use kotev_domain::time::{TzName, UtcMillis};
use kotev_readiness::Rail;
use kotev_sectionalizer::{Extraction, extract, scan};
use kotev_store::Store;
use kotev_sync::round::UNREACHABLE_AFTER_MS;
use kotev_sync::{FolderTransport, OrgDirectory, PullReport, PushReport, WorkPackSync};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::files::write_atomically;
use crate::secrets::{SecretName, SecretStore, os_secret_store};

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

const STORE_FILE: &str = "kotev.db";
const LOCAL_FILE: &str = "local.json";
const SETTINGS_FILE: &str = "settings.json";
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    workpack_dir: PathBuf,
}

impl Config {
    /// Reads `settings.json` in `data_dir`, which names the Work Pack folder.
    pub fn load(data_dir: &Path) -> PortResult<Self> {
        let settings: Settings = read_local_json(&data_dir.join(SETTINGS_FILE))?.ok_or(DATA_DIR_UNAVAILABLE)?;
        Ok(Self { data_dir: data_dir.to_path_buf(), workpack_dir: settings.workpack_dir })
    }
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

/// Why the app did not start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum StartError {
    /// The operating system has no secret store the product supports. The app never falls
    /// back to keeping its keys in a file (ADR-0020).
    #[error("this operating system has no secret store the app supports")]
    NoSecretStore,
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
}

/// The Work Pack folder, looked up again on every call: a share that is not mounted when the
/// app starts must not stop it, and one that comes back is used again.
#[derive(Debug)]
struct SharedFolder(PathBuf);

impl SharedFolder {
    fn folder(&self) -> PortResult<FolderTransport> {
        FolderTransport::new(self.0.clone())
    }
}

impl Transport for SharedFolder {
    fn put(&self, workpack_id: WorkpackId, name: &ObjectName, bytes: &[u8]) -> PortResult<()> {
        self.folder()?.put(workpack_id, name, bytes)
    }

    fn list(&self, workpack_id: WorkpackId) -> PortResult<Vec<ObjectName>> {
        self.folder()?.list(workpack_id)
    }

    fn get(&self, workpack_id: WorkpackId, name: &ObjectName) -> PortResult<Vec<u8>> {
        self.folder()?.get(workpack_id, name)
    }
}

/// What one sync round did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncReport {
    pub pushed: PushReport,
    pub pulled: BTreeMap<WorkpackId, PullReport>,
    /// The Work Pack folder could not be reached this round.
    pub offline: bool,
    /// No round has succeeded for more than an hour.
    pub unreachable_for_over_an_hour: bool,
}

impl SyncReport {
    /// N-17: something synced was refused for good or by the tender rules, or the Work Pack
    /// has been out of reach for more than an hour.
    pub fn raises_n_17(&self) -> bool {
        self.unreachable_for_over_an_hour
            || self.pulled.values().any(|report| !report.refused.is_empty() || !report.rejected.is_empty())
    }
}

// The shell shares one App between the commands it runs on blocking threads.
const _: fn() = || {
    fn shared<T: Send + Sync>() {}
    shared::<App>();
};

/// One PC's KotevIQ.
#[expect(missing_debug_implementations, reason = "most fields are trait objects with nothing useful to print")]
pub struct App {
    data_dir: PathBuf,
    workpack_dir: PathBuf,
    pub(crate) store: Arc<Store>,
    identity: Arc<DeviceIdentity>,
    pub(crate) org: Arc<OrgDirectory>,
    pub(crate) service: WorkPackService,
    sync: WorkPackSync,
    pub(crate) clock: Arc<dyn Clock>,
    ids: Arc<dyn IdGenerator>,
    entropy: Arc<dyn Entropy>,
    pub(crate) time_zone: TzName,
    local: Mutex<LocalState>,
}

impl App {
    /// Starts the app on this machine. Refused, before anything is written, where the
    /// operating system has no secret store.
    pub fn start(config: &Config) -> Result<Self, StartError> {
        Self::open(config, Platform::os(&config.data_dir)?)
    }

    /// Opens, or on the first run creates, this PC's store and identity.
    ///
    /// The first run makes the store key and the device identity from the platform's random
    /// source and keeps them in its secret store. Later runs load them. A store file that the
    /// stored key does not open is refused, never replaced.
    pub fn open(config: &Config, platform: Platform) -> Result<Self, StartError> {
        fs::create_dir_all(&config.data_dir).map_err(|_| DATA_DIR_UNAVAILABLE)?;
        let db_key = store_key(platform.secrets.as_ref(), platform.entropy.as_ref())?;
        let identity =
            Arc::new(device_identity(platform.secrets.as_ref(), platform.ids.as_ref(), platform.entropy.as_ref())?);
        let store = Arc::new(Store::open(&config.data_dir.join(STORE_FILE), &db_key, Arc::new(Sha256Digest))?);
        let org =
            Arc::new(OrgDirectory::new(store.clone(), store.clone(), platform.clock.clone(), identity.device_id()));
        let deps = Deps {
            store: store.clone(),
            clock: platform.clock.clone(),
            ids: platform.ids.clone(),
            names: Arc::new(Sha256Names),
            digest: Arc::new(Sha256Digest),
            readiness: Arc::new(Rail),
            policy: store.clone(),
        };
        let service = WorkPackService::new(deps, Bus::default());
        let sync = WorkPackSync {
            service: service.clone(),
            store: store.clone(),
            transport: Arc::new(SharedFolder(config.workpack_dir.clone())),
            files: store.clone(),
            identity: identity.clone(),
            directory: org.clone(),
            vault: store.clone(),
            entropy: platform.entropy.clone(),
        };
        let local = read_local_json(&config.data_dir.join(LOCAL_FILE))?.unwrap_or_default();
        Ok(Self {
            data_dir: config.data_dir.clone(),
            workpack_dir: config.workpack_dir.clone(),
            store,
            identity,
            org,
            service,
            sync,
            clock: platform.clock,
            ids: platform.ids,
            entropy: platform.entropy,
            time_zone: platform.time_zone,
            local: Mutex::new(local),
        })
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
    pub fn enrol(&self, directory_bytes: &[u8], fingerprint_code: &str) -> PortResult<()> {
        self.org.enrol(directory_bytes, fingerprint_code, RePin::Refuse).map(|_| ())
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

    /// Runs one command as this PC's key holder. A new tender and a section version have
    /// commands of their own, because each needs a key or a file before its event.
    pub fn execute(&self, workpack_id: WorkpackId, body: EventBody) -> Result<EventId, AppError> {
        if matches!(body, EventBody::TenderCreated(_) | EventBody::SectionVersionPublished(_)) {
            return Err(USE_A_DEDICATED_COMMAND.into());
        }
        self.service.execute(workpack_id, &self.actor()?, body)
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
        let state = self.service.view(workpack_id)?.state;
        let epoch = state.tender.as_ref().map(|t| t.key_epoch).ok_or(DomainError::NoTender)?;
        let key = self.store.load(ContentKeyId { workpack_id, epoch })?.ok_or(envelope::UNKNOWN_EPOCH)?;
        let last = state.sections.get(&section_id).ok_or(DomainError::UnknownReference)?.versions.last();
        let sealed = seal_object(draft, &key, self.entropy.as_ref())?;
        let version_id = sealed.version_id;
        let body = SectionVersionPublished {
            version_id,
            section_id,
            seq: last.map_or(1, |v| v.seq.saturating_add(1)),
            parent_version_id: last.map(|v| v.version_id),
        };
        // The push refuses a version whose sealed file is missing, so the file comes first.
        self.store.keep(workpack_id, version_id, &sealed.bytes, draft)?;
        match self.service.execute(workpack_id, &self.actor()?, EventBody::SectionVersionPublished(body)) {
            Ok(_) => Ok(version_id),
            Err(error) => {
                self.store.forget_section(workpack_id, version_id)?;
                Err(error)
            }
        }
    }

    /// The decrypted draft of a section version this PC holds. It is read from the encrypted
    /// store, the only place a draft is kept.
    pub fn section_draft(&self, workpack_id: WorkpackId, version_id: VersionId) -> PortResult<Option<Vec<u8>>> {
        self.store.section_draft(workpack_id, version_id)
    }

    /// Pushes this PC's outbox, then pulls every Work Pack it takes part in and every one in
    /// the shared folder it has not seen yet. An offline folder is reported, not an error.
    pub fn sync(&self) -> Result<SyncReport, AppError> {
        let now = self.clock.now();
        let mut report = SyncReport { pushed: self.sync.push(), ..SyncReport::default() };
        report.offline = report.pushed.stopped.is_some_and(|e| e.kind == PortErrorKind::Unavailable);
        let mut candidates = self.lock_local()?.workpacks.clone();
        candidates.extend(discover(&self.workpack_dir));
        for workpack_id in candidates {
            match self.sync.pull(workpack_id) {
                Ok(pulled) => {
                    report.pulled.insert(workpack_id, pulled);
                }
                Err(AppError::Port(error)) if error.kind == PortErrorKind::Unavailable => report.offline = true,
                Err(error) => return Err(error),
            }
            if self.service.view(workpack_id)?.state.tender.is_some() {
                self.remember(workpack_id)?;
            }
        }
        let mut local = self.lock_local()?;
        if report.offline || report.pushed.stopped.is_some() {
            let since = local.last_synced_at.unwrap_or(now);
            report.unreachable_for_over_an_hour = now.get().saturating_sub(since.get()) > UNREACHABLE_AFTER_MS;
        } else {
            local.last_synced_at = Some(now);
            save_local(&self.data_dir, &local)?;
        }
        Ok(report)
    }

    /// The Authority asks to destroy a closed tender (FR-23, FR-88): writes the request if this
    /// PC has none applied yet and uploads it. Once the set of events shreds the tender (a
    /// retention request with another PC's confirmation, or an early request the recovery key
    /// attests), this PC and every other remove it on their next sync: keys, events, read
    /// models and section copies. Safe to run again after a failure.
    pub fn shred(&self, workpack_id: WorkpackId, reason: ShredReason) -> Result<(), AppError> {
        if self.store.shredded(workpack_id)?.is_some() {
            return Ok(());
        }
        let fold = self.service.view(workpack_id)?;
        if fold.shredded.is_none() && self.applied_shred_request(workpack_id, &fold)?.is_none() {
            self.execute(workpack_id, EventBody::TenderShredRequested(TenderShredRequested { reason }))?;
        }
        if let Some(error) = self.sync.push().stopped {
            return Err(error.into());
        }
        if self.service.view(workpack_id)?.shredded.is_some() { self.sync.shred(workpack_id) } else { Ok(()) }
    }

    /// Confirms the tender's applied retention shred request from this PC. A valid request is a
    /// spine event and so Final at once; the check stays as a second guard on an act that
    /// destroys the tender.
    // shortcut: the rule that this PC's own clock is past retention counted from when it first
    // held the close is not enforced, so a back-dated close is not caught here; nothing in the
    // shell calls this yet, and unit 2b adds the rule before anything does.
    pub fn confirm_shred(&self, workpack_id: WorkpackId) -> Result<EventId, AppError> {
        let fold = self.service.view(workpack_id)?;
        let request = self.applied_shred_request(workpack_id, &fold)?.ok_or(DomainError::UnknownReference)?;
        if !fold.verdict(request).is_some_and(|judged| matches!(judged.standing, Standing::Final { .. })) {
            return Err(DomainError::NotAllowed.into());
        }
        self.execute(workpack_id, EventBody::ShredConfirmed(ShredConfirmed { request }))
    }

    fn applied_shred_request(&self, workpack_id: WorkpackId, fold: &Fold) -> Result<Option<EventId>, AppError> {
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

    pub(crate) fn last_synced_at(&self) -> PortResult<Option<UtcMillis>> {
        Ok(self.lock_local()?.last_synced_at)
    }

    pub(crate) fn workpack_folder_reachable(&self) -> bool {
        FolderTransport::new(self.workpack_dir.clone()).is_ok()
    }

    fn remember(&self, workpack_id: WorkpackId) -> PortResult<()> {
        let mut local = self.lock_local()?;
        if local.workpacks.insert(workpack_id) {
            save_local(&self.data_dir, &local)?;
        }
        Ok(())
    }
}

/// The Work Pack IDs in the shared folder, spelled exactly as this app writes them. Nothing
/// else in the folder is looked at.
fn discover(root: &Path) -> Vec<WorkpackId> {
    let Ok(entries) = fs::read_dir(root) else { return Vec::new() };
    entries
        .filter_map(|entry| {
            let name = entry.ok()?.file_name().into_string().ok()?;
            name.parse::<WorkpackId>().ok().filter(|id| id.to_string() == name)
        })
        .collect()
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

fn read_local_json<T: for<'de> Deserialize<'de>>(path: &Path) -> PortResult<Option<T>> {
    match fs::metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(DATA_DIR_UNAVAILABLE),
        Ok(meta) if !meta.is_file() || meta.len() > MAX_LOCAL_FILE_BYTES => return Err(LOCAL_FILE_CORRUPT),
        Ok(_) => {}
    }
    let bytes = fs::read(path).map_err(|_| DATA_DIR_UNAVAILABLE)?;
    serde_json::from_slice(&bytes).map(Some).map_err(|_| LOCAL_FILE_CORRUPT)
}

fn save_local(data_dir: &Path, local: &LocalState) -> PortResult<()> {
    let json = serde_json::to_vec_pretty(local).map_err(|_| LOCAL_FILE_CORRUPT)?;
    write_atomically(&data_dir.join(LOCAL_FILE), &json).map_err(|_| DATA_DIR_UNAVAILABLE)
}
