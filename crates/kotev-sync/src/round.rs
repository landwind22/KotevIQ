//! One sync round: push this PC's outbox, then pull what the other PCs wrote. The operations
//! that create, rotate and destroy a tender's keys live here too, because each of them has
//! to reach the other PCs in a fixed order.
//!
//! Delivery is at least once. Every step can run again after a crash or a lost connection
//! and end in the same state: the store skips an event it holds, a transport accepts the same
//! bytes twice, and a pull fetches only names this PC does not hold yet. Skipping a held name
//! is sound because a name is the hash of what it names, and an event's attestation is under
//! its author's signature, so no copy of a held name can carry one the held copy lacks.
//!
//! A pull also puts back every event and section file this PC holds that the listing lacks,
//! from the bytes it kept, and the directory it holds. The Authority's PC grants again every
//! key a listing lacks, and any other PC grants a later key again to the Authority's PC, which
//! may be a new one that was granted none. A PC that fetches bytes no registered device signed
//! for their name sets them aside, so the name is missing and the PCs that hold the right bytes
//! put them back. Whoever deletes from the Work Pack, or overwrites a file, only delays the other
//! PCs until the next sync of a PC that holds the object.
//!
//! # The order things travel in
//!
//! No PC can open an event before it holds the key of the event's epoch, and no PC accepts a
//! key or an event from a device its directory does not list. So a push puts the directory
//! and the key grants before the event that needs them, and a pull takes directories first,
//! then grants, then events, then section files.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kotev_app::ports::{
    Envelopes, ObjectKind, ObjectName, PortError, PortErrorKind, PortResult, SectionFiles, Transport, WorkPackStore,
};
use kotev_app::{AppError, NOT_SYNCED_BEFORE_THE_LOSS, TakeOverProposal, WorkPackService};
use kotev_crypto::content_key::ContentKeyId;
use kotev_crypto::directory::{self, VerifiedDirectory};
use kotev_crypto::envelope::Unopened;
use kotev_crypto::grant::{GrantMeta, GrantTo};
use kotev_crypto::recovery::RecoveryKey;
use kotev_crypto::vault::MemoryKeyVault;
use kotev_crypto::{
    ContentKey, DeviceDirectory as _, DeviceIdentity, Entropy, KeyVault, envelope, grant, names, object, rotation,
};
use kotev_domain::DomainError;
use kotev_domain::event::{EventBody, RecordedEvent, ShredReason, TakeOver, TenderCreated, TenderShredRequested};
use kotev_domain::fold::{Fold, Rejection, Reports};
use kotev_domain::ids::{ContentHash, DeviceId, EventId, KeyCommitment, VersionId, WorkpackId};
use kotev_domain::org::{Actor, Role};
use kotev_domain::time::UtcMillis;

use crate::directory::OrgDirectory;
use crate::folder::OBJECT_TOO_LARGE;
use crate::hosted::CLOCK_OFF;

/// N-17 fires when no round has succeeded for longer than this.
pub const UNREACHABLE_AFTER_MS: i64 = 60 * 60 * 1000;

/// How many outbox rows one read takes. The drain reads again until the outbox is empty.
const PUSH_BATCH: usize = 256;

/// The local copy of a section version written on this PC is missing, so its event cannot
/// leave: peers would hold a version nobody can read.
pub const SECTION_FILE_MISSING: PortError = PortError::new(PortErrorKind::NotFound, "sealed section file missing");
/// Another envelope already holds this event's name, and it does not open as this event.
pub const NAME_TAKEN: PortError = PortError::new(PortErrorKind::Conflict, "event name holds another envelope");
/// The event is held, but its section file has not reached the Work Pack yet.
pub const SECTION_FILE_NOT_LISTED: PortError =
    PortError::new(PortErrorKind::NotFound, "section file not in the work pack yet");
/// The tender is in an epoch whose key this active PC lacks, and the Work Pack holds no grant
/// of it to this PC: someone deleted the grant, or set aside one that did not open. The
/// Authority's PC grants it again on its next sync. The shell raises N-17 for it.
pub const KEY_NOT_GRANTED: PortError =
    PortError::new(PortErrorKind::NotFound, "no grant of the tender's key to this pc");

/// The key a grant holds is not the one the event that began its epoch commits to: the creation
/// for epoch 1, the rotation the fold counts for a later epoch. Whoever may grant cannot hand out a
/// key of its own making. A pull sets the grant aside, so the Authority's PC grants the slot again.
pub const KEY_NOT_COMMITTED: PortError =
    PortError::new(PortErrorKind::Corrupt, "granted key is not the one its epoch's first event commits to");
/// Two or more rotations name the grant's epoch, each written by the sequencer on its own branch of
/// a forked spine, and no take-over has cut all but one (ADR-0053). Which of them counts is a
/// matter of which events a PC holds, so a PC that holds no key of the epoch keeps none until it
/// holds the take-over that cut the fork. The grant stays where it is and is judged again on every
/// pull. The shell raises N-17 for it.
pub const EPOCH_CONTESTED: PortError = PortError::new(
    PortErrorKind::Conflict,
    "two rotations of the sequencer name this key epoch and no take-over chose",
);
/// The tender's creation, as the Work Pack stores it, does not open with a first key that a device
/// other than the creation's writer granted. Only that writer can seal a copy of the creation under
/// another key, so the Work Pack may hold such a copy: the grant waits, nothing is set aside, and
/// a PC that holds the creation puts it back.
pub const CREATION_DOES_NOT_OPEN: PortError =
    PortError::new(PortErrorKind::NotFound, "the stored creation does not open with this first key yet");
/// A recovery could not fold or pull the Work Pack for a reason other than the transport or a
/// key. The keys it took stay in the vault, and running it again goes on from there.
pub const RECOVERY_PULL_FAILED: PortError =
    PortError::new(PortErrorKind::Unavailable, "the recovery could not pull the work pack");
/// A take-over is sealed under the key epoch of the state it leaves. This PC has no key that the
/// rotation which began that epoch commits to, in its vault, in its own grant slot or in the
/// recovery slot, so it could not seal the take-over, or the epoch is the last, so no rotation
/// could follow it. Nothing was written. A thief's rotation is behind both: keep an earlier event.
pub const TAKE_OVER_UNSEALABLE: PortError =
    PortError::new(PortErrorKind::Invalid, "the take-over keeps a state this pc cannot seal or rotate on");
/// No event this PC holds and counts commits to a key of the grant's epoch yet, or, for epoch 1,
/// this PC finds no listed creation it can read yet.
pub const NO_COMMITMENT_YET: PortError =
    PortError::new(PortErrorKind::NotFound, "no held event commits to a key of this epoch yet");

/// Refusals that prove an envelope is not what any author stored under its name: no
/// registered device signed these bytes for it. The PC that meets one sets the bytes aside.
const DAMAGED_EVENT: [PortError; 5] = [
    envelope::MALFORMED,
    envelope::NOT_CANONICAL,
    envelope::WRONG_WORKPACK,
    envelope::WRONG_NAME,
    envelope::BAD_SIGNATURE,
];
/// A section file is named by the hash of its bytes.
const DAMAGED_OBJECT: [PortError; 1] = [object::OBJECT_FINGERPRINT];
/// A grant in this PC's own slot that it cannot use is of use to nobody, so it is set aside
/// and the Authority's PC grants the slot again.
const DAMAGED_GRANT: [PortError; 9] = [
    grant::MALFORMED,
    grant::NOT_CANONICAL,
    grant::WRONG_WORKPACK,
    grant::BAD_SIGNATURE,
    grant::WRONG_SLOT,
    grant::FOR_ANOTHER_RECIPIENT,
    grant::SEALED_KEY,
    grant::GRANTER_NOT_ALLOWED,
    KEY_NOT_COMMITTED,
];
/// A recovery grant no device in the Authority's newest directory signed for its slot.
const DAMAGED_RECOVERY_GRANT: [PortError; 6] = [
    grant::MALFORMED,
    grant::NOT_CANONICAL,
    grant::WRONG_WORKPACK,
    grant::UNKNOWN_GRANTER,
    grant::BAD_SIGNATURE,
    grant::WRONG_SLOT,
];

/// The tender has no applied shred event, so its keys are not destroyed.
pub const SHRED_NOT_REQUESTED: PortError = PortError::new(PortErrorKind::Invalid, "the tender is not shredded");
/// Events of the tender still wait in the outbox. They are sealed under the tender's key, so
/// they leave first. Push, then shred.
pub const SHRED_WAITS_FOR_PUSH: PortError =
    PortError::new(PortErrorKind::Unavailable, "events of the tender still wait to be uploaded");

/// N-17: whether to tell the key holder that the Work Pack has been unreachable for more than
/// an hour. `last_success_at` is when a round last pushed and pulled without a transport failure.
pub fn work_pack_unreachable(last_success_at: UtcMillis, now: UtcMillis) -> bool {
    now.get().saturating_sub(last_success_at.get()) > UNREACHABLE_AFTER_MS
}

/// What a push did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PushReport {
    /// Events uploaded and marked, in outbox order.
    pub uploaded: Vec<EventId>,
    /// Why the drain stopped early. Everything from the first event not in `uploaded` is still
    /// queued, and the next push resumes there, so versions leave in order (UC-06).
    pub stopped: Option<PortError>,
}

/// What a recovery with the kit took back.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Recovered {
    /// Epochs whose key is now in the vault, lowest first.
    pub epochs: Vec<u32>,
    /// Recovery grants whose key was not kept, with the reason.
    pub refused: Vec<(ObjectName, PortError)>,
}

/// What became of a tender on this PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Destroyed {
    /// The tender is shredded. Its keys are gone from the vault and the store has purged it.
    Yes,
    /// The tender is shredded, and events of it still wait in the outbox.
    WaitsForPush,
    /// The tender has no applied shred event.
    NotShredded,
}

