//! A scripted organisation whose PCs sync through a real transport. Each PC runs the real
//! encrypted store, the real cryptography and the real Work Pack service.
#![allow(dead_code, unreachable_pub, reason = "each test file uses a different part of this scaffolding")]

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use kotev_app::ports::{Commit, ObjectName, PortError, PortErrorKind, PortResult, Transport, WorkPackStore};
use kotev_app::{Bus, Deps, WorkPackService};
use kotev_crypto::content_key::ContentKeyId;
use kotev_crypto::directory::{self, DeviceStatus, Directory, DirectoryEntry};
use kotev_crypto::enrolment::RePin;
use kotev_crypto::entropy::SeededEntropy;
use kotev_crypto::object::seal_object;
use kotev_crypto::recovery::{RecoveryKey, RecoveryShare};
use kotev_crypto::{DeviceIdentity, KeyVault as _, Sha256Digest};
use kotev_domain::event::{EventBody, RecordedEvent, SectionVersionPublished};
use kotev_domain::ids::{DeviceId, EventId, KeyId, VersionId, WorkpackId};
use kotev_domain::org::{Actor, Role};
use kotev_domain::state::Fold;
use kotev_domain::tender::{RequirementStatus, Sha256Hex};
use kotev_domain::time::UtcMillis;
use kotev_readiness::Rail;
use kotev_store::Store;
use kotev_sync::{FolderTransport, OrgDirectory, PullReport, SectionFiles, WorkPackSync};
use kotev_testkit::fakes::{ManualClock, SeqIds};
use kotev_testkit::fixtures::{evidence, id};
use kotev_testkit::{ReqSpec, World};
use tempfile::TempDir;

/// Stored bytes and the draft they decrypt to, by version.
type Copies = BTreeMap<VersionId, (Vec<u8>, Vec<u8>)>;

/// One PC's section files.
#[derive(Debug, Default)]
pub struct MemoryFiles(Mutex<Copies>);

impl MemoryFiles {
    pub fn forget(&self, version_id: VersionId) {
        self.0.lock().unwrap().remove(&version_id);
    }

    pub fn draft(&self, version_id: VersionId) -> Option<Vec<u8>> {
        self.0.lock().unwrap().get(&version_id).map(|(_, draft)| draft.clone())
    }
}

impl SectionFiles for MemoryFiles {
    fn sealed(&self, version_id: VersionId) -> PortResult<Option<Vec<u8>>> {
        Ok(self.0.lock().unwrap().get(&version_id).map(|(sealed, _)| sealed.clone()))
    }

    fn holds(&self, version_id: VersionId) -> PortResult<bool> {
        Ok(self.0.lock().unwrap().contains_key(&version_id))
    }

    fn keep(&self, version_id: VersionId, sealed: &[u8], draft: &[u8]) -> PortResult<()> {
        self.0.lock().unwrap().insert(version_id, (sealed.to_vec(), draft.to_vec()));
        Ok(())
    }
}

/// A transport whose puts start failing after a budget, as a connection that drops would.
#[derive(Debug)]
pub struct Flaky<T> {
    pub inner: T,
    puts_left: AtomicUsize,
}

impl<T> Flaky<T> {
    pub const fn new(inner: T) -> Self {
        Self { inner, puts_left: AtomicUsize::new(usize::MAX) }
    }

    pub fn allow_puts(&self, puts: usize) {
        self.puts_left.store(puts, Ordering::SeqCst);
    }
}

impl<T: Transport> Transport for Flaky<T> {
    fn put(&self, workpack_id: WorkpackId, name: &ObjectName, bytes: &[u8]) -> PortResult<()> {
        if self.puts_left.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1)).is_err() {
            return Err(PortError::new(PortErrorKind::Unavailable, "connection dropped"));
        }
        self.inner.put(workpack_id, name, bytes)
    }

    fn list(&self, workpack_id: WorkpackId) -> PortResult<Vec<ObjectName>> {
        self.inner.list(workpack_id)
    }

    fn get(&self, workpack_id: WorkpackId, name: &ObjectName) -> PortResult<Vec<u8>> {
        self.inner.get(workpack_id, name)
    }
}

/// The real store with two switches: lose the next `mark_uploaded`, as a crash right after
/// an upload would, and fail the next commit, as a full disk would.
#[derive(Debug)]
pub struct Faulty {
    pub inner: Arc<Store>,
    pub lose_marks: AtomicUsize,
    pub fail_commits: AtomicUsize,
}

