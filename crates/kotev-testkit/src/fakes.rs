//! In-memory fakes for the ports in `kotev_app::ports`. Each behaves like the real adapter
//! at the level the port promises, so a use case tested against a fake holds against the real one.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use kotev_app::ports::{
    AuditLog, Clock, Commit, Digest, EventNames, IdGenerator, LocalPolicy, ObjectName, OwnHistory, PortError,
    PortErrorKind, PortResult, ReadinessCalculator, Tombstone, Transport, WorkPackStore,
};
use kotev_app::{Bus, Deps, WorkPackService};
use kotev_domain::audit::{AuditEntry, AuditRecord, seal};
use kotev_domain::event::{Draft, RecordedEvent};
use kotev_domain::ids::{DeviceId, EventId, Salt, SectionId, Uuid7, WorkpackId};
use kotev_domain::policy::OrgPolicy;
use kotev_domain::readiness::TenderReadiness;
use kotev_domain::state::TenderState;
use kotev_domain::tender::Sha256Hex;
use kotev_domain::time::UtcMillis;

use crate::fixtures::uuid7;

/// A clock the test moves by hand.
#[derive(Debug)]
pub struct ManualClock(Mutex<UtcMillis>);

impl ManualClock {
    pub fn at(now: UtcMillis) -> Self {
        Self(Mutex::new(now))
    }

    pub fn set(&self, now: UtcMillis) {
        *self.0.lock().expect("clock lock") = now;
    }

    pub fn advance_ms(&self, millis: i64) {
        let mut now = self.0.lock().expect("clock lock");
        *now = UtcMillis::new(now.get() + millis).expect("a timestamp in range");
    }
}

impl Clock for ManualClock {
    fn now(&self) -> UtcMillis {
        *self.0.lock().expect("clock lock")
    }
}

/// Identifiers and salts that count up from a base, so two fake PCs never collide. Salts
/// count on their own, so drawing one moves no identifier.
#[derive(Debug)]
pub struct SeqIds {
    next: AtomicU64,
    salts: AtomicU64,
}

impl SeqIds {
    pub fn from(base: u64) -> Self {
        Self { next: AtomicU64::new(base), salts: AtomicU64::new(base) }
    }
}

impl IdGenerator for SeqIds {
    fn next(&self) -> Uuid7 {
        uuid7(self.next.fetch_add(1, Ordering::Relaxed))
    }

    fn salt(&self) -> PortResult<Salt> {
        Ok(counted_salt(self.salts.fetch_add(1, Ordering::Relaxed)))
    }
}

/// The `n`th salt of a test.
pub fn counted_salt(n: u64) -> Salt {
    let mut bytes = [0u8; 16];
    bytes[8..].copy_from_slice(&n.to_be_bytes());
    Salt::from_bytes(bytes)
}

/// A repeatable stand-in for SHA-256. It tells inputs apart; it is not cryptography.
#[derive(Debug, Clone, Copy, Default)]
pub struct FakeDigest;

impl FakeDigest {
    pub fn bytes(bytes: &[u8]) -> [u8; 32] {
        let mut state =
            [0xcbf2_9ce4_8422_2325_u64, 0x8422_2325_cbf2_9ce4, 0x1234_5678_9abc_def0, 0x0fed_cba9_8765_4321];
        for (i, byte) in bytes.iter().enumerate() {
            let slot = i % 4;
            state[slot] = (state[slot] ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3).rotate_left(13);
            state[(slot + 1) % 4] ^= state[slot];
        }
        let mut out = [0u8; 32];
        for (chunk, word) in out.chunks_mut(8).zip(state) {
            chunk.copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    pub fn hash(bytes: &[u8]) -> Sha256Hex {
        let hex = Self::bytes(bytes).iter().fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        });
        Sha256Hex::parse(&hex).expect("64 hex characters")
    }
}

/// Event names for tests, which link no hash: equal content gets an equal name, and
/// different content a different one. Every field of the draft goes in, by its debug text.
/// `kotev-crypto` tests pin the real names.
#[derive(Debug, Clone, Copy, Default)]
pub struct FakeNames;

impl EventNames for FakeNames {
    fn event_id(&self, draft: &Draft) -> EventId {
        EventId::from_bytes(FakeDigest::bytes(format!("{draft:?}").as_bytes()))
    }
}

impl Digest for FakeDigest {
    fn sha256(&self, bytes: &[u8]) -> Sha256Hex {
        Self::hash(bytes)
    }
}

#[derive(Debug, Default)]
struct StoreInner {
    events: BTreeMap<WorkpackId, Vec<RecordedEvent>>,
    first_held: BTreeMap<(WorkpackId, EventId), UtcMillis>,
    outbox: Vec<EventId>,
    uploaded: BTreeSet<EventId>,
    read_models: BTreeMap<WorkpackId, (TenderState, TenderReadiness)>,
    audit: Vec<AuditRecord>,
    shredded: BTreeMap<WorkpackId, Tombstone>,
}