/// What a pull did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PullReport {
    /// Events this PC had not held before.
    pub stored: Vec<EventId>,
    /// Stored events the tender rules refuse. Every PC refuses them for the same reason.
    pub rejected: Vec<Rejection>,
    /// Stored events still waiting for an event in their causal past.
    pub pending: Vec<EventId>,
    /// Section versions fetched, checked against their event and kept.
    pub section_files: Vec<VersionId>,
    /// Objects not taken this round for a reason that clears later: the epoch key or the
    /// device's directory entry has not arrived yet ([`envelope::UNKNOWN_EPOCH`],
    /// [`envelope::UNKNOWN_DEVICE`], [`grant::UNKNOWN_GRANTER`]), the object is not there
    /// yet, or the transport failed.
    pub waiting: Vec<(ObjectName, PortError)>,
    /// Objects refused for good: a directory the pinned Authority key did not sign or an
    /// older one, a bad signature, a malformed envelope, a key grant from a device that may
    /// not grant that epoch, or a section file that is not the one its event fingerprints.
    /// A grant of an epoch whose start is contested is here too ([`EPOCH_CONTESTED`]).
    /// Bytes no registered device signed for their name are also set aside. It also holds the
    /// grant slot of the tender's key when no grant of it reaches this PC ([`KEY_NOT_GRANTED`]).
    /// The shell raises N-17 for these.
    pub refused: Vec<(ObjectName, PortError)>,
    /// Events that this version of the app does not know ([`envelope::UNKNOWN_SCHEMA`]), each with the PC that signed it.
    /// They are fetched again on the next pull, and open once this PC has the newer version. One of a PC that was removed
    /// from the tender or that the directory no longer lists as active is in `refused`: nobody updates for it (ADR-0096).
    pub from_a_newer_app: BTreeMap<ObjectName, DeviceId>,
    /// Events that opened but could not be stored. They are fetched again on the next pull.
    pub failed: Vec<(EventId, AppError)>,
    /// Events, section files, the directory and key grants this PC held or granted that the
    /// listing lacked, put back from its copies or granted again.
    pub put_back: Vec<ObjectName>,
    /// Stored events of a PC a rotation or a take-over removed: it is still writing (N-17).
    pub removed: Vec<EventId>,
    /// What the fold reports that it did not before this pull.
    pub reports: Reports,
    /// Listed events that this PC could not read or keep, and that can be a rotation. With each, what its envelope tells.
    pub unread: BTreeMap<EventId, Option<Unopened>>,
}

impl PullReport {
    fn not_taken(&mut self, name: ObjectName, error: PortError) {
        let clears_later = matches!(error.kind, PortErrorKind::Unavailable | PortErrorKind::NotFound)
            || error == envelope::UNKNOWN_DEVICE
            || error == grant::UNKNOWN_GRANTER
            || error == CLOCK_OFF;
        if clears_later { self.waiting.push((name, error)) } else { self.refused.push((name, error)) }
    }

    /// A conflict means another PC put the same object back first.
    fn put_back(&mut self, name: ObjectName, put: PortResult<()>) {
        match put {
            Ok(()) => self.put_back.push(name),
            Err(error) if error.kind == PortErrorKind::Conflict => {}
            Err(error) => self.not_taken(name, error),
        }
    }
}

/// The error of a put that the next try can repeat with success. Any other is for the PC that reads the slot to report.
fn outage(put: PortResult<()>) -> PortResult<()> {
    put.or_else(|error| if error.kind == PortErrorKind::Unavailable { Err(error) } else { Ok(()) })
}

/// Moves one PC's Work Pack data through a transport. The shell builds one per PC.
#[derive(Clone)]
#[expect(missing_debug_implementations, reason = "most fields are trait objects with nothing useful to print")]
pub struct WorkPackSync {
    /// Takes in what this round opens against `directory`.
    pub service: WorkPackService,
    /// The same store the service writes to: the outbox is read from it.
    pub store: Arc<dyn WorkPackStore>,
    pub transport: Arc<dyn Transport>,
    pub files: Arc<dyn SectionFiles>,
    /// The envelope of every event this PC holds, as it travelled, to put back one the Work
    /// Pack lost.
    pub envelopes: Arc<dyn Envelopes>,
    /// This PC's keys. Events are sealed and grants are signed under its name.
    pub identity: Arc<DeviceIdentity>,
    /// The pinned Authority key and the device directory. Every device this PC verifies
    /// against or grants a key to comes from here, never from the Work Pack host.
    pub directory: Arc<OrgDirectory>,
    pub vault: Arc<dyn KeyVault>,
    pub entropy: Arc<dyn Entropy>,
    pub shared: Arc<Shared>,
}

/// What the copies of one [`WorkPackSync`] share for as long as the app runs.
#[derive(Debug, Default)]
pub struct Shared {
    /// See [`WorkPackSync::granting`].
    grants: Mutex<()>,
    /// Attested events that this PC checked and that its store has not noted, each with whether this PC opened it
    /// ([`WorkPackSync::note_the_refused`]).
    unnoted: Mutex<BTreeMap<EventId, bool>>,
}

impl WorkPackSync {
    /// Held from the load of a tender key until its grants are put, and while the grants of a deleted tender are taken
    /// away. A key that was loaded before the deletion then never goes out after it.
    pub fn granting(&self) -> MutexGuard<'_, ()> {
        self.shared.grants.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn unnoted(&self) -> MutexGuard<'_, BTreeMap<EventId, bool>> {
        self.shared.unnoted.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Notes each attested event that the store refused before. While it still refuses one, no new kit may sign its list,
    /// because an event that is missing there counts nowhere (ADR-0091).
    pub fn note_the_refused(&self) -> PortResult<()> {
        let mut unnoted = self.unnoted();
        while let Some((&event_id, &opened)) = unnoted.first_key_value() {
            self.envelopes.note_attested(event_id, opened)?;
            unnoted.remove(&event_id);
        }
        Ok(())
    }

    /// Until [`Self::receive`] has stored an opened event, whatever stops this PC can lose it.
    fn keep_in_mind(&self, event: &RecordedEvent) {
        if event.attested() && event.is_the_kits_to_attest() {
            self.unnoted().insert(event.meta.event_id, true);
        }
    }

    /// Keeps the envelope of an event that this PC opened.
    fn keep_envelope(&self, event: &RecordedEvent, bytes: &[u8]) -> PortResult<()> {
        self.keep_in_mind(event);
        self.envelopes.keep_envelope(event.meta.workpack_id, event.meta.event_id, bytes)
    }

    /// Opens a new Work Pack: writes the `TenderCreated` event, whose name is the new Work
    /// Pack's ID and which commits to the tender's first content key, and keeps that key in the
    /// vault before the event is stored. Returns the Work Pack's ID.
    ///
    /// The next push grants the key to every active device and to the recovery slot before
    /// it uploads that event, so this works offline.
    pub fn open_work_pack(&self, actor: &Actor, tender: TenderCreated) -> Result<WorkpackId, AppError> {
        let mut kept = None;
        let first = ContentKey::first(WorkpackId::ZERO, self.entropy.as_ref())?;
        let opened = self.service.create(actor, tender, first.commitment(), |workpack_id| {
            let key = first.in_workpack(workpack_id);
            self.vault.store(&key)?;
            kept = Some(key.id());
            Ok(())
        });
        if let (Err(_), Some(key_id)) = (&opened, kept) {
            self.vault.delete(key_id)?;
        }
        opened
    }

    /// Moves the tender to a new content key that the removed PCs are not granted, and
    /// writes the `KeyEpochRotated` event that removes them (UC-13, UC-16, handler E-07).
    /// The event cuts each removed PC off at the last of its events this PC holds in
    /// sequence. Whatever that PC numbers higher is refused on every PC, whatever clock
    /// value it carries, so pull before rotating to keep what the PC wrote last.
    ///
    /// Sign and adopt a directory that lists each removed PC as inactive first. The grants of
    /// the new key go to the active devices of that directory, with the next push, before the
    /// event. A successor's PC is granted the earlier epochs in the same push.
    ///
    /// The new epoch is the first above the tender's that no event this PC holds, removed ones
    /// included, no key grant in the Work Pack and no key in this PC's vault uses. Run again
    /// after a crash or after the event was written, it rotates once more to the next free
    /// epoch, which is safe.
    pub fn rotate_key(
        &self,
        workpack_id: WorkpackId,
        actor: &Actor,
        removed: BTreeSet<DeviceId>,
    ) -> Result<EventId, AppError> {
        let fold = self.service.view(workpack_id)?;
        let epoch = fold.state.tender.as_ref().map(|tender| tender.key_epoch).ok_or(DomainError::NoTender)?;
        let current = self.vault.load(ContentKeyId { workpack_id, epoch })?.ok_or(envelope::UNKNOWN_EPOCH)?;
        let mut used: BTreeSet<u32> = self.store.events(workpack_id)?.iter().map(|e| e.meta.key_epoch).collect();
        used.extend(self.transport.list(workpack_id)?.iter().filter_map(|name| match name.kind() {
            Some(ObjectKind::KeyGrant { epoch, .. } | ObjectKind::RecoveryGrant { epoch }) => Some(epoch),
            _ => None,
        }));
        let in_vault = |epoch| self.vault.load(ContentKeyId { workpack_id, epoch }).map_or(true, |key| key.is_some());
        let next =
            fold.next_epoch(|epoch| used.contains(&epoch) || in_vault(epoch)).ok_or(rotation::EPOCH_EXHAUSTED)?;
        let rotation = rotation::rotate(&current, next, &self.directory.current()?, removed, self.entropy.as_ref())?;
        self.vault.store(&rotation.next_key)?;
        let written = self.service.rotate(workpack_id, actor, rotation.event, rotation.next_key.commitment());
        if written.is_err() {
            self.vault.delete(rotation.next_key.id())?;
        }
        written
    }

    /// UC-13, run on a team PC that synced before the loss: what to keep with a take-over from the
    /// lost PC, and which PCs to remove, from this PC's own clock. It pulls first, so it sees every
    /// directory and event in the Work Pack. `keep` is [`WorkPackService::keep_held_before`]. The
    /// lost PC is removed, and every PC but `successor` that this PC first saw listed in a directory
    /// at or after `lost_at` is for the person to review. A PC listed before the loss is never
    /// proposed, whenever it first wrote. Refused [`NOT_SYNCED_BEFORE_THE_LOSS`] on a PC that did
    /// not see the lost PC listed before the loss, such as the successor's.
    pub fn take_over_proposal(
        &self,
        workpack_id: WorkpackId,
        lost: DeviceId,
        lost_at: UtcMillis,
        successor: DeviceId,
    ) -> Result<TakeOverProposal, AppError> {
        self.pull(workpack_id)?;
        let listed = self.directory.first_listed()?;
        if listed.get(&lost).is_none_or(|at| *at >= lost_at) {
            return Err(NOT_SYNCED_BEFORE_THE_LOSS.into());
        }
        let review = listed
            .into_iter()
            .filter(|(device, at)| *at >= lost_at && ![lost, successor].contains(device))
            .map(|(d, _)| d);
        Ok(TakeOverProposal {
            keep: self.service.keep_held_before(workpack_id, lost, lost_at)?,
            removed: BTreeSet::from([lost]),
            review: review.collect(),
        })
    }