pub const CRASHED: PortError = PortError::new(PortErrorKind::Unavailable, "crashed before marking");
pub const DISK_FULL: PortError = PortError::new(PortErrorKind::Unavailable, "store told to fail");

fn take_one(counter: &AtomicUsize) -> bool {
    counter.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1)).is_ok()
}

impl WorkPackStore for Faulty {
    fn events(&self, workpack_id: WorkpackId) -> PortResult<Vec<RecordedEvent>> {
        self.inner.events(workpack_id)
    }

    fn commit(&self, commit: Commit<'_>) -> PortResult<()> {
        if take_one(&self.fail_commits) { Err(DISK_FULL) } else { self.inner.commit(commit) }
    }

    fn outbox(&self, limit: usize) -> PortResult<Vec<RecordedEvent>> {
        self.inner.outbox(limit)
    }

    fn mark_uploaded(&self, event_id: EventId) -> PortResult<()> {
        if take_one(&self.lose_marks) { Err(CRASHED) } else { self.inner.mark_uploaded(event_id) }
    }
}

/// One key holder's PC: its encrypted store, its keys and its section files.
pub struct Peer {
    pub key_id: KeyId,
    /// The encrypted store. It is also this PC's key vault, pin store and audit log.
    pub store: Arc<Store>,
    /// The same store as the service and the sync adapter reach it.
    pub events: Arc<Faulty>,
    pub service: WorkPackService,
    pub sync: WorkPackSync,
    pub identity: Arc<DeviceIdentity>,
    pub org: Arc<OrgDirectory>,
    pub files: Arc<MemoryFiles>,
    pub clock: Arc<ManualClock>,
}

impl Peer {
    pub fn device_id(&self) -> DeviceId {
        self.identity.device_id()
    }

    /// This PC's key holder, as its own directory names them.
    pub fn actor(&self) -> Actor {
        self.org.current().unwrap().roster().author(self.key_id, self.device_id()).expect("a PC in its directory")
    }

    pub fn fold(&self, workpack_id: WorkpackId) -> Fold {
        self.service.view(workpack_id).unwrap()
    }

    pub fn holds_key(&self, workpack_id: WorkpackId, epoch: u32) -> bool {
        self.store.load(ContentKeyId { workpack_id, epoch }).unwrap().is_some()
    }

    pub fn queued(&self) -> Vec<EventId> {
        self.events.outbox(usize::MAX).unwrap().iter().map(|e| e.meta.event_id).collect()
    }

    pub fn pull(&self, workpack_id: WorkpackId) -> PullReport {
        self.sync.pull(workpack_id).unwrap()
    }
}

/// How each PC reaches the one shared Work Pack.
pub type TransportFor = Box<dyn Fn(&Arc<DeviceIdentity>) -> Arc<dyn Transport>>;

/// The scripted organisation: one enrolled PC per key holder, a directory the Authority
/// signed, and the printed recovery kit. No PC holds a tender key until one is granted.
pub struct Team {
    pub world: World,
    pub peers: BTreeMap<KeyId, Peer>,
    pub entropy: Arc<SeededEntropy>,
    /// The Authority's working copy of the device list. `sign_directory` publishes it.
    pub listed: Directory,
    /// The directory in force, as signed.
    pub signed: Vec<u8>,
    pub kit: [RecoveryShare; 3],
    pub recovery_fingerprint: Sha256Hex,
    transport_for: TransportFor,
    pcs_made: u64,
}

impl Team {
    pub fn new(world: World, transport_for: impl Fn(&Arc<DeviceIdentity>) -> Arc<dyn Transport> + 'static) -> Self {
        let entropy = Arc::new(SeededEntropy::new(11));
        // The recovery key exists only long enough to print the kit.
        let recovery = RecoveryKey::generate(entropy.as_ref()).unwrap();
        let listed = Directory {
            org_id: id(71),
            serial: 0,
            recovery_public: recovery.agreement_public().unwrap(),
            devices: vec![],
        };
        let mut team = Self {
            kit: recovery.split(entropy.as_ref()).unwrap(),
            recovery_fingerprint: recovery.fingerprint(),
            world,
            peers: BTreeMap::new(),
            entropy,
            listed,
            signed: Vec::new(),
            transport_for: Box::new(transport_for),
            pcs_made: 0,
        };
        let keys = [team.world.authority, team.world.bid_manager, team.world.hse_lead, team.world.finance_lead];
        let pcs: Vec<Peer> = keys
            .iter()
            .map(|key| {
                let device_id = team.world.device(*key);
                team.new_pc(*key, device_id)
            })
            .collect();
        for pc in &pcs {
            let role = team.world.actor(pc.key_id).role;
            team.listed.devices.push(entry(pc, role, DeviceStatus::Active));
        }
        team.listed.serial = 1;
        team.signed = directory::sign(&team.listed, &pcs[0].identity).unwrap();
        for pc in pcs {
            team.enrol(&pc);
            team.peers.insert(pc.key_id, pc);
        }
        team
    }