/// An in-memory `WorkPackStore` and `AuditLog`. A commit is all or nothing, as in `SQLite`.
#[derive(Debug, Default)]
pub struct MemoryStore {
    inner: Mutex<StoreInner>,
    fail_next_commit: AtomicBool,
}

impl MemoryStore {
    /// Makes the next commit fail before it writes anything, like a full disk would.
    pub fn fail_next_commit(&self) {
        self.fail_next_commit.store(true, Ordering::SeqCst);
    }

    /// The read models as last written for a Work Pack.
    pub fn read_model(&self, workpack_id: WorkpackId) -> Option<(TenderState, TenderReadiness)> {
        self.inner.lock().expect("store lock").read_models.get(&workpack_id).cloned()
    }

    /// Drops the read models, as a schema change or a corrupted projection would.
    pub fn drop_read_models(&self) {
        self.inner.lock().expect("store lock").read_models.clear();
    }
}

impl WorkPackStore for MemoryStore {
    fn events(&self, workpack_id: WorkpackId) -> PortResult<Vec<RecordedEvent>> {
        Ok(self.inner.lock().expect("store lock").events.get(&workpack_id).cloned().unwrap_or_default())
    }

    fn commit(&self, commit: Commit<'_>) -> PortResult<()> {
        if self.fail_next_commit.swap(false, Ordering::SeqCst) {
            return Err(PortError::new(PortErrorKind::Unavailable, "fake store told to fail"));
        }
        let mut inner = self.inner.lock().expect("store lock");
        let StoreInner { events, first_held, outbox, .. } = &mut *inner;
        let held = events.entry(commit.workpack_id).or_default();
        let mut index: BTreeMap<EventId, usize> = held.iter().enumerate().map(|(k, e)| (e.meta.event_id, k)).collect();
        for event in commit.new_events {
            // One copy of a name may carry the recovery key's attestation; the store keeps that one.
            if let Some(copy) = index.get(&event.meta.event_id).and_then(|&k| held.get_mut(k)) {
                copy.attestation = copy.attestation.or(event.attestation);
                continue;
            }
            index.insert(event.meta.event_id, held.len());
            held.push(event.clone());
            first_held.insert((commit.workpack_id, event.meta.event_id), commit.held_at);
            if commit.upload {
                outbox.push(event.meta.event_id);
            }
        }
        inner.read_models.insert(commit.workpack_id, (commit.fold.state.clone(), commit.readiness.clone()));
        for entry in commit.audit {
            let record = seal(inner.audit.last(), entry.clone(), FakeDigest::hash);
            inner.audit.push(record);
        }
        let held: BTreeSet<EventId> =
            inner.events.get(&commit.workpack_id).into_iter().flatten().map(|e| e.meta.event_id).collect();
        let waiting = inner.outbox.iter().any(|id| held.contains(id) && !inner.uploaded.contains(id));
        let tombstone = commit.fold.shredded.map(|shredded| Tombstone { shredded_at: shredded.at() });
        if let Some(tombstone) = tombstone
            && !waiting
        {
            inner.events.remove(&commit.workpack_id);
            inner.first_held.retain(|(workpack_id, _), _| *workpack_id != commit.workpack_id);
            inner.read_models.remove(&commit.workpack_id);
            inner.shredded.insert(commit.workpack_id, tombstone);
        }
        Ok(())
    }

    fn first_held(&self, workpack_id: WorkpackId) -> PortResult<BTreeMap<EventId, UtcMillis>> {
        let inner = self.inner.lock().expect("store lock");
        Ok(inner.first_held.iter().filter(|((w, _), _)| *w == workpack_id).map(|((_, e), at)| (*e, *at)).collect())
    }

    fn shredded(&self, workpack_id: WorkpackId) -> PortResult<Option<Tombstone>> {
        Ok(self.inner.lock().expect("store lock").shredded.get(&workpack_id).copied())
    }

    fn outbox(&self, limit: usize) -> PortResult<Vec<RecordedEvent>> {
        let inner = self.inner.lock().expect("store lock");
        let pending = inner.outbox.iter().filter(|id| !inner.uploaded.contains(id)).take(limit);
        Ok(pending.filter_map(|id| inner.events.values().flatten().find(|e| e.meta.event_id == *id).cloned()).collect())
    }

    fn mark_uploaded(&self, event_id: EventId) -> PortResult<()> {
        self.inner.lock().expect("store lock").uploaded.insert(event_id);
        Ok(())
    }
}