    /// UC-13: this PC, the Authority key's new PC, takes over the tender's sequencer from
    /// `from`, the sequencer of this PC's view, with the recovery key rebuilt from two shares.
    /// `keep` is the lost PC's last event before the loss, the person having confirmed it from
    /// [`Self::take_over_proposal`] on a team PC: every batch up to it stays, and everything on the
    /// spine after it, with every PC that held the sequencer role after it, changes nothing on
    /// any PC. `removed` names further PCs that leave with the same cut, the person having
    /// confirmed them from [`Self::take_over_proposal`] on a team PC. A take-over the
    /// fold would not accept is refused, not written, and so is one that keeps a state whose key
    /// this PC lacks or after which no rotation is possible ([`TAKE_OVER_UNSEALABLE`]). Rotate the
    /// key next, so the lost PC cannot read what the team writes from then on.
    ///
    /// The take-over is sealed under the key of the state it leaves, and the fold that includes
    /// it says which state that is and which rotation began its epoch (ADR-0053). A thief's
    /// rotation on another branch of a forked spine is cut by this very event, so only here is
    /// the key of that epoch settled. This PC therefore tries, beside its vault, the grant in its
    /// own slot and the recovery grant, opened with the recovery key in hand and held in memory.
    /// It keeps one of them only when the rotation that survives commits to it, and with none it
    /// writes nothing. The event to keep may itself be sealed under such a key, so the listed
    /// events this PC could not open are opened with those keys first and stored: an event is
    /// named by the hash of what it says and signed by its author, whichever key opened it.
    /// Afterwards a recovery grant of a key its epoch's rotation does not commit to is set aside,
    /// and this PC, now the Authority's, fills that slot on its next pull.
    pub fn take_over_removing(
        &self,
        workpack_id: WorkpackId,
        actor: &Actor,
        take_over: TakeOver,
        recovery: &RecoveryKey,
    ) -> Result<EventId, AppError> {
        let directory = self.directory.current()?;
        // With no listing this PC goes on with the keys in its vault, as it does offline.
        let listed = self.transport.list(workpack_id).unwrap_or_default();
        let candidates = self.candidate_keys(workpack_id, &listed, &directory, recovery)?;
        let keys = candidates.iter().map(|candidate| &candidate.key);
        self.read_ahead(workpack_id, &listed, &directory, keys, &mut PullReport::default())?;
        let (kept, uncommitted) = (Cell::new(None), RefCell::new(Vec::new()));
        let sealable = |after: &Fold| -> Result<(), AppError> {
            let contested = contested_epochs(after, &self.store.events(workpack_id)?);
            let start = |epoch: u32| after.key_commitment(epoch).filter(|_| !contested.contains(&epoch));
            let epoch = after.state.tender.as_ref().map_or(ContentKeyId::FIRST_EPOCH, |tender| tender.key_epoch);
            let id = ContentKeyId { workpack_id, epoch };
            let commits = |key: &ContentKey| Some(key.commitment()) == start(epoch);
            let sealed_with = match self.vault.load(id)? {
                _ if epoch == u32::MAX => None,
                // A first key was checked against the creation when it was taken.
                Some(_) if epoch == ContentKeyId::FIRST_EPOCH => Some(None),
                Some(held) => commits(&held).then_some(None),
                None => candidates.iter().find(|c| c.key.id() == id && commits(&c.key)).map(Some),
            };
            if let Some(candidate) = sealed_with.ok_or(TAKE_OVER_UNSEALABLE)? {
                self.vault.store(&candidate.key)?;
                kept.set(Some(id));
            }
            let wrong = |c: &&Candidate| {
                let recovery_slot = matches!(c.name.kind(), Some(ObjectKind::RecoveryGrant { .. }));
                recovery_slot && start(c.key.id().epoch).is_some_and(|start| start != c.key.commitment())
            };
            *uncommitted.borrow_mut() = candidates.iter().filter(wrong).collect();
            Ok(())
        };
        let written = self.service.take_over(workpack_id, actor, take_over, &|name| recovery.attest(name), &sealable);
        match (&written, kept.get()) {
            (Err(_), Some(key_id)) => self.vault.delete(key_id)?,
            (Ok(_), _) => {
                for wrong in uncommitted.take() {
                    // A Work Pack that cannot set bytes aside keeps them, and a recovery refuses them.
                    let _ = self.transport.set_aside(workpack_id, &wrong.name, &wrong.bytes);
                }
            }
            (Err(_), None) => {}
        }
        written
    }

    /// The keys of later epochs a take-over may need and this PC's vault may lack, in memory only:
    /// the grant in this PC's own slot for each epoch it holds no key of, and every recovery
    /// grant, opened with the recovery key. A grant that does not open gives none. Whether a key
    /// is the right one is for the fold that includes the take-over to say. The directory in force
    /// lists the lost PC as inactive, so who granted is not judged here: the commitment decides,
    /// and no granter can meet it with a key of its own making.
    fn candidate_keys(
        &self,
        workpack_id: WorkpackId,
        listed: &[ObjectName],
        directory: &VerifiedDirectory,
        recovery: &RecoveryKey,
    ) -> PortResult<Vec<Candidate>> {
        let me = self.identity.device_id();
        let mut candidates = Vec::new();
        for name in listed {
            let own_slot = match name.kind() {
                Some(ObjectKind::KeyGrant { epoch, device_id }) if device_id == me && epoch > 1 => {
                    if self.vault.load(ContentKeyId { workpack_id, epoch })?.is_some() {
                        continue;
                    }
                    true
                }
                Some(ObjectKind::RecoveryGrant { epoch }) if epoch > 1 => false,
                _ => continue,
            };
            let Ok(bytes) = self.transport.get(workpack_id, name) else { continue };
            let opened = if own_slot {
                grant::accept(&bytes, name, workpack_id, directory, &self.identity)
            } else {
                grant::accept_with_recovery(&bytes, name, workpack_id, directory, recovery)
            };
            if let Ok((key, _)) = opened {
                candidates.push(Candidate { name: name.clone(), bytes, key });
            }
        }
        Ok(candidates)
    }

