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
//! from the bytes it kept, so whoever deletes from the Work Pack only delays the other PCs
//! until the next sync of any PC that holds the object.
//!
//! # The order things travel in
//!
//! No PC can open an event before it holds the key of the event's epoch, and no PC accepts a
//! key or an event from a device its directory does not list. So a push puts the directory
//! and the key grants before the event that needs them, and a pull takes directories first,
//! then grants, then events, then section files.

use std::collections::BTreeSet;
use std::sync::Arc;

use kotev_app::ports::{
    Envelopes, ObjectKind, ObjectName, PortError, PortErrorKind, PortResult, SectionFiles, Transport, WorkPackStore,
};
use kotev_app::{AppError, WorkPackService};
use kotev_crypto::content_key::ContentKeyId;
use kotev_crypto::directory::VerifiedDirectory;
use kotev_crypto::recovery::RecoveryKey;
use kotev_crypto::{ContentKey, DeviceIdentity, Entropy, KeyVault, envelope, grant, names, object, rotation};
use kotev_domain::DomainError;
use kotev_domain::event::{EventBody, RecordedEvent, ShredReason, TakeOver, TenderCreated, TenderShredRequested};
use kotev_domain::fold::{Fold, Rejection, Reports};
use kotev_domain::ids::{ContentHash, DeviceId, EventId, VersionId, WorkpackId};
use kotev_domain::org::Actor;
use kotev_domain::time::UtcMillis;

use crate::directory::OrgDirectory;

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
    /// The shell raises N-17 for these.
    pub refused: Vec<(ObjectName, PortError)>,
    /// Events that opened but could not be stored. They are fetched again on the next pull.
    pub failed: Vec<(EventId, AppError)>,
    /// Events and section files this PC held that the listing lacked, put back from its copies.
    pub put_back: Vec<ObjectName>,
    /// Stored events of a PC a rotation or a take-over removed: it is still writing (N-17).
    pub removed: Vec<EventId>,
    /// What the fold reports that it did not before this pull.
    pub reports: Reports,
}