impl AuditLog for MemoryStore {
    fn append(&self, entry: AuditEntry) -> PortResult<AuditRecord> {
        let mut inner = self.inner.lock().expect("store lock");
        let record = seal(inner.audit.last(), entry, FakeDigest::hash);
        inner.audit.push(record.clone());
        Ok(record)
    }

    fn records(&self) -> PortResult<Vec<AuditRecord>> {
        Ok(self.inner.lock().expect("store lock").audit.clone())
    }
}

/// This PC's own-history record in memory. It starts as after a pull of every Work Pack, so a
/// test that is not about the write guard writes freely; [`Self::restart`] forgets the pulls,
/// as an app restart does, and keeps the record, as the key store does.
#[derive(Debug)]
pub struct MemoryOwnHistory {
    last: Mutex<BTreeMap<WorkpackId, EventId>>,
    pulled: Mutex<Option<BTreeSet<WorkpackId>>>,
}

impl Default for MemoryOwnHistory {
    fn default() -> Self {
        Self { last: Mutex::default(), pulled: Mutex::new(None) }
    }
}

impl MemoryOwnHistory {
    /// As the app starts again: no Work Pack pulled yet, the record kept.
    pub fn restart(&self) {
        *self.pulled.lock().expect("history lock") = Some(BTreeSet::new());
    }
}

impl OwnHistory for MemoryOwnHistory {
    fn last_listed(&self, workpack_id: WorkpackId) -> PortResult<Option<EventId>> {
        Ok(self.last.lock().expect("history lock").get(&workpack_id).copied())
    }

    fn record_listed(&self, workpack_id: WorkpackId, event_id: Option<EventId>) -> PortResult<()> {
        let mut last = self.last.lock().expect("history lock");
        match event_id {
            Some(event_id) => last.insert(workpack_id, event_id),
            None => last.remove(&workpack_id),
        };
        Ok(())
    }

    fn pulled_since_start(&self, workpack_id: WorkpackId) -> PortResult<bool> {
        Ok(self.pulled.lock().expect("history lock").as_ref().is_none_or(|pulled| pulled.contains(&workpack_id)))
    }

    fn mark_pulled(&self, workpack_id: WorkpackId) -> PortResult<()> {
        if let Some(pulled) = self.pulled.lock().expect("history lock").as_mut() {
            pulled.insert(workpack_id);
        }
        Ok(())
    }
}

/// Organisation policy and per-section publish settings held in memory.
/// A section is private until its owner marks it publishable (FR-86), as in the real store.
#[derive(Debug, Default)]
pub struct MemoryPolicy {
    pub policy: Mutex<OrgPolicy>,
    publishable_sections: Mutex<BTreeSet<SectionId>>,
}

impl MemoryPolicy {
    pub fn mark_private(&self, section_id: SectionId) {
        self.publishable_sections.lock().expect("policy lock").remove(&section_id);
    }

    pub fn mark_publishable(&self, section_id: SectionId) {
        self.publishable_sections.lock().expect("policy lock").insert(section_id);
    }
}

impl LocalPolicy for MemoryPolicy {
    fn org_policy(&self) -> PortResult<OrgPolicy> {
        Ok(self.policy.lock().expect("policy lock").clone())
    }

    fn section_publishable(&self, section_id: SectionId) -> PortResult<bool> {
        Ok(self.publishable_sections.lock().expect("policy lock").contains(&section_id))
    }
}

/// A shared folder in memory. Objects are immutable, as the `Transport` port requires.
#[derive(Debug, Default)]
pub struct MemoryTransport {
    objects: Mutex<BTreeMap<(WorkpackId, ObjectName), Vec<u8>>>,
    offline: AtomicBool,
}

impl MemoryTransport {
    pub fn set_offline(&self, offline: bool) {
        self.offline.store(offline, Ordering::SeqCst);
    }

    fn check_online(&self) -> PortResult<()> {
        if self.offline.load(Ordering::SeqCst) {
            Err(PortError::new(PortErrorKind::Unavailable, "fake transport is offline"))
        } else {
            Ok(())
        }
    }

    /// Overwrites an object, as malware or a careless sync tool would.
    pub fn tamper(&self, workpack_id: WorkpackId, name: &ObjectName, bytes: Vec<u8>) {
        self.objects.lock().expect("transport lock").insert((workpack_id, name.clone()), bytes);
    }
}

impl Transport for MemoryTransport {
    fn put(&self, workpack_id: WorkpackId, name: &ObjectName, bytes: &[u8]) -> PortResult<()> {
        self.check_online()?;
        let mut objects = self.objects.lock().expect("transport lock");
        match objects.get(&(workpack_id, name.clone())) {
            Some(existing) if existing.as_slice() == bytes => Ok(()),
            Some(_) => Err(PortError::new(PortErrorKind::Conflict, "object already exists with other content")),
            None => {
                objects.insert((workpack_id, name.clone()), bytes.to_vec());
                Ok(())
            }
        }
    }