    /// Opens the listed events this PC does not hold with each of `keys` whose epoch its vault
    /// lacks, and stores those that open. The keys stay out of the vault.
    fn read_ahead<'a>(
        &self,
        workpack_id: WorkpackId,
        listed: &[ObjectName],
        directory: &VerifiedDirectory,
        keys: impl IntoIterator<Item = &'a ContentKey>,
        report: &mut PullReport,
    ) -> PortResult<()> {
        let mut vaults = Vec::new();
        for key in keys {
            if self.vault.load(key.id())?.is_none() {
                let only = MemoryKeyVault::new();
                only.store(key)?;
                vaults.push(only);
            }
        }
        if vaults.is_empty() {
            return Ok(());
        }
        let held = self.store.event_ids(workpack_id)?;
        let mut opened = Vec::new();
        for name in listed {
            let Some(ObjectKind::Event(event_id)) = name.kind() else { continue };
            if held.contains(&event_id) {
                continue;
            }
            let Ok(bytes) = self.transport.get(workpack_id, name) else { continue };
            let open = |key: &MemoryKeyVault| envelope::open(&bytes, workpack_id, event_id, directory, key).ok();
            if let Some(event) = vaults.iter().find_map(open) {
                self.keep_envelope(&event, &bytes)?;
                opened.push(event);
            }
        }
        self.receive(workpack_id, opened, report);
        Ok(())
    }

    /// The key of a grant whose epoch is contested, once this PC holds the take-over that settles
    /// the contest (ADR-0053). That take-over is sealed under the epoch it settles, so a PC with no
    /// key of the epoch reads it, and the other listed events it could not open, with the granted
    /// key held in memory. The events are kept and the fold is asked again. The key is kept only
    /// when the fork is cut and the rotation that is left commits to it.
    fn settled(
        &self,
        workpack_id: WorkpackId,
        listed: &[ObjectName],
        directory: &VerifiedDirectory,
        key: ContentKey,
        report: &mut PullReport,
    ) -> PortResult<Option<ContentKey>> {
        self.read_ahead(workpack_id, listed, directory, [&key], report)?;
        let (fold, contested) = self.fold_and_contests(workpack_id)?;
        let epoch = key.id().epoch;
        match fold.key_commitment(epoch) {
            _ if contested.contains(&epoch) => Err(EPOCH_CONTESTED),
            Some(start) if start != key.commitment() => Err(KEY_NOT_COMMITTED),
            Some(_) => Ok(Some(key)),
            None => Ok(None),
        }
    }

    /// The fold of what this PC holds, and the epochs whose start it leaves contested.
    fn fold_and_contests(&self, workpack_id: WorkpackId) -> PortResult<(Fold, BTreeSet<u32>)> {
        let events = self.store.events(workpack_id)?;
        let fold = Fold::of(&events);
        let contested = contested_epochs(&fold, &events);
        Ok((fold, contested))
    }

    /// Whether this PC holds the key that the start of `epoch` commits to, and nothing contests that start.
    pub fn holds_committed_key(&self, workpack_id: WorkpackId, epoch: u32) -> PortResult<bool> {
        let Some(key) = self.vault.load(ContentKeyId { workpack_id, epoch })? else { return Ok(false) };
        let (fold, contested) = self.fold_and_contests(workpack_id)?;
        Ok(!contested.contains(&epoch) && fold.key_commitment(epoch) == Some(key.commitment()))
    }

    /// F9: this PC, the sequencer, restored from a backup that lacks its last own event, which
    /// no PC and no folder holds any more, takes over from itself with the recovery key rebuilt
    /// from two shares, keeping the spine tip it holds. It is offered when
    /// [`WorkPackService::continue_without_own_event`] refuses the sequencer.
    pub fn reanchor(
        &self,
        workpack_id: WorkpackId,
        actor: &Actor,
        recovery: &RecoveryKey,
    ) -> Result<EventId, AppError> {
        self.service.reanchor(workpack_id, actor, &|name| recovery.attest(name))
    }

    /// FR-88: the sequencer asks to destroy a closed tender before retention ends, with the
    /// recovery key rebuilt from two shares. The request is final on its own, so every PC
    /// purges the tender once it holds it.
    pub fn request_early_shred(
        &self,
        workpack_id: WorkpackId,
        actor: &Actor,
        recovery: &RecoveryKey,
    ) -> Result<EventId, AppError> {
        let body = EventBody::TenderShredRequested(TenderShredRequested { reason: ShredReason::ClientRequested });
        self.service.execute_attested(workpack_id, actor, body, &|name| recovery.attest(name))
    }

    /// Removes from this PC a tender the Authority has shredded (FR-23, FR-88): its keys, its
    /// events, its read models and its section files. Only the store's tombstone stays. The
    /// ciphertext may stay in the Work Pack for ever. Without a key nobody reads it.
    ///
    /// Push first: the shred event is sealed under the tender's key. A pull does the same on
    /// every other PC once it has applied that event.
    pub fn shred(&self, workpack_id: WorkpackId) -> Result<(), AppError> {
        match self.purge_if_shredded(workpack_id)? {
            Destroyed::Yes => Ok(()),
            Destroyed::NotShredded => Err(SHRED_NOT_REQUESTED.into()),
            Destroyed::WaitsForPush => Err(SHRED_WAITS_FOR_PUSH.into()),
        }
    }

    /// Destroys the sealed copies of the keys of a tender that this PC has purged, because each one still opens with a
    /// PC's own key or with the recovery kit (ADR-0086). This PC takes out its own. The Authority's PC also takes out
    /// those of the kit, and of PCs that the directory no longer lists as active. True when none is left, and an error
    /// when one is left that this PC should have taken out and could not.
    ///
    /// Another PC's stays until that PC has read the deletion, since it may need its grant to read it. The encrypted
    /// events stay for the same reason: a PC restored from a backup learns of the deletion from them.
    ///
    /// A `hosted` service knows which PCs can reach the Work Pack. There the Authority's PC asks for every grant, and
    /// the service keeps those of the PCs that it lists.
    pub fn destroy_grants(&self, workpack_id: WorkpackId, hosted: bool) -> PortResult<bool> {
        let directory = self.directory.current()?;
        let me = self.identity.device_id();
        let is_authority = directory.authority_device() == Some(me);
        let is_mine = |name: &ObjectName| match name.kind() {
            Some(ObjectKind::KeyGrant { device_id, .. }) => {
                device_id == me || is_authority && (hosted || !directory.is_active(device_id))
            }
            Some(ObjectKind::RecoveryGrant { .. }) => is_authority,
            _ => false,
        };
        let _granting = self.granting();
        let mut stays = BTreeMap::new();
        for name in self.transport.list(workpack_id)?.into_iter().filter(is_mine) {
            let read = self.transport.get(workpack_id, &name);
            if let Err(error) = read.and_then(|seen| self.transport.destroy(workpack_id, &name, &seen)) {
                stays.insert(name, error);
            }
        }
        let mut left = self.transport.list(workpack_id)?;
        left.retain(|name| matches!(name.kind(), Some(ObjectKind::KeyGrant { .. } | ObjectKind::RecoveryGrant { .. })));
        // Another PC can have taken out what this one could not.
        left.iter().find_map(|name| stays.remove(name)).map_or(Ok(left.is_empty()), Err)
    }

    /// Finishes a shred this PC has applied and not yet carried out, because events of the
    /// tender were still waiting to be uploaded.
    fn purge_if_shredded(&self, workpack_id: WorkpackId) -> Result<Destroyed, AppError> {
        if self.store.shredded(workpack_id)?.is_some() {
            return Ok(Destroyed::Yes);
        }
        // Only a shred request can make the fold shred, so a Work Pack without one is not folded.
        if self.store.events_of_type(workpack_id, "TenderShredRequested")?.is_empty() {
            return Ok(Destroyed::NotShredded);
        }
        let fold = self.service.view(workpack_id)?;
        let (Some(_), Some(tender)) = (fold.shredded, fold.state.tender.as_ref()) else {
            return Ok(Destroyed::NotShredded);
        };
        if self.store.outbox(usize::MAX)?.iter().any(|event| event.meta.workpack_id == workpack_id) {
            return Ok(Destroyed::WaitsForPush);
        }
        self.vault.shred(workpack_id, tender.key_epoch)?;
        // With nothing left to upload, this commit is the one in which the store purges the tender.
        self.service.rebuild(workpack_id)?;
        Ok(Destroyed::Yes)
    }

    /// UC-13: takes back every key of a Work Pack with the recovery key rebuilt from two
    /// shares of the kit, on a PC that was granted none of them.
    ///
    /// `granted_under` is the last directory the lost Authority's PC signed, verified under
    /// the Authority key the team had pinned. The recovery grants were signed by its devices,
    /// so they are checked against it and not against the directory this PC signs next. A
    /// grant that does not open, or that a device not allowed to grant that epoch signed, is
    /// listed and its key is not kept. Nor is a key that the event which began its epoch does not
    /// commit to, by the rule [`Self::pull`] applies to a grant, so the thief cannot leave the
    /// successor a key of its own. Nor is a key of an epoch whose start is contested
    /// ([`EPOCH_CONTESTED`]): [`Self::take_over_removing`] takes that one, once its cut has said
    /// which rotation counts. A rotation is sealed under the epoch it leaves, so after each
    /// round of keys taken this PC pulls, and goes on while a pull brings a key it can take.
    pub fn recover_keys(
        &self,
        workpack_id: WorkpackId,
        recovery: &RecoveryKey,
        granted_under: &VerifiedDirectory,
    ) -> PortResult<Recovered> {
        let port = |error: AppError| match error {
            AppError::Port(error) => error,
            _ => RECOVERY_PULL_FAILED,
        };
        let mut recovered = Recovered::default();
        let mut refused = BTreeMap::new();
        loop {
            let listed = self.transport.list(workpack_id)?;
            let mut epochs: Vec<u32> = listed
                .iter()
                .filter_map(|name| match name.kind() {
                    Some(ObjectKind::RecoveryGrant { epoch }) => Some(epoch),
                    _ => None,
                })
                .filter(|epoch| !recovered.epochs.contains(epoch))
                .collect();
            let (fold, contested) = self.fold_and_contests(workpack_id)?;
            epochs.extend(recovered.epochs.extract_if(.., |epoch| contested.contains(epoch)));
            epochs.sort_unstable();
            let mut took = false;
            for epoch in epochs {
                // This PC made the grant itself once it held the key, so the old directory no longer vouches for it.
                let name = ObjectName::recovery_grant(epoch);
                let held = self.vault.load(ContentKeyId { workpack_id, epoch })?;
                if !contested.contains(&epoch)
                    && held.is_some_and(|key| fold.key_commitment(epoch) == Some(key.commitment()))
                {
                    recovered.epochs.push(epoch);
                    refused.remove(&name);
                    // An earlier try can have stopped before it read what this key opens.
                    took = true;
                    continue;
                }
                let kept = self
                    .transport
                    .get(workpack_id, &name)
                    .and_then(|bytes| grant::accept_with_recovery(&bytes, &name, workpack_id, granted_under, recovery))
                    .and_then(|(key, signed)| {
                        if !grant::may_grant(granted_under, &signed) {
                            return Err(grant::GRANTER_NOT_ALLOWED);
                        }
                        if epoch == ContentKeyId::FIRST_EPOCH {
                            self.creation_commits_to(workpack_id, &key, &signed, granted_under, &listed)?
                                .keeps(signed.granted_by)?;
                        } else if contested.contains(&epoch) {
                            return Err(EPOCH_CONTESTED);
                        } else if fold.key_commitment(epoch) != Some(key.commitment()) {
                            return Err(fold.key_commitment(epoch).map_or(NO_COMMITMENT_YET, |_| KEY_NOT_COMMITTED));
                        }
                        self.vault.store(&key)
                    });
                match kept {
                    Ok(()) => {
                        recovered.epochs.push(epoch);
                        refused.remove(&name);
                        took = true;
                    }
                    Err(error) => _ = refused.insert(name, error),
                }
            }
            if !took {
                break;
            }
            self.pull(workpack_id).map_err(port)?;
        }
        recovered.epochs.sort_unstable();
        recovered.refused = refused.into_iter().collect();
        Ok(recovered)
    }

    /// What the tender's creation says of `key`, the first key `grant` holds (ADR-0048, ADR-0051).
    fn creation_commits_to(
        &self,
        workpack_id: WorkpackId,
        key: &ContentKey,
        grant: &GrantMeta,
        directory: &VerifiedDirectory,
        listed: &[ObjectName],
    ) -> PortResult<Creation> {
        let stored = match self.creation_named(workpack_id, grant, directory, listed) {
            Some(event_id) => {
                let name = ObjectName::event(event_id);
                if listed.contains(&name) { Some((event_id, self.transport.get(workpack_id, &name)?)) } else { None }
            }
            None => self.creation_searched(workpack_id, listed),
        };
        let Some((event_id, bytes)) = stored else { return Ok(Creation::NotFound) };
        let Some(writer) = envelope::claimed_creator(&bytes, workpack_id, event_id) else {
            return Ok(Creation::NotFound);
        };
        let candidate = MemoryKeyVault::new();
        candidate.store(key)?;
        Ok(match envelope::open(&bytes, workpack_id, event_id, directory, &candidate) {
            Ok(created) if created.payload.key_commitment == Some(key.commitment()) => Creation::Commits,
            Ok(_) => Creation::CommitsToAnotherKey,
            Err(error) if error == envelope::BAD_CIPHERTEXT => Creation::DoesNotOpen { writer },
            Err(error) => return Err(error),
        })
    }

    /// The creation's name, from the content hash the creating PC signs into each first-key grant
    /// it issues: `grant`'s, or that of a listed first-key grant to a device of `directory` or to
    /// the recovery slot.
    fn creation_named(
        &self,
        workpack_id: WorkpackId,
        grant: &GrantMeta,
        directory: &VerifiedDirectory,
        listed: &[ObjectName],
    ) -> Option<EventId> {
        let first = ContentKeyId::FIRST_EPOCH;
        let named = |meta: &GrantMeta| {
            let content = meta.creation?;
            (names::creation_workpack(first, meta.granted_by, content) == workpack_id)
                .then(|| names::event_id(workpack_id, first, meta.granted_by, content))
        };
        let first_key_slot = |name: &&ObjectName| match name.kind() {
            Some(ObjectKind::KeyGrant { epoch, device_id }) => {
                epoch == first && directory.device(device_id).is_ok_and(|device| device.is_some())
            }
            Some(ObjectKind::RecoveryGrant { epoch }) => epoch == first,
            _ => false,
        };
        named(grant).or_else(|| {
            listed.iter().filter(first_key_slot).find_map(|name| {
                let bytes = self.transport.get(workpack_id, name).ok()?;
                named(&grant::verify(&bytes, name, workpack_id, directory).ok()?)
            })
        })
    }

    /// The first listed event whose clear fields claim to be the creation, with its bytes. Only the
    /// creation's own name can, so a file this PC cannot read is skipped.
    fn creation_searched(&self, workpack_id: WorkpackId, listed: &[ObjectName]) -> Option<(EventId, Vec<u8>)> {
        listed.iter().find_map(|name| {
            let Some(ObjectKind::Event(event_id)) = name.kind() else { return None };
            let bytes = self.transport.get(workpack_id, name).ok()?;
            envelope::claimed_creator(&bytes, workpack_id, event_id).map(|_| (event_id, bytes))
        })
    }

    /// Grants every key this PC holds for the Work Pack, up to `latest_epoch`, to each active
    /// device and to the recovery slot, wherever no grant is stored yet.
    ///
    /// A push calls this before it uploads a `TenderCreated` or a `KeyEpochRotated` event.
    /// The Authority's PC also calls it after it adds a PC without a rotation. The recipients
    /// come from the directory this PC verified, never from a list the host supplies. A PC
    /// grants only the epochs [`grant::may_grant`] allows it: the PC that created the Work
    /// Pack its first key, with the creation event's hash that proves it, and the Authority's
    /// PC every epoch.
    ///
    /// Only an outage stops the push. A slot another PC filled first counts as delivered. A slot
    /// this PC cannot write for another reason, such as an entry of the wrong kind the folder
    /// cannot move, does not hold the event back from the PCs whose slots took their grant. The PCs
    /// that may fill the slot try it again on every pull and report it.
    pub fn deliver_keys(&self, workpack_id: WorkpackId, latest_epoch: u32) -> PortResult<()> {
        let listed: BTreeSet<ObjectName> = self.transport.list(workpack_id)?.into_iter().collect();
        outage(self.publish_directory(workpack_id, &listed, &self.directory.current()?))?;
        for (_, put) in self.grant_missing(workpack_id, &listed, latest_epoch)? {
            outage(put)?;
        }
        Ok(())
    }

    /// [`Self::grant_held`] for every epoch up to `latest_epoch`.
    fn grant_missing(
        &self,
        workpack_id: WorkpackId,
        listed: &BTreeSet<ObjectName>,
        latest_epoch: u32,
    ) -> PortResult<Vec<(ObjectName, PortResult<()>)>> {
        self.grant_held(workpack_id, listed, 1..=latest_epoch)
    }

    /// Grants each key of `epochs` this PC holds to every slot it may fill whose grant the listing
    /// lacks, and returns each put. Sealing draws fresh randomness, so only a missing slot gets a
    /// grant. The Authority's PC fills the slot of each active device and the recovery slot. So
    /// does the PC that created the Work Pack, for the first key. Any other PC fills one slot, for
    /// a later key: that of the Authority's PC (ADR-0053). The Authority's PC makes every later
    /// key, so a PC whose directory is an older one hands it to nobody who should not hold it.
    fn grant_held(
        &self,
        workpack_id: WorkpackId,
        listed: &BTreeSet<ObjectName>,
        epochs: impl IntoIterator<Item = u32>,
    ) -> PortResult<Vec<(ObjectName, PortResult<()>)>> {
        let directory = self.directory.current()?;
        let authority = directory.authority_device();
        let is_authority = authority == Some(self.identity.device_id());
        let creation = self.creation_proof(workpack_id)?;
        let (devices, recovery) = (directory.active_devices(), directory.recovery_public());
        let slot = |epoch, to: &GrantTo<'_>| match to {
            GrantTo::Device(device) => ObjectName::key_grant(epoch, device.device_id),
            GrantTo::Recovery(_) => ObjectName::recovery_grant(epoch),
        };
        let mut puts = Vec::new();
        for epoch in epochs {
            let proof = creation.filter(|_| epoch == ContentKeyId::FIRST_EPOCH);
            let to_the_authority_alone = !is_authority && proof.is_none();
            if to_the_authority_alone && epoch == ContentKeyId::FIRST_EPOCH {
                continue;
            }
            let missing: Vec<GrantTo<'_>> = devices
                .iter()
                .filter(|device| !to_the_authority_alone || Some(device.device_id) == authority)
                .map(GrantTo::Device)
                .chain((!to_the_authority_alone).then_some(GrantTo::Recovery(&recovery)))
                .filter(|to| !listed.contains(&slot(epoch, to)))
                .collect();
            if missing.is_empty() {
                continue;
            }
            let _granting = self.granting();
            let Some(key) = self.vault.load(ContentKeyId { workpack_id, epoch })? else { continue };
            for to in missing {
                let grant = grant::issue(&key, to, &self.identity, proof, self.entropy.as_ref())?;
                let put = self.transport.put(workpack_id, &grant.name, &grant.bytes);
                puts.push((grant.name, put));
            }
        }
        Ok(puts)
    }

    /// The content hash of the Work Pack's creation event, when this PC wrote that event.
    fn creation_proof(&self, workpack_id: WorkpackId) -> PortResult<Option<ContentHash>> {
        let me = self.identity.device_id();
        let created = self.store.events_of_type(workpack_id, "TenderCreated")?;
        Ok(created.iter().find_map(|event| {
            let content = names::payload_hash(&event.payload)?;
            let opened_here = matches!(event.payload.body, EventBody::TenderCreated(_))
                && event.meta.device_id == me
                && names::creation_workpack(event.meta.key_epoch, me, content) == workpack_id;
            opened_here.then_some(content)
        }))
    }

    /// The Authority's PC keeps a copy of the directory in force in every Work Pack, so the
    /// other PCs learn of a new or a removed PC on their next pull (ADR-0016).
    fn publish_directory(
        &self,
        workpack_id: WorkpackId,
        listed: &BTreeSet<ObjectName>,
        directory: &VerifiedDirectory,
    ) -> PortResult<()> {
        if directory.authority_device() != Some(self.identity.device_id()) {
            return Ok(());
        }
        let pinned = self.directory.pinned()?;
        self.put_once(workpack_id, listed, &ObjectName::directory(pinned.serial), &pinned.directory)
    }

    /// Puts an object unless its name is taken. Names are immutable and sealing draws fresh
    /// randomness, so a second grant for a slot never has the bytes of the first: a taken
    /// slot counts as delivered. If someone else filled it with other bytes, the PC that
    /// reads it refuses them and reports it.
    fn put_once(
        &self,
        workpack_id: WorkpackId,
        listed: &BTreeSet<ObjectName>,
        name: &ObjectName,
        bytes: &[u8],
    ) -> PortResult<()> {
        if listed.contains(name) {
            return Ok(());
        }
        match self.transport.put(workpack_id, name, bytes) {
            Err(error) if error.kind == PortErrorKind::Conflict => Ok(()),
            done => done,
        }
    }

    /// Uploads the outbox, oldest first. A failure stops the drain and leaves the rest queued.
    pub fn push(&self) -> PushReport {
        let mut report = PushReport::default();
        if let Err(error) = self.drain(&mut report) {
            report.stopped = Some(error);
        }
        report
    }

    fn drain(&self, report: &mut PushReport) -> PortResult<()> {
        loop {
            let batch = self.store.outbox(PUSH_BATCH)?;
            if batch.is_empty() {
                return Ok(());
            }
            for event in &batch {
                self.upload(event)?;
                self.store.mark_uploaded(event.meta.event_id)?;
                report.uploaded.push(event.meta.event_id);
            }
        }
    }

    /// Puts what an event depends on before the event itself: a version's section file, and
    /// the grants of a key the event brings into use. So a peer that holds the event can
    /// always find the file and already holds the key. Before an attested event goes the directory, which names the kit.
    fn upload(&self, event: &RecordedEvent) -> PortResult<()> {
        let workpack_id = event.meta.workpack_id;
        match &event.payload.body {
            EventBody::SectionVersionPublished(version) => {
                let sealed = self.files.sealed(workpack_id, version.version_id)?.ok_or(SECTION_FILE_MISSING)?;
                object::check_name(&sealed, version.version_id)?;
                self.transport.put(workpack_id, &ObjectName::section_version(version.version_id), &sealed)?;
            }
            EventBody::TenderCreated(_) => self.deliver_keys(workpack_id, event.meta.key_epoch)?,
            EventBody::KeyEpochRotated(rotated) => self.deliver_keys(workpack_id, rotated.new_epoch)?,
            // The kit can be a new one that no other PC has heard of. After a deletion this PC writes nothing here again.
            // A directory that cannot be put there must not stop the deletion: each PC decides again once it has one.
            _ if event.attested() => {
                outage(self.publish_directory(workpack_id, &BTreeSet::new(), &self.directory.current()?))?;
            }
            _ => {}
        }
        let key_id = ContentKeyId { workpack_id, epoch: event.meta.key_epoch };
        let key = self.vault.load(key_id)?.ok_or(envelope::UNKNOWN_EPOCH)?;
        let sealed = envelope::seal(event, &key, &self.identity, self.entropy.as_ref())?;
        let name = ObjectName::event(event.meta.event_id);
        let stored = match self.transport.put(workpack_id, &name, &sealed) {
            Err(error) if error.kind == PortErrorKind::Conflict => self.uploaded_before(event, &name, sealed)?,
            done => done.map(|()| sealed)?,
        };
        self.envelopes.keep_envelope(workpack_id, event.meta.event_id, &stored)
    }

    /// `envelope::seal` draws a fresh random nonce, so sealing the same event again gives
    /// other bytes. After a crash between `put` and `mark_uploaded`, the retry meets its own
    /// earlier upload as a conflict. That upload counts when it opens as this very event, and
    /// its bytes are the ones to keep. Bytes no device signed for this name, as someone who
    /// can write to the Work Pack left them, are set aside and `sealed` goes in their place.
    fn uploaded_before(&self, event: &RecordedEvent, name: &ObjectName, sealed: Vec<u8>) -> PortResult<Vec<u8>> {
        let workpack_id = event.meta.workpack_id;
        let stored = self.transport.get(workpack_id, name)?;
        let directory = self.directory.current()?;
        match envelope::open(&stored, workpack_id, event.meta.event_id, &directory, self.vault.as_ref()) {
            Ok(held) if held == *event => Ok(stored),
            Err(error) if DAMAGED_EVENT.contains(&error) => {
                self.transport.set_aside(workpack_id, name, &stored)?;
                self.transport.put(workpack_id, name, &sealed)?;
                Ok(sealed)
            }
            _ => Err(NAME_TAKEN),
        }
    }

    /// Fetches, checks and stores what other PCs wrote to one Work Pack.
    ///
    /// Fails only when this PC is not enrolled, the Work Pack cannot be listed or this PC's
    /// own store cannot be read. A bad or missing object never blocks the others; it is
    /// listed in the report. A tender that has been shredded takes nothing: the store's
    /// tombstone stops the pull before it lists the Work Pack, so no grant, key or event of
    /// it is read again.
    pub fn pull(&self, workpack_id: WorkpackId) -> Result<PullReport, AppError> {
        let mut report = PullReport::default();
        if self.purge_if_shredded(workpack_id)? != Destroyed::NotShredded {
            return Ok(report);
        }
        let listed = self.transport.list(workpack_id)?;
        let (directory, is_behind) = self.take_directories(workpack_id, &listed, &mut report)?;
        let mut not_taken = BTreeMap::new();
        self.take_key_grants(workpack_id, &listed, &directory, &mut not_taken, &mut report)?;
        let (held, latest_epoch) = self.take_events(workpack_id, &listed, &directory, &mut not_taken, &mut report)?;
        if is_behind {
            // The directory that this PC does not hold can list the PC as one of the Authority.
            let unknown = not_taken.iter().filter(|(_, error)| **error == envelope::UNKNOWN_DEVICE);
            report.unread.extend(unknown.filter_map(|(name, _)| match name.kind() {
                Some(ObjectKind::Event(event_id)) => Some((event_id, None)),
                _ => None,
            }));
        }
        if !report.from_a_newer_app.is_empty() {
            let removed = self.service.view(workpack_id)?.state.removed_devices;
            report.from_a_newer_app.retain(|_, writer| directory.is_active(*writer) && !removed.contains(writer));
        }
        for (name, error) in not_taken {
            if !report.from_a_newer_app.contains_key(&name) {
                report.not_taken(name, error);
            }
        }
        let listed_events: BTreeSet<EventId> = listed
            .iter()
            .filter_map(|name| match name.kind() {
                Some(ObjectKind::Event(event_id)) => Some(event_id),
                _ => None,
            })
            .collect();
        self.service.listed(workpack_id, self.identity.device_id(), &listed_events)?;
        if self.store.shredded(workpack_id)?.is_some() {
            // The batch carried the shred, and the store purged the tender in that commit.
            self.vault.shred(workpack_id, latest_epoch)?;
            return Ok(report);
        }

        if self.purge_if_shredded(workpack_id)? == Destroyed::NotShredded {
            // After the events: one of them can delete the tender, or say that another key of an epoch is the right one.
            let mut listed_set: BTreeSet<ObjectName> = listed.iter().cloned().collect();
            self.grant_again(workpack_id, &mut listed_set, &directory, &mut report)?;
            self.key_not_granted(workpack_id, &listed_set, &directory, &mut report)?;
            let versions = self.store.events_of_type(workpack_id, "SectionVersionPublished")?;
            self.fetch_section_files(workpack_id, &listed, &versions, &mut report)?;
            self.put_back(workpack_id, &listed, &held, &versions, &mut report)?;
            self.keep_creation(workpack_id, &listed, &directory, &mut report)?;
        }
        Ok(report)
    }

    /// The held take-overs and deletions that nobody had attested as far as this PC knew, and that the directory now
    /// says the kit attested. The event can arrive before the directory that names its kit, and a PC that joined under
    /// an old directory learns of the list of earlier attestations later. The key that opened the event can be gone by
    /// then, because a take-over can put another key in its place.
    fn newly_attested(
        &self,
        workpack_id: WorkpackId,
        directory: &VerifiedDirectory,
    ) -> Result<Vec<RecordedEvent>, AppError> {
        let mut found = Vec::new();
        for event_type in ["TakeOver", "TenderShredRequested"] {
            let held = self.store.events_of_type(workpack_id, event_type)?;
            for event in held.into_iter().filter(|event| !event.attested()) {
                let Some(kept) = self.envelopes.envelope(workpack_id, event.meta.event_id)? else { continue };
                let attested = envelope::attest_held(event, &kept, directory);
                found.extend(attested.inspect(|event| self.keep_in_mind(event)));
            }
        }
        Ok(found)
    }

    /// Opens and stores the listed events this PC does not hold, in passes. Returns the events held
    /// afterwards and an epoch at or above every key of the Work Pack this PC may hold.
    fn take_events(
        &self,
        workpack_id: WorkpackId,
        listed: &[ObjectName],
        directory: &VerifiedDirectory,
        not_taken: &mut BTreeMap<ObjectName, PortError>,
        report: &mut PullReport,
    ) -> Result<(BTreeSet<EventId>, u32), AppError> {
        let mut held = self.store.event_ids(workpack_id)?;
        let mut latest_epoch = 1;
        let mut newly_attested = self.newly_attested(workpack_id, directory)?;
        loop {
            let mut opened = std::mem::take(&mut newly_attested);
            for name in listed {
                if let Some(ObjectKind::Event(event_id)) = name.kind()
                    && !held.contains(&event_id)
                {
                    report.unread.remove(&event_id);
                    let bytes = self.transport.get(workpack_id, name).inspect_err(|error| {
                        // Without the bytes nobody knows whose event it is, but no event is too large.
                        if *error != OBJECT_TOO_LARGE {
                            report.unread.insert(event_id, None);
                        }
                    });
                    let event = bytes.and_then(|bytes| {
                        let opened = envelope::open(&bytes, workpack_id, event_id, directory, self.vault.as_ref());
                        let event = opened.or_else(|error| {
                            if error == envelope::UNKNOWN_SCHEMA {
                                let writer = envelope::verify(&bytes, workpack_id, event_id, directory)?.device_id;
                                report.from_a_newer_app.insert(name.clone(), writer);
                            }
                            // Only a PC of the Authority writes a rotation. What another PC wrote must not hold up a
                            // change of the kit.
                            let unopened = envelope::of_the_authority(&bytes, workpack_id, event_id, directory);
                            if let Some(unopened) = unopened {
                                report.unread.insert(event_id, Some(unopened));
                                if unopened.is_attested {
                                    // At once, whatever else of this pull fails.
                                    self.envelopes.note_attested(event_id, false).inspect_err(|_| {
                                        self.unnoted().entry(event_id).or_insert(false);
                                    })?;
                                }
                            }
                            Err(self.set_aside_if(&DAMAGED_EVENT, workpack_id, name, &bytes, error))
                        })?;
                        self.keep_envelope(&event, &bytes).inspect_err(|_| {
                            report.unread.insert(event_id, None);
                        })?;
                        Ok(event)
                    });
                    match event {
                        Ok(event) => {
                            not_taken.remove(name);
                            opened.push(event);
                        }
                        Err(error) => _ = not_taken.insert(name.clone(), error),
                    }
                }
            }
            if opened.is_empty() {
                break;
            }
            // Every stored event opened under a key this PC holds, so this bounds the epochs in its
            // vault. Only a pull that takes something can purge, so only then is everything read.
            let stored = self.store.events(workpack_id)?;
            let epochs = stored.iter().chain(&opened).map(|e| e.meta.key_epoch.saturating_add(1));
            latest_epoch = epochs.fold(latest_epoch, u32::max);
            let before = report.stored.len();
            self.receive(workpack_id, opened, report);
            held.extend(report.stored[before..].iter().copied());
            // A batch that carried the shred purged the tender: there is no key left to take.
            if self.store.shredded(workpack_id)?.is_some()
                || !self.take_key_grants(workpack_id, listed, directory, not_taken, report)?
            {
                break;
            }
        }
        Ok((held, latest_epoch))
    }

    /// Grants again every key this PC holds that the listing lacks a grant of, in each slot it may
    /// fill ([`Self::grant_held`]). The epochs are the first and each one a rotation this PC holds
    /// names, so an epoch a rotation skipped (ADR-0044) leaves no key behind it ungranted. The
    /// Authority's PC first takes out each recovery grant that no device of its directory signed
    /// for its slot: nothing else reads those until the day the recovery kit is needed. It keeps no copy
    /// when it holds the key, because an old kit can still open a damaged grant. For the same
    /// reason it makes each one itself when another PC did, once it holds the key that the start of
    /// the epoch commits to. That PC may not have heard of the kit in force (ADR-0085). While the
    /// start is contested, the other grant can be the one of the right key, so it stays. It also stays
    /// while this PC may lack a rotation, because that one can contest the start.
    fn grant_again(
        &self,
        workpack_id: WorkpackId,
        listed: &mut BTreeSet<ObjectName>,
        directory: &VerifiedDirectory,
        report: &mut PullReport,
    ) -> Result<(), AppError> {
        if directory.authority_device() == Some(self.identity.device_id()) {
            let read_all = !self.may_lack_a_rotation(workpack_id, report)?;
            let recovery: Vec<(ObjectName, u32)> = listed
                .iter()
                .filter_map(|name| match name.kind() {
                    Some(ObjectKind::RecoveryGrant { epoch }) => Some((name.clone(), epoch)),
                    _ => None,
                })
                .collect();
            for (name, epoch) in recovery {
                let checked = self.transport.get(workpack_id, &name).and_then(|bytes| {
                    match grant::verify(&bytes, &name, workpack_id, directory) {
                        Err(error) if DAMAGED_RECOVERY_GRANT.contains(&error) => {
                            let taken_out = if read_all && self.holds_committed_key(workpack_id, epoch)? {
                                self.transport.destroy(workpack_id, &name, &bytes)
                            } else {
                                self.transport.set_aside(workpack_id, &name, &bytes)
                            };
                            taken_out.map(|()| false)
                        }
                        Ok(meta)
                            if read_all
                                && meta.granted_by != self.identity.device_id()
                                && self.holds_committed_key(workpack_id, meta.epoch)? =>
                        {
                            self.transport.destroy(workpack_id, &name, &bytes).map(|()| false)
                        }
                        _ => Ok(true),
                    }
                });
                match checked {
                    Ok(true) => {}
                    Ok(false) => _ = listed.remove(&name),
                    Err(error) => report.not_taken(name, error),
                }
            }
        }
        let mut epochs = BTreeSet::from([ContentKeyId::FIRST_EPOCH]);
        for event in self.store.events_of_type(workpack_id, "KeyEpochRotated")? {
            if let EventBody::KeyEpochRotated(rotated) = &event.payload.body {
                epochs.insert(rotated.new_epoch);
            }
        }
        for (name, put) in self.grant_held(workpack_id, listed, epochs)? {
            report.put_back(name, put);
        }
        Ok(())
    }

    /// Whether the grants of this tender for the recovery kit must stay as they are, because a rotation can be in an
    /// event that this PC could not read or store, or in one that it holds and that waits for an event before it. Such a
    /// rotation can say that another key of its epoch is the right one.
    ///
    /// Only a PC that had charge of the tender can have written one, and it counts no more once the kit or this PC shut
    /// its writer out. Any other removal can be the work of a lost PC, on a branch that this PC does not see as one yet.
    /// Once every PC that had charge is this one or shut out, no other can have been given it, unless a hand-over of this
    /// PC still waits.
    pub fn may_lack_a_rotation(&self, workpack_id: WorkpackId, report: &PullReport) -> Result<bool, AppError> {
        let rotations = self.store.events_of_type(workpack_id, "KeyEpochRotated")?;
        if !report.failed.is_empty() || rotations.is_empty() && report.unread.is_empty() {
            return Ok(!report.failed.is_empty());
        }
        let fold = self.service.view(workpack_id)?;
        let mut shut_out = BTreeSet::new();
        for event in rotations.iter().chain(&self.store.events_of_type(workpack_id, "TakeOver")?) {
            if fold.verdict(event.meta.event_id).is_some_and(|judged| judged.verdict.is_ok()) {
                match &event.payload.body {
                    EventBody::TakeOver(take_over) => {
                        shut_out.extend(take_over.removed.iter().chain([&take_over.from]));
                    }
                    EventBody::KeyEpochRotated(own) if event.meta.device_id == self.identity.device_id() => {
                        shut_out.extend(&own.removed);
                    }
                    _ => {}
                }
            }
        }
        shut_out.retain(|device_id| fold.state.removed_devices.contains(device_id));
        let me = self.identity.device_id();
        let waits = |event: &RecordedEvent| fold.waiting.contains(&event.meta.event_id);
        let hand_overs = self.store.events_of_type(workpack_id, "HandOver")?;
        let had_charge = fold.had_charge();
        let is_settled = fold.reports.anchor_forked.is_empty()
            && !had_charge.is_empty()
            && had_charge.iter().all(|device_id| *device_id == me || shut_out.contains(device_id))
            && !hand_overs.iter().any(|event| event.meta.device_id == me && waits(event));
        let counts = |event: &Unopened| {
            event.is_attested || event.device_id == me || !(is_settled || shut_out.contains(&event.device_id))
        };
        Ok(report.unread.values().any(|event| event.as_ref().is_none_or(counts))
            || rotations.iter().any(|event| {
                let written = Unopened { device_id: event.meta.device_id, is_attested: false };
                waits(event) && event.payload.office == Role::Authority && counts(&written)
            }))
    }

    /// Reports [`KEY_NOT_GRANTED`] when this PC, active and not removed from the tender, lacks
    /// the key of the tender's epoch and no grant of it to this PC is listed. Its events of that
    /// epoch would otherwise wait in silence. A rotation is sealed under the epoch it leaves,
    /// so this PC knows the new epoch.
    fn key_not_granted(
        &self,
        workpack_id: WorkpackId,
        listed: &BTreeSet<ObjectName>,
        directory: &VerifiedDirectory,
        report: &mut PullReport,
    ) -> Result<(), AppError> {
        let me = self.identity.device_id();
        if !directory.active_devices().iter().any(|device| device.device_id == me) {
            return Ok(());
        }
        let lacks = |epoch| -> PortResult<bool> {
            Ok(self.vault.load(ContentKeyId { workpack_id, epoch })?.is_none()
                && !listed.contains(&ObjectName::key_grant(epoch, me)))
        };
        let mut rotated_to_a_lacking_key = false;
        for event in self.store.events_of_type(workpack_id, "KeyEpochRotated")? {
            if let EventBody::KeyEpochRotated(rotated) = &event.payload.body {
                rotated_to_a_lacking_key |= lacks(rotated.new_epoch)?;
            }
        }
        if !rotated_to_a_lacking_key {
            return Ok(());
        }
        let fold = self.service.view(workpack_id)?;
        if let Some(tender) = fold.state.tender
            && !fold.state.removed_devices.contains(&me)
            && lacks(tender.key_epoch)?
        {
            report.refused.push((ObjectName::key_grant(tender.key_epoch, me), KEY_NOT_GRANTED));
        }
        Ok(())
    }

    fn set_aside_if(
        &self,
        damaged: &[PortError],
        workpack_id: WorkpackId,
        name: &ObjectName,
        bytes: &[u8],
        error: PortError,
    ) -> PortError {
        if damaged.contains(&error) {
            // The refusal is reported either way; a Work Pack that cannot set bytes aside keeps them.
            let _ = self.transport.set_aside(workpack_id, name, bytes);
        }
        error
    }

    /// Every PC puts back the creation it holds when the copy the Work Pack stores does not open
    /// with the first key, which the creation it holds commits to. Only the creation's writer can
    /// seal such a copy, and while it stands no PC can take its first key. That writer's PC can be
    /// the stolen Authority PC, so this is not left to the Authority's PC (ADR-0053). A copy that
    /// opens stays, whatever its bytes: sealing the same event twice gives two.
    fn keep_creation(
        &self,
        workpack_id: WorkpackId,
        listed: &[ObjectName],
        directory: &VerifiedDirectory,
        report: &mut PullReport,
    ) -> Result<(), AppError> {
        let Some(creation) = self.store.events_of_type(workpack_id, "TenderCreated")?.into_iter().next() else {
            return Ok(());
        };
        let (event_id, name) = (creation.meta.event_id, ObjectName::event(creation.meta.event_id));
        // This pull opened the listed copy with the first key and kept its bytes.
        if report.stored.contains(&event_id) {
            return Ok(());
        }
        let Some(kept) = self.envelopes.envelope(workpack_id, event_id)?.filter(|_| listed.contains(&name)) else {
            return Ok(());
        };
        let stored = match self.transport.get(workpack_id, &name) {
            Ok(stored) if stored != kept => stored,
            Ok(_) => return Ok(()),
            Err(error) => {
                report.not_taken(name, error);
                return Ok(());
            }
        };
        let opened = envelope::open(&stored, workpack_id, event_id, directory, self.vault.as_ref());
        if matches!(opened, Err(error) if error == envelope::BAD_CIPHERTEXT) {
            let put = self
                .transport
                .set_aside(workpack_id, &name, &stored)
                .and_then(|()| self.transport.put(workpack_id, &name, &kept));
            report.put_back(name, put);
        }
        Ok(())
    }

    /// Puts back every event and section file this PC holds that the listing lacks. An event
    /// goes back as the envelope this PC kept, the author's own bytes; one of this PC's own
    /// without a kept copy is sealed again. An event still in the outbox is the push's to send.
    fn put_back(
        &self,
        workpack_id: WorkpackId,
        listed: &[ObjectName],
        held: &BTreeSet<EventId>,
        versions: &[RecordedEvent],
        report: &mut PullReport,
    ) -> Result<(), AppError> {
        let listed: BTreeSet<&ObjectName> = listed.iter().collect();
        let lost: Vec<EventId> = held.iter().copied().filter(|id| !listed.contains(&ObjectName::event(*id))).collect();
        let queued: BTreeSet<EventId> = if lost.is_empty() {
            BTreeSet::new()
        } else {
            self.store.outbox(usize::MAX)?.iter().map(|e| e.meta.event_id).collect()
        };
        let mut unkept = BTreeSet::new();
        for event_id in lost.into_iter().filter(|id| !queued.contains(id)) {
            let name = ObjectName::event(event_id);
            match self.envelopes.envelope(workpack_id, event_id)? {
                Some(bytes) => {
                    let put = self.transport.put(workpack_id, &name, &bytes);
                    report.put_back(name, put);
                }
                None => {
                    unkept.insert(event_id);
                }
            }
        }
        if !unkept.is_empty() {
            for event in self.store.events_of_device(workpack_id, self.identity.device_id())? {
                if unkept.contains(&event.meta.event_id) {
                    report.put_back(ObjectName::event(event.meta.event_id), self.upload(&event));
                }
            }
        }
        for event in versions {
            let EventBody::SectionVersionPublished(version) = &event.payload.body else { continue };
            let name = ObjectName::section_version(version.version_id);
            if !listed.contains(&name)
                && let Some(sealed) = self.files.sealed(workpack_id, version.version_id)?
            {
                let put = self.transport.put(workpack_id, &name, &sealed);
                report.put_back(name, put);
            }
        }
        Ok(())
    }

    /// Takes every directory stored above the serial this PC holds, lowest first, and
    /// returns the one in force afterwards. Each is accepted only under the pinned Authority
    /// key and never below the serial already held. One that fails is reported and not
    /// adopted, and the round goes on with the directory this PC trusts.
    ///
    /// The name only says where to look. What counts is the serial the Authority signed.
    ///
    /// Also says whether a newer one is there that this PC could not read or save.
    fn take_directories(
        &self,
        workpack_id: WorkpackId,
        listed: &[ObjectName],
        report: &mut PullReport,
    ) -> Result<(VerifiedDirectory, bool), AppError> {
        let mut current = self.directory.current()?;
        let mut newer: Vec<u64> = listed
            .iter()
            .filter_map(|name| match name.kind() {
                Some(ObjectKind::Directory { serial }) if serial > current.serial() => Some(serial),
                _ => None,
            })
            .collect();
        newer.sort_unstable();
        let mut not_held = Vec::new();
        for serial in newer {
            let name = ObjectName::directory(serial);
            let taken = match self.transport.get(workpack_id, &name) {
                Ok(bytes) => self.directory.adopt(&bytes).inspect_err(|_| {
                    // The Authority signed it, so this PC's own store refused it.
                    let signed = self.directory.pinned().and_then(|pin| directory::verify(&bytes, &pin.authority, 0));
                    not_held.extend(signed.map(|signed| signed.serial()));
                }),
                Err(error) => {
                    if error != OBJECT_TOO_LARGE {
                        not_held.push(serial);
                    }
                    Err(error)
                }
            };
            match taken {
                Ok(adopted) => current = adopted,
                Err(error) => report.not_taken(name, error),
            }
        }
        self.keep_directory(workpack_id, listed, report)?;
        let is_behind = not_held.into_iter().any(|serial| serial > current.serial());
        Ok((current, is_behind))
    }

    /// Every PC keeps the directory it holds in the Work Pack, so a PC that has not taken it
    /// yet can. It puts the signed bytes back when the name is missing. The bytes under the name
    /// are right only when they are a directory of that serial under the pinned Authority key, so
    /// an older directory copied under a newer name is put right (D2). Any other bytes are set
    /// aside and this PC's own put back, a directory under another key included: no PC can tell a
    /// key it has not pinned from one of a stranger's making, and after a theft the key a PC
    /// re-pinned away from is the thief's.
    fn keep_directory(
        &self,
        workpack_id: WorkpackId,
        listed: &[ObjectName],
        report: &mut PullReport,
    ) -> Result<(), AppError> {
        let pinned = self.directory.pinned()?;
        let name = ObjectName::directory(pinned.serial);
        let right = |stored: &[u8]| {
            stored == pinned.directory
                || directory::verify(stored, &pinned.authority, 0).is_ok_and(|held| held.serial() == pinned.serial)
        };
        let put = if listed.contains(&name) {
            match self.transport.get(workpack_id, &name) {
                Ok(stored) if right(&stored) => return Ok(()),
                Ok(stored) => self
                    .transport
                    .set_aside(workpack_id, &name, &stored)
                    .and_then(|()| self.transport.put(workpack_id, &name, &pinned.directory)),
                Err(error) => Err(error),
            }
        } else {
            self.transport.put(workpack_id, &name, &pinned.directory)
        };
        report.put_back(name, put);
        Ok(())
    }

    /// Takes the content keys granted to this device, before the events they open. A key goes
    /// into the vault only when the device that granted it was allowed to grant that epoch, and
    /// the event that began the epoch commits to it: the creation for epoch 1, which this PC opens
    /// with the key to read it, and the rotation the fold counts for a later epoch. A grant
    /// whose key the creation or the counted rotation does not commit to is set aside, so the
    /// Authority's PC grants the slot again. A grant of an epoch no counted rotation names yet is
    /// checked and left in the folder, not taken: its rotation may come later in the same pull.
    ///
    /// Which rotation the fold counts can turn on which events a PC holds, and a thief with the
    /// stolen Authority PC can write events (ADR-0053). So a grant of an epoch whose start is
    /// contested is checked and left where it is ([`EPOCH_CONTESTED`]) until this PC holds the
    /// take-over that settles the contest ([`Self::settled`]), and a key this PC holds stays,
    /// whatever the fold counts now. One held key is replaced, from a grant the counted
    /// rotation commits to: a key whose own rotation a take-over cut. A take-over needs two shares
    /// of the kit, so nothing a thief writes makes a PC give up a key.
    /// Returns whether a key was stored.
    fn take_key_grants(
        &self,
        workpack_id: WorkpackId,
        listed: &[ObjectName],
        directory: &VerifiedDirectory,
        not_taken: &mut BTreeMap<ObjectName, PortError>,
        report: &mut PullReport,
    ) -> Result<bool, AppError> {
        let me = self.identity.device_id();
        let rotations: Vec<(EventId, u32, Option<KeyCommitment>)> = self
            .store
            .events_of_type(workpack_id, "KeyEpochRotated")?
            .into_iter()
            .filter_map(|e| match e.payload.body {
                EventBody::KeyEpochRotated(r) => Some((e.meta.event_id, r.new_epoch, e.payload.key_commitment)),
                _ => None,
            })
            .collect();
        let mut judged = None;
        let mut stored = false;
        for name in listed {
            let Some(ObjectKind::KeyGrant { epoch, device_id }) = name.kind() else { continue };
            // A grant an earlier pass of this pull refused stays refused: nothing it rests on changed.
            if device_id != me || not_taken.contains_key(name) {
                continue;
            }
            let id = ContentKeyId { workpack_id, epoch };
            let held = self.vault.load(id)?;
            let want = if epoch == ContentKeyId::FIRST_EPOCH {
                // A held first key was checked against the creation when it was taken.
                if held.is_some() {
                    continue;
                }
                Committed::ByCreation
            } else {
                let named: Vec<(EventId, Option<KeyCommitment>)> =
                    rotations.iter().filter(|(_, e, _)| *e == epoch).map(|(id, _, c)| (*id, *c)).collect();
                let settled = |key: &ContentKey| named.iter().all(|(_, c)| *c == Some(key.commitment()));
                if held.as_ref().is_some_and(settled) && !named.is_empty() {
                    continue;
                }
                let held = held.as_ref().map(ContentKey::commitment);
                if named.is_empty() {
                    if held.is_some() {
                        continue;
                    }
                    Committed::NotYet
                } else {
                    let (fold, contested): &(Fold, BTreeSet<u32>) = match &mut judged {
                        Some(judged) => judged,
                        none => none.insert(self.fold_and_contests(workpack_id)?),
                    };
                    let cut_by_a_take_over = |held: KeyCommitment| {
                        let cut = |rotation| fold.reports.spine_cut.values().any(|gone| gone.contains(rotation));
                        named.iter().any(|(rotation, commits)| *commits == Some(held) && cut(rotation))
                    };
                    match (fold.key_commitment(epoch), held) {
                        (_, Some(_)) if contested.contains(&epoch) => continue,
                        (_, None) if contested.contains(&epoch) => Committed::Contested,
                        (Some(want), Some(held)) if held == want || !cut_by_a_take_over(held) => continue,
                        (Some(want), _) => Committed::To(want),
                        (None, Some(_)) => continue,
                        (None, None) => Committed::NotYet,
                    }
                }
            };
            if matches!(want, Committed::Contested) {
                // The events its key reads ahead change what the fold says of every epoch.
                judged = None;
            }
            let taken = self
                .transport
                .get(workpack_id, name)
                .and_then(|bytes| {
                    grant::accept(&bytes, name, workpack_id, directory, &self.identity)
                        .and_then(|(key, signed)| {
                            if grant::may_grant(directory, &signed) {
                                Ok((key, signed))
                            } else {
                                Err(grant::GRANTER_NOT_ALLOWED)
                            }
                        })
                        .and_then(|(key, signed)| match want {
                            Committed::To(want) if key.commitment() == want => Ok(Some(key)),
                            Committed::To(_) => Err(KEY_NOT_COMMITTED),
                            Committed::ByCreation => self
                                .creation_commits_to(workpack_id, &key, &signed, directory, listed)?
                                .keeps(signed.granted_by)
                                .map(|()| Some(key)),
                            Committed::NotYet => Ok(None),
                            Committed::Contested => self.settled(workpack_id, listed, directory, key, report),
                        })
                        .map_err(|error| self.set_aside_if(&DAMAGED_GRANT, workpack_id, name, &bytes, error))
                })
                .and_then(|key| {
                    let Some(key) = key else { return Ok(false) };
                    if held.is_some() {
                        self.vault.delete(id)?;
                    }
                    self.vault.store(&key).map(|()| true)
                });
            match taken {
                Ok(took) => {
                    not_taken.remove(name);
                    stored |= took;
                }
                Err(error) => _ = not_taken.insert(name.clone(), error),
            }
        }
        Ok(stored)
    }

    /// Stores a batch, keyed by its Work Pack and each event's name, so nothing another Work
    /// Pack holds can keep an event out.
    fn receive(&self, workpack_id: WorkpackId, events: Vec<RecordedEvent>, report: &mut PullReport) {
        if events.is_empty() {
            return;
        }
        let names: Vec<EventId> = events.iter().map(|e| e.meta.event_id).collect();
        match self.service.receive(workpack_id, events) {
            Ok(received) => {
                self.unnoted().retain(|event_id, _| !received.stored.contains(event_id));
                report.stored.extend(received.stored);
                report.rejected.extend(received.rejected);
                report.pending.extend(received.waiting);
                report.removed.extend(received.removed);
                report.reports.merge(received.reports);
            }
            Err(error) => report.failed.extend(names.into_iter().map(|event_id| (event_id, error.clone()))),
        }
    }

    /// Fetches the section file of each applied version this PC does not hold for this Work
    /// Pack. The file is checked against its name, the hash in the signed event, before
    /// anything is decrypted.
    fn fetch_section_files(
        &self,
        workpack_id: WorkpackId,
        listed: &[ObjectName],
        versions: &[RecordedEvent],
        report: &mut PullReport,
    ) -> Result<(), AppError> {
        let listed: BTreeSet<&ObjectName> = listed.iter().collect();
        let mut missing = Vec::new();
        for event in versions {
            let EventBody::SectionVersionPublished(version) = &event.payload.body else { continue };
            if !self.files.holds(workpack_id, version.version_id)? {
                missing.push((event.meta.event_id, version));
            }
        }
        if missing.is_empty() {
            return Ok(());
        }
        let applied: BTreeSet<EventId> = self.service.view(workpack_id)?.applied().collect();
        for (event_id, version) in missing {
            if !applied.contains(&event_id) {
                continue;
            }
            let name = ObjectName::section_version(version.version_id);
            if !listed.contains(&name) {
                report.not_taken(name, SECTION_FILE_NOT_LISTED);
                continue;
            }
            let kept = self.transport.get(workpack_id, &name).and_then(|sealed| {
                let draft = object::open_object(&sealed, workpack_id, version.version_id, self.vault.as_ref())
                    .map_err(|error| self.set_aside_if(&DAMAGED_OBJECT, workpack_id, &name, &sealed, error))?;
                self.files.keep(workpack_id, version.version_id, &sealed, &draft)
            });
            match kept {
                Ok(()) => report.section_files.push(version.version_id),
                Err(error) => report.not_taken(name, error),
            }
        }
        Ok(())
    }
}