    /// A PC with its own store and keys, not yet enrolled.
    pub fn new_pc(&mut self, key_id: KeyId, device_id: DeviceId) -> Peer {
        self.pcs_made += 1;
        let identity = Arc::new(DeviceIdentity::generate(device_id, self.entropy.as_ref()).unwrap());
        let store = Arc::new(Store::open_in_memory(Arc::new(Sha256Digest)).unwrap());
        for section in [self.world.hse_section, self.world.finance_section] {
            store.set_section_publishable(section, true).unwrap();
        }
        let events = Arc::new(Faulty { inner: store.clone(), lose_marks: 0.into(), fail_commits: 0.into() });
        let clock = Arc::new(ManualClock::at(self.world.now));
        let org = Arc::new(OrgDirectory::new(store.clone(), store.clone(), clock.clone(), device_id));
        let deps = Deps {
            store: events.clone(),
            clock: clock.clone(),
            ids: Arc::new(SeqIds::from(5_000_000 + 100_000 * self.pcs_made)),
            digest: Arc::new(Sha256Digest),
            readiness: Arc::new(Rail),
            rosters: org.clone(),
            policy: store.clone(),
        };
        let service = WorkPackService::new(deps, Bus::default());
        let files = Arc::new(MemoryFiles::default());
        let sync = WorkPackSync {
            service: service.clone(),
            store: events.clone(),
            transport: (self.transport_for)(&identity),
            files: files.clone(),
            identity: identity.clone(),
            directory: org.clone(),
            vault: store.clone(),
            entropy: self.entropy.clone(),
        };
        Peer { key_id, store, events, service, sync, identity, org, files, clock }
    }

    /// The key holder confirms the Authority's code and imports the directory in force.
    pub fn enrol(&self, pc: &Peer) {
        pc.org.enrol(&self.signed, &self.authority_code(), RePin::Refuse).unwrap();
    }

    /// The code the Authority's PC shows for its key.
    pub fn authority_code(&self) -> String {
        directory::claimed_authority(&self.signed).unwrap().fingerprint_code()
    }

    /// The Authority signs the next serial of the working list and takes it up on its own PC.
    /// The other PCs learn of it through the Work Pack.
    pub fn sign_directory(&mut self) -> Vec<u8> {
        self.listed.serial += 1;
        let authority = self.peer(self.world.authority);
        let signed = directory::sign(&self.listed, &authority.identity).unwrap();
        authority.org.adopt(&signed).unwrap();
        self.signed.clone_from(&signed);
        signed
    }

    /// Marks the PC of `key` inactive in the working list, as a revocation does.
    pub fn deactivate(&mut self, device_id: DeviceId) {
        let entry = self.listed.devices.iter_mut().find(|e| e.device.device_id == device_id).unwrap();
        entry.status = DeviceStatus::Inactive;
    }

    /// UC-16: the Authority hands `key` to a successor's PC. The old PC becomes inactive, the
    /// new one is listed, the directory is signed, and the successor enrols. Returns the old PC.
    pub fn hand_over(&mut self, key: KeyId, successor_device: DeviceId) -> Peer {
        let successor = self.new_pc(key, successor_device);
        let (role, old_device) = (self.peer(key).actor().role, self.peer(key).device_id());
        self.deactivate(old_device);
        self.listed.devices.push(entry(&successor, role, DeviceStatus::Active));
        self.sign_directory();
        self.enrol(&successor);
        self.peers.insert(key, successor).expect("the PC that is replaced")
    }

    pub fn workpack_id(&self) -> WorkpackId {
        self.world.workpack_id
    }

    pub fn peer(&self, key: KeyId) -> &Peer {
        &self.peers[&key]
    }

    pub fn fold(&self, key: KeyId) -> Fold {
        self.peer(key).fold(self.workpack_id())
    }

    /// `key` runs a command on its own PC, as the shell would.
    pub fn write(&self, key: KeyId, body: EventBody) -> EventId {
        self.write_on(self.peer(key), body)
    }