    fn list(&self, workpack_id: WorkpackId) -> PortResult<Vec<ObjectName>> {
        self.check_online()?;
        let objects = self.objects.lock().expect("transport lock");
        Ok(objects.keys().filter(|(w, _)| *w == workpack_id).map(|(_, name)| name.clone()).collect())
    }

    fn get(&self, workpack_id: WorkpackId, name: &ObjectName) -> PortResult<Vec<u8>> {
        self.check_online()?;
        let objects = self.objects.lock().expect("transport lock");
        objects
            .get(&(workpack_id, name.clone()))
            .cloned()
            .ok_or(PortError::new(PortErrorKind::NotFound, "no such object"))
    }

    fn set_aside(&self, workpack_id: WorkpackId, name: &ObjectName, seen: &[u8]) -> PortResult<()> {
        self.check_online()?;
        let mut objects = self.objects.lock().expect("transport lock");
        let key = (workpack_id, name.clone());
        if objects.get(&key).is_some_and(|stored| stored.as_slice() == seen) {
            objects.remove(&key);
        }
        Ok(())
    }

    fn destroy(&self, workpack_id: WorkpackId, name: &ObjectName, seen: &[u8]) -> PortResult<()> {
        self.set_aside(workpack_id, name, seen)
    }
}

/// One simulated PC: a `WorkPackService` wired to fakes the test can reach.
#[derive(Debug, Clone)]
pub struct Pc {
    pub service: WorkPackService,
    pub store: Arc<MemoryStore>,
    pub clock: Arc<ManualClock>,
    pub policy: Arc<MemoryPolicy>,
    pub own_history: Arc<MemoryOwnHistory>,
    pub bus: Bus,
    pub device_id: DeviceId,
}

impl Pc {
    /// `id_base` must differ between PCs in one test, so their identifiers never collide.
    pub fn new(device_id: DeviceId, now: UtcMillis, id_base: u64, readiness: Arc<dyn ReadinessCalculator>) -> Self {
        let store = Arc::new(MemoryStore::default());
        let clock = Arc::new(ManualClock::at(now));
        let policy = Arc::new(MemoryPolicy::default());
        let own_history = Arc::new(MemoryOwnHistory::default());
        let bus = Bus::default();
        let deps = Deps {
            store: store.clone(),
            clock: clock.clone(),
            ids: Arc::new(SeqIds::from(id_base)),
            names: Arc::new(FakeNames),
            digest: Arc::new(FakeDigest),
            readiness,
            policy: policy.clone(),
            own_history: own_history.clone(),
        };
        Self { service: WorkPackService::new(deps, bus.clone()), store, clock, policy, own_history, bus, device_id }
    }
}

#[cfg(test)]
mod tests {
    use kotev_domain::event::{EventBody, EventPayload, TenderSubmitted};
    use kotev_domain::org::Role;

    use super::*;
    use crate::fixtures::{id, ts, workpack};

    fn draft() -> Draft {
        Draft {
            workpack_id: workpack(1),
            key_epoch: 1,
            device_id: id(102),
            payload: EventPayload {
                rules: 1,
                salt: counted_salt(1),
                author_key_id: id(2),
                office: Role::BidManager,
                own_prev: None,
                after: BTreeSet::new(),
                written_at: ts("2027-01-10T09:00:00Z"),
                order: Vec::new(),
                key_commitment: None,
                body: EventBody::TenderSubmitted(TenderSubmitted {}),
            },
        }
    }

    #[test]
    fn the_fake_names_equal_content_alike_and_every_change_of_content_apart() {
        let names = FakeNames;
        let base = names.event_id(&draft());
        assert_eq!(names.event_id(&draft()), base);
        let mut changed = vec![
            Draft { workpack_id: workpack(2), ..draft() },
            Draft { key_epoch: 2, ..draft() },
            Draft { device_id: id(103), ..draft() },
        ];
        for edit in [
            |p: &mut EventPayload| p.salt = counted_salt(2),
            |p: &mut EventPayload| p.office = Role::Authority,
            |p: &mut EventPayload| p.own_prev = Some(crate::fixtures::event(1)),
            |p: &mut EventPayload| _ = p.after.insert(crate::fixtures::event(1)),
            |p: &mut EventPayload| p.written_at = ts("2027-01-10T09:00:01Z"),
            |p: &mut EventPayload| p.order.push(crate::fixtures::event(1)),
        ] {
            let mut other = draft();
            edit(&mut other.payload);
            changed.push(other);
        }
        let names_of: BTreeSet<EventId> = changed.iter().map(|d| names.event_id(d)).collect();
        assert_eq!(names_of.len(), changed.len(), "each change gives its own name");
        assert!(!names_of.contains(&base));
    }
}