/// What a granted key must match before this PC keeps it.
enum Committed {
    /// Epoch 1: the commitment in the tender's creation, which this PC opens with the key.
    ByCreation,
    /// A later epoch: the commitment of the rotation the fold counts.
    To(KeyCommitment),
    /// No counted rotation names the epoch yet. The grant is checked and left in the folder.
    NotYet,
    /// Two standing rotations name the epoch. The grant is checked, and taken only once the
    /// events its key opens hold the take-over that cut the fork.
    Contested,
}

/// A key of a later epoch that a take-over holds in memory until the fold that includes the
/// take-over says whether its epoch's rotation commits to it, with the grant it came from.
struct Candidate {
    name: ObjectName,
    bytes: Vec<u8>,
    key: ContentKey,
}

/// ADR-0053: the epochs whose start `fold` leaves contested. `events` are the events folded.
///
/// Where the sequencer's chain forks, which branch a fold picks depends on the events a PC holds,
/// so two PCs can count two rotations for one epoch, and the device that forked its chain holds
/// the key of each. A rotation stands when the fold applies it. One written on a branch of such a
/// fork, by a device with the Authority's office, stands too when the fold refuses it as not from
/// the sequencer, or leaves it out because a rotation on the branch it picked removed its writer:
/// a fold that picks the other branch applies it. Two rotations that stand for one epoch contest
/// it, until a take-over cuts the fork. A rotation that waits, one the fold refuses for another
/// reason, and one from a PC that never held the Authority's office contest nothing.
fn contested_epochs(fold: &Fold, events: &[RecordedEvent]) -> BTreeSet<u32> {
    if fold.reports.anchor_forked.is_empty() {
        return BTreeSet::new();
    }
    let mut named_by: BTreeMap<EventId, Vec<EventId>> = BTreeMap::new();
    for event in events {
        for after in &event.payload.after {
            named_by.entry(*after).or_default().push(event.meta.event_id);
        }
    }
    let mut on_a_branch = BTreeSet::new();
    let mut open: Vec<EventId> = fold.reports.anchor_forked.values().flatten().copied().collect();
    while let Some(event_id) = open.pop() {
        if on_a_branch.insert(event_id) {
            open.extend(named_by.get(&event_id).into_iter().flatten());
        }
    }
    let mut standing: BTreeMap<u32, usize> = BTreeMap::new();
    for event in events {
        let EventBody::KeyEpochRotated(rotated) = &event.payload.body else { continue };
        let event_id = event.meta.event_id;
        let stands = match fold.verdict(event_id).map(|judged| &judged.verdict) {
            Some(Ok(())) => true,
            Some(Err(DomainError::NotSequencer)) => on_a_branch.contains(&event_id),
            Some(Err(_)) => false,
            None => {
                fold.removed.contains(&event_id)
                    && event.payload.office == Role::Authority
                    && on_a_branch.contains(&event_id)
            }
        };
        if stands {
            *standing.entry(rotated.new_epoch).or_default() += 1;
        }
    }
    standing.into_iter().filter(|(_, rotations)| *rotations > 1).map(|(epoch, _)| epoch).collect()
}