    /// Runs a command on a named PC. A new tender goes through `open_work_pack`, which makes
    /// its first key. A section version gets a real encrypted file, and the event carries
    /// that file's fingerprint.
    pub fn write_on(&self, peer: &Peer, body: EventBody) -> EventId {
        let workpack_id = self.workpack_id();
        let body = match body {
            EventBody::TenderCreated(tender) => {
                return peer.sync.open_work_pack(workpack_id, &peer.actor(), tender).unwrap();
            }
            EventBody::SectionVersionPublished(version) => {
                let epoch = peer.fold(workpack_id).state.tender.map_or(1, |t| t.key_epoch);
                let content_key = peer.store.load(ContentKeyId { workpack_id, epoch }).unwrap().unwrap();
                let draft = format!("HSE plan, version {}", version.version_id);
                let sealed =
                    seal_object(version.version_id, draft.as_bytes(), &content_key, self.entropy.as_ref()).unwrap();
                peer.files.keep(version.version_id, &sealed.bytes, draft.as_bytes()).unwrap();
                EventBody::SectionVersionPublished(SectionVersionPublished { sha256: sealed.sha256, ..version })
            }
            other => other,
        };
        peer.service.execute(workpack_id, &peer.actor(), body).unwrap()
    }

    /// The next version of a section as this PC sees it. `write_on` fills in the fingerprint.
    pub fn next_version(&self, peer: &Peer, section: kotev_domain::ids::SectionId, n: u64) -> EventBody {
        let state = peer.fold(self.workpack_id()).state;
        let last = state.sections[&section].versions.last().cloned();
        EventBody::SectionVersionPublished(SectionVersionPublished {
            version_id: id(7_000_000 + n),
            section_id: section,
            seq: last.as_ref().map_or(1, |v| v.seq + 1),
            sha256: kotev_testkit::fixtures::sha(0),
            parent_version_id: last.map(|v| v.version_id),
        })
    }

    /// Sets every PC's clock, as time passes for the whole team.
    pub fn set_clocks(&self, now: UtcMillis) {
        for peer in self.peers.values() {
            peer.clock.set(now);
        }
    }

    /// `author` pushes, then every other PC pulls once. Returns the pull reports.
    pub fn round(&self, author: KeyId) -> BTreeMap<KeyId, PullReport> {
        let pushed = self.peer(author).sync.push();
        assert_eq!(pushed.stopped, None, "push from {author}");
        self.peers
            .iter()
            .filter(|(key, _)| **key != author)
            .map(|(key, peer)| (*key, peer.pull(self.workpack_id())))
            .collect()
    }

    /// Runs the scripted history: each author's PC executes the command, then a sync round.
    pub fn replay(&self, history: &[RecordedEvent]) {
        for event in history {
            let author = event.payload.author_key_id;
            self.set_clocks(event.payload.created_at);
            self.write(author, event.payload.body.clone());
            for (key, report) in self.round(author) {
                assert!(report.refused.is_empty() && report.waiting.is_empty(), "{key}: {report:?}");
            }
        }
    }
}

fn entry(pc: &Peer, role: Role, status: DeviceStatus) -> DirectoryEntry {
    DirectoryEntry { device: pc.identity.public().unwrap(), key_id: pc.key_id, role, status }
}

/// An open tender with two requirements, and the HSE lead's section answered with evidence.
pub fn scripted() -> World {
    let (mut world, reqs) =
        World::open_tender(|w| vec![ReqSpec::pass_fail(w.hse_section), ReqSpec::weighted(w.finance_section, 1_000)]);
    let met = World::entry(reqs[0], RequirementStatus::Met, vec![evidence(1, None)]);
    world.answer(world.hse_lead, world.hse_section, vec![met]).unwrap();
    world
}

/// A shared folder in a temporary directory, and its transport.
pub fn shared_folder() -> (TempDir, Arc<FolderTransport>) {
    let dir = tempfile::tempdir().unwrap();
    let transport = Arc::new(FolderTransport::new(dir.path().to_path_buf()).unwrap());
    (dir, transport)
}

/// The scripted organisation with every PC on one shared folder.
pub fn team_on(world: World, transport: &Arc<FolderTransport>) -> Team {
    let shared: Arc<dyn Transport> = transport.clone();
    Team::new(world, move |_| shared.clone())
}

/// The events and section files in a listing, without the key grants and directories.
pub fn content(listed: &[ObjectName]) -> Vec<ObjectName> {
    listed
        .iter()
        .filter(|name| name.as_str().starts_with("events/") || name.as_str().starts_with("objects/"))
        .cloned()
        .collect()
}