impl PullReport {
    fn not_taken(&mut self, name: ObjectName, error: PortError) {
        let clears_later = matches!(error.kind, PortErrorKind::Unavailable | PortErrorKind::NotFound)
            || error == envelope::UNKNOWN_DEVICE
            || error == grant::UNKNOWN_GRANTER;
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
}

impl WorkPackSync {
    /// Opens a new Work Pack: writes the `TenderCreated` event, whose name is the new Work
    /// Pack's ID, and keeps the tender's first content key in the vault before that event is
    /// stored. Returns the Work Pack's ID.
    ///
    /// The next push grants the key to every active device and to the recovery slot before
    /// it uploads that event, so this works offline.
    pub fn open_work_pack(&self, actor: &Actor, tender: TenderCreated) -> Result<WorkpackId, AppError> {
        let mut kept = None;
        let opened = self.service.create(actor, tender, |workpack_id| {
            let key = ContentKey::first(workpack_id, self.entropy.as_ref())?;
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
    /// Run again after a crash, this reuses the key it had made. Run again after the event
    /// was written, it rotates once more, which is safe.
    pub fn rotate_key(
        &self,
        workpack_id: WorkpackId,
        actor: &Actor,
        removed: BTreeSet<DeviceId>,
    ) -> Result<EventId, AppError> {
        let fold = self.service.view(workpack_id)?;
        let epoch = fold.state.tender.as_ref().map(|tender| tender.key_epoch).ok_or(DomainError::NoTender)?;
        let current = self.vault.load(ContentKeyId { workpack_id, epoch })?.ok_or(envelope::UNKNOWN_EPOCH)?;
        let rotation = rotation::rotate(&current, &self.directory.current()?, removed, self.entropy.as_ref())?;
        self.execute_with_key(workpack_id, actor, &rotation.next_key, EventBody::KeyEpochRotated(rotation.event))
    }

    /// Keeps the key an event brings into use, then writes the event. If the event is
    /// refused the key is dropped again: a key left in an epoch the tender never entered
    /// would stand in the way of that epoch's real key.
    fn execute_with_key(
        &self,
        workpack_id: WorkpackId,
        actor: &Actor,
        key: &ContentKey,
        body: EventBody,
    ) -> Result<EventId, AppError> {
        // After a crash between the two steps the key is already here, and it is the one to use.
        let fresh = self.vault.load(key.id())?.is_none();
        if fresh {
            self.vault.store(key)?;
        }
        let written = self.service.execute(workpack_id, actor, body);
        if written.is_err() && fresh {
            self.vault.delete(key.id())?;
        }
        written
    }

    /// UC-13: this PC, the Authority key's new PC, takes over the tender's sequencer from
    /// `from`, the sequencer of this PC's view, with the recovery key rebuilt from two shares.
    /// `keep` is the lost PC's last event before the loss, the person having confirmed it from
    /// [`WorkPackService::proposed_keep`]: every batch up to it stays, and everything on the
    /// spine after it, with every PC that held the sequencer role after it, changes nothing on
    /// any PC. A take-over the fold would not accept is refused, not written. Rotate the key
    /// next, so the lost PC cannot read what the team writes from then on.
    pub fn take_over(
        &self,
        workpack_id: WorkpackId,
        actor: &Actor,
        from: DeviceId,
        keep: Option<EventId>,
        recovery: &RecoveryKey,
    ) -> Result<EventId, AppError> {
        let body = EventBody::TakeOver(TakeOver { from, keep });
        self.service.execute_attested(workpack_id, actor, body, &|name| recovery.attest(name))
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

    /// Finishes a shred this PC has applied and not yet carried out, because events of the
    /// tender were still waiting to be uploaded.
    fn purge_if_shredded(&self, workpack_id: WorkpackId) -> Result<Destroyed, AppError> {
        if self.store.shredded(workpack_id)?.is_some() {
            return Ok(Destroyed::Yes);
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
    /// listed and its key is not kept.
    pub fn recover_keys(
        &self,
        workpack_id: WorkpackId,
        recovery: &RecoveryKey,
        granted_under: &VerifiedDirectory,
    ) -> PortResult<Recovered> {
        let mut epochs: Vec<u32> = self
            .transport
            .list(workpack_id)?
            .iter()
            .filter_map(|name| match name.kind() {
                Some(ObjectKind::RecoveryGrant { epoch }) => Some(epoch),
                _ => None,
            })
            .collect();
        epochs.sort_unstable();
        let mut recovered = Recovered::default();
        for epoch in epochs {
            let name = ObjectName::recovery_grant(epoch);
            let kept = self
                .transport
                .get(workpack_id, &name)
                .and_then(|bytes| grant::accept_with_recovery(&bytes, &name, workpack_id, granted_under, recovery))
                .and_then(|(key, signed)| {
                    if grant::may_grant(granted_under, &signed) {
                        self.vault.store(&key)
                    } else {
                        Err(grant::GRANTER_NOT_ALLOWED)
                    }
                });
            match kept {
                Ok(()) => recovered.epochs.push(epoch),
                Err(error) => recovered.refused.push((name, error)),
            }
        }
        Ok(recovered)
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
    pub fn deliver_keys(&self, workpack_id: WorkpackId, latest_epoch: u32) -> PortResult<()> {
        let directory = self.directory.current()?;
        let me = self.identity.device_id();
        let listed: BTreeSet<ObjectName> = self.transport.list(workpack_id)?.into_iter().collect();
        self.publish_directory(workpack_id, &listed, &directory)?;
        let is_authority = directory.authority_device() == Some(me);
        let creation = self.creation_proof(workpack_id)?;
        for epoch in 1..=latest_epoch {
            let proof = creation.filter(|_| epoch == ContentKeyId::FIRST_EPOCH);
            if !is_authority && proof.is_none() {
                continue;
            }
            let Some(key) = self.vault.load(ContentKeyId { workpack_id, epoch })? else { continue };
            for grant in grant::issue_to_all(&key, &directory, &self.identity, proof, self.entropy.as_ref())? {
                self.put_once(workpack_id, &listed, &grant.name, &grant.bytes)?;
            }
        }
        Ok(())
    }

    /// The content hash of the Work Pack's creation event, when this PC wrote that event.
    fn creation_proof(&self, workpack_id: WorkpackId) -> PortResult<Option<ContentHash>> {
        let me = self.identity.device_id();
        let events = self.store.events(workpack_id)?;
        Ok(events.iter().find_map(|event| {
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
    /// always find the file and already holds the key.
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
            _ => {}
        }
        let key_id = ContentKeyId { workpack_id, epoch: event.meta.key_epoch };
        let key = self.vault.load(key_id)?.ok_or(envelope::UNKNOWN_EPOCH)?;
        let sealed = envelope::seal(event, &key, &self.identity, self.entropy.as_ref())?;
        let name = ObjectName::event(event.meta.event_id);
        let stored = match self.transport.put(workpack_id, &name, &sealed) {
            Err(error) if error.kind == PortErrorKind::Conflict => self.uploaded_before(event, &name)?,
            done => done.map(|()| sealed)?,
        };
        self.envelopes.keep_envelope(workpack_id, event.meta.event_id, &stored)
    }

    /// `envelope::seal` draws a fresh random nonce, so sealing the same event again gives
    /// other bytes. After a crash between `put` and `mark_uploaded`, the retry meets its own
    /// earlier upload as a conflict. That upload counts when it opens as this very event, and
    /// its bytes are the ones to keep.
    fn uploaded_before(&self, event: &RecordedEvent, name: &ObjectName) -> PortResult<Vec<u8>> {
        let stored = self.transport.get(event.meta.workpack_id, name)?;
        let directory = self.directory.current()?;
        match envelope::open(&stored, event.meta.workpack_id, event.meta.event_id, &directory, self.vault.as_ref()) {
            Ok(held) if held == *event => Ok(stored),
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
        let directory = self.take_directories(workpack_id, &listed, &mut report)?;
        self.take_key_grants(workpack_id, &listed, &directory, &mut report)?;

        let stored = self.store.events(workpack_id)?;
        let held: BTreeSet<EventId> = stored.iter().map(|e| e.meta.event_id).collect();
        let mut opened = Vec::new();
        for name in &listed {
            if let Some(ObjectKind::Event(event_id)) = name.kind()
                && !held.contains(&event_id)
            {
                let event = self.transport.get(workpack_id, name).and_then(|bytes| {
                    let event = envelope::open(&bytes, workpack_id, event_id, &directory, self.vault.as_ref())?;
                    self.envelopes.keep_envelope(workpack_id, event_id, &bytes)?;
                    Ok(event)
                });
                match event {
                    Ok(event) => opened.push(event),
                    Err(error) => report.not_taken(name.clone(), error),
                }
            }
        }
        // Every stored event opened under a key this PC holds, so this bounds the epochs in its vault.
        let latest_epoch = stored.iter().chain(&opened).map(|e| e.meta.key_epoch).max().unwrap_or(0).saturating_add(1);
        self.receive(workpack_id, opened, &mut report);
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

        let fold = self.service.view(workpack_id)?;
        let stored: BTreeSet<EventId> = report.stored.iter().copied().collect();
        report.rejected = fold.rejected().filter(|r| stored.contains(&r.event_id)).collect();
        report.pending = fold.waiting.iter().copied().filter(|id| stored.contains(id)).collect();

        if self.purge_if_shredded(workpack_id)? == Destroyed::NotShredded {
            self.fetch_section_files(workpack_id, &listed, &fold, &mut report)?;
            self.put_back(workpack_id, &listed, &mut report)?;
        }
        Ok(report)
    }

    /// Puts back every event and section file this PC holds that the listing lacks. An event
    /// goes back as the envelope this PC kept, the author's own bytes; one of this PC's own
    /// without a kept copy is sealed again. An event still in the outbox is the push's to send.
    fn put_back(
        &self,
        workpack_id: WorkpackId,
        listed: &[ObjectName],
        report: &mut PullReport,
    ) -> Result<(), AppError> {
        let listed: BTreeSet<&ObjectName> = listed.iter().collect();
        let queued: BTreeSet<EventId> = self.store.outbox(usize::MAX)?.iter().map(|e| e.meta.event_id).collect();
        for event in self.store.events(workpack_id)? {
            if queued.contains(&event.meta.event_id) {
                continue;
            }
            let name = ObjectName::event(event.meta.event_id);
            if !listed.contains(&name) {
                let put = match self.envelopes.envelope(workpack_id, event.meta.event_id)? {
                    Some(bytes) => Some(self.transport.put(workpack_id, &name, &bytes)),
                    None if event.meta.device_id == self.identity.device_id() => Some(self.upload(&event)),
                    None => None,
                };
                if let Some(put) = put {
                    report.put_back(name, put);
                }
            }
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
    fn take_directories(
        &self,
        workpack_id: WorkpackId,
        listed: &[ObjectName],
        report: &mut PullReport,
    ) -> Result<VerifiedDirectory, AppError> {
        let mut current = self.directory.current()?;
        let mut newer: Vec<u64> = listed
            .iter()
            .filter_map(|name| match name.kind() {
                Some(ObjectKind::Directory { serial }) if serial > current.serial() => Some(serial),
                _ => None,
            })
            .collect();
        newer.sort_unstable();
        for serial in newer {
            let name = ObjectName::directory(serial);
            match self.transport.get(workpack_id, &name).and_then(|bytes| self.directory.adopt(&bytes)) {
                Ok(adopted) => current = adopted,
                Err(error) => report.not_taken(name, error),
            }
        }
        let name = ObjectName::directory(current.serial());
        if !listed.contains(&name)
            && let Err(error) = self.publish_directory(workpack_id, &BTreeSet::new(), &current)
        {
            report.not_taken(name, error);
        }
        Ok(current)
    }

    /// Takes the content keys granted to this device before any event is opened, because no
    /// event of an epoch opens before its key is held. A key goes into the vault only when
    /// the device that granted it was allowed to grant that epoch.
    fn take_key_grants(
        &self,
        workpack_id: WorkpackId,
        listed: &[ObjectName],
        directory: &VerifiedDirectory,
        report: &mut PullReport,
    ) -> Result<(), AppError> {
        let me = self.identity.device_id();
        for name in listed {
            let Some(ObjectKind::KeyGrant { epoch, device_id }) = name.kind() else { continue };
            if device_id != me || self.vault.load(ContentKeyId { workpack_id, epoch })?.is_some() {
                continue;
            }
            let taken = self
                .transport
                .get(workpack_id, name)
                .and_then(|bytes| grant::accept(&bytes, name, workpack_id, directory, &self.identity))
                .and_then(|(key, signed)| {
                    if grant::may_grant(directory, &signed) {
                        self.vault.store(&key)
                    } else {
                        Err(grant::GRANTER_NOT_ALLOWED)
                    }
                });
            if let Err(error) = taken {
                report.not_taken(name.clone(), error);
            }
        }
        Ok(())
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
                report.stored.extend(received.stored);
                report.removed.extend(received.removed);
                report.reports = received.reports;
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
        fold: &Fold,
        report: &mut PullReport,
    ) -> Result<(), AppError> {
        let listed: BTreeSet<&ObjectName> = listed.iter().collect();
        let applied: BTreeSet<EventId> = fold.applied().collect();
        for event in self.store.events(workpack_id)? {
            let EventBody::SectionVersionPublished(version) = &event.payload.body else { continue };
            if !applied.contains(&event.meta.event_id) || self.files.holds(workpack_id, version.version_id)? {
                continue;
            }
            let name = ObjectName::section_version(version.version_id);
            if !listed.contains(&name) {
                report.not_taken(name, SECTION_FILE_NOT_LISTED);
                continue;
            }
            let kept = self.transport.get(workpack_id, &name).and_then(|sealed| {
                let draft = object::open_object(&sealed, workpack_id, version.version_id, self.vault.as_ref())?;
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