/// What the tender's creation, as the Work Pack stores it, says of a first key.
enum Creation {
    /// It opens with the key and commits to it.
    Commits,
    /// It opens with the key and commits to another.
    CommitsToAnotherKey,
    /// It does not open with the key.
    DoesNotOpen { writer: DeviceId },
    /// No listed event could be read as it.
    NotFound,
}

impl Creation {
    /// Whether a first key that `granted_by` granted is kept.
    fn keeps(self, granted_by: DeviceId) -> PortResult<()> {
        match self {
            Self::Commits => Ok(()),
            Self::CommitsToAnotherKey => Err(KEY_NOT_COMMITTED),
            Self::DoesNotOpen { writer } if writer == granted_by => Err(KEY_NOT_COMMITTED),
            Self::DoesNotOpen { .. } => Err(CREATION_DOES_NOT_OPEN),
            Self::NotFound => Err(NO_COMMITMENT_YET),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(millis: i64) -> UtcMillis {
        UtcMillis::new(millis).unwrap()
    }

    #[test]
    fn n_17_is_raised_only_after_more_than_one_hour_without_a_successful_round() {
        let last = at(1_795_262_190_981);
        assert!(!work_pack_unreachable(last, last));
        assert!(!work_pack_unreachable(last, at(last.get() + UNREACHABLE_AFTER_MS)));
        assert!(work_pack_unreachable(last, at(last.get() + UNREACHABLE_AFTER_MS + 1)));
        assert!(!work_pack_unreachable(last, at(last.get() - 5_000)), "a clock that went back is not an outage");
    }
}
