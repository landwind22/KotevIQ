//! The Work Pack use cases: write a local event, take in synced events, rebuild read models.
//!
//! Every path ends in one `WorkPackStore::commit`, so the event, its outbox row, the read
//! models and the audit entry are written together or not at all. Retries are safe because
//! the store skips an `event_id` it already holds, and an event's name is the hash of its
//! content, so a name it holds is this very event.

use std::collections::BTreeMap;
use std::sync::Arc;

use kotev_domain::DomainError;
use kotev_domain::audit::AuditEntry;
use kotev_domain::event::{EventBody, RecordedEvent, TenderCreated};
use kotev_domain::fold::{Fold, Rejection};
use kotev_domain::ids::{EventId, WorkpackId};
use kotev_domain::org::Actor;
use kotev_domain::readiness::TenderReadiness;
use kotev_domain::tender::NonEmptyText;
use thiserror::Error;

use crate::bus::{Bus, Notice};
use crate::ports::{
    Clock, Commit, Digest, EventNames, IdGenerator, LocalPolicy, PortError, ReadinessCalculator, WorkPackStore,
};

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AppError {
    #[error(transparent)]
    Domain(#[from] DomainError),
    #[error(transparent)]
    Port(#[from] PortError),
    #[error("this section is marked private, so nothing is published from it (FR-86)")]
    SectionPrivate,
    #[error("an event could not be encoded")]
    Encoding,
    #[error("a creation event opens a Work Pack of its own; it is written with `create`")]
    CreatesAWorkPack,
}

/// The adapters a `WorkPackService` is wired to at the composition root.
#[derive(Clone)]
#[expect(missing_debug_implementations, reason = "every field is a trait object with nothing useful to print")]
pub struct Deps {
    pub store: Arc<dyn WorkPackStore>,
    pub clock: Arc<dyn Clock>,
    pub ids: Arc<dyn IdGenerator>,
    pub names: Arc<dyn EventNames>,
    pub digest: Arc<dyn Digest>,
    pub readiness: Arc<dyn ReadinessCalculator>,
    pub policy: Arc<dyn LocalPolicy>,
}

/// What happened to a batch of synced events, in the fold of everything the Work Pack holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReceiveReport {
    /// Events this PC had not seen before, or had seen only without the recovery key's attestation.
    pub stored: Vec<EventId>,
    pub rejected: Vec<Rejection>,
    /// New events whose causal past this PC does not hold yet.
    pub waiting: Vec<EventId>,
}

#[derive(Clone)]
pub struct WorkPackService {
    deps: Deps,
    bus: Bus,
}

impl std::fmt::Debug for WorkPackService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkPackService").finish_non_exhaustive()
    }
}

impl WorkPackService {
    pub fn new(deps: Deps, bus: Bus) -> Self {
        Self { deps, bus }
    }

    /// The current state of a Work Pack, for queries. A Work Pack this PC has shredded has
    /// no events left and folds to nothing. `shredded` tells the two apart.
    pub fn view(&self, workpack_id: WorkpackId) -> Result<Fold, AppError> {
        Ok(Fold::of(&self.deps.store.events(workpack_id)?))
    }

    /// Runs one local command: the domain allows or refuses the event, and an allowed event
    /// is committed with its outbox row, the read models and an audit entry. The actor must be
    /// this PC as the signed directory lists it, because every peer's `open` refuses any other.
    pub fn execute(&self, workpack_id: WorkpackId, actor: &Actor, body: EventBody) -> Result<EventId, AppError> {
        if matches!(body, EventBody::TenderCreated(_)) {
            return Err(AppError::CreatesAWorkPack);
        }
        if let EventBody::SectionVersionPublished(version) = &body
            && !self.deps.policy.section_publishable(version.section_id)?
        {
            return Err(AppError::SectionPrivate);
        }
        if self.deps.store.shredded(workpack_id)?.is_some() {
            return Err(DomainError::Shredded.into());
        }
        let events = self.deps.store.events(workpack_id)?;
        let before = Fold::of(&events);
        let draft = before.draft(workpack_id, actor, self.deps.clock.now(), self.deps.ids.salt()?, body)?;
        let event = self.deps.names.name(draft);
        self.commit_local(events, &before, event)
    }

    /// Writes the event that opens a new Work Pack, and returns the Work Pack's ID: the name
    /// of that event under [`WorkpackId::ZERO`]. `before_commit` runs with that ID before
    /// anything is stored, so the tender's first key can exist before its creation event.
    pub fn create(
        &self,
        actor: &Actor,
        tender: TenderCreated,
        before_commit: impl FnOnce(WorkpackId) -> Result<(), AppError>,
    ) -> Result<WorkpackId, AppError> {
        let now = self.deps.clock.now();
        let draft = Fold::default().draft(
            WorkpackId::ZERO,
            actor,
            now,
            self.deps.ids.salt()?,
            EventBody::TenderCreated(tender),
        )?;
        let event = self.deps.names.name_creation(draft);
        let workpack_id = event.meta.workpack_id;
        before_commit(workpack_id)?;
        self.commit_local(Vec::new(), &Fold::default(), event)?;
        Ok(workpack_id)
    }

    /// Commits one event written on this PC after `events`, with its audit entry.
    fn commit_local(
        &self,
        mut events: Vec<RecordedEvent>,
        before: &Fold,
        event: RecordedEvent,
    ) -> Result<EventId, AppError> {
        let (workpack_id, event_id) = (event.meta.workpack_id, event.meta.event_id);
        let payload = serde_json::to_vec(&event.payload).map_err(|_| AppError::Encoding)?;
        let audit = AuditEntry {
            ts: event.payload.written_at,
            actor_key_id: event.payload.author_key_id,
            event_type: NonEmptyText::new(event.payload.body.type_name())?,
            object_id: Some(event_id.to_string()),
            payload_hash: self.deps.digest.sha256(&payload),
        };
        events.push(event);
        let after = Fold::of(&events);
        let new_events = &events[events.len() - 1..];
        self.commit(workpack_id, new_events, true, before, &after, &[audit])?;
        Ok(event_id)
    }

    /// Takes in events the sync adapter has already verified and decrypted, and commits the
    /// fold of everything the Work Pack then holds. Receiving the same event twice changes
    /// nothing, except that a copy the recovery key attested counts over one without it,
    /// whichever came first. No event is held back for its clock: the fold bounds every time
    /// by the spine.
    ///
    /// A Work Pack this PC has shredded takes nothing.
    pub fn receive(&self, workpack_id: WorkpackId, incoming: Vec<RecordedEvent>) -> Result<ReceiveReport, AppError> {
        if self.deps.store.shredded(workpack_id)?.is_some() {
            return Ok(ReceiveReport::default());
        }
        let mut events = self.deps.store.events(workpack_id)?;
        let mut attested: BTreeMap<EventId, bool> = events.iter().map(|e| (e.meta.event_id, e.attested)).collect();
        let fresh: Vec<RecordedEvent> = incoming
            .into_iter()
            .filter(|e| {
                if e.meta.workpack_id != workpack_id {
                    return false;
                }
                let held = attested.get(&e.meta.event_id).copied();
                attested.insert(e.meta.event_id, held.unwrap_or(false) || e.attested);
                held.is_none_or(|held| e.attested && !held)
            })
            .collect();
        if fresh.is_empty() {
            return Ok(ReceiveReport::default());
        }
        let before = Fold::of(&events);
        let first_new = events.len();
        events.extend(fresh);
        let after = Fold::of(&events);
        self.commit(workpack_id, &events[first_new..], false, &before, &after, &[])?;

        let stored: Vec<EventId> = events[first_new..].iter().map(|e| e.meta.event_id).collect();
        let is_new = |id: &EventId| stored.contains(id);
        let rejected: Vec<Rejection> = after.rejected().filter(|r| is_new(&r.event_id)).collect();
        if !rejected.is_empty() {
            let event_ids = rejected.iter().map(|r| r.event_id).collect();
            self.bus.publish(Notice::EventsRejected { workpack_id, event_ids });
        }
        Ok(ReceiveReport { waiting: after.waiting.iter().copied().filter(is_new).collect(), stored, rejected })
    }

    /// Rewrites the read models from the stored events alone. Any projection can be dropped
    /// and rebuilt this way, and the result must equal the live state.
    pub fn rebuild(&self, workpack_id: WorkpackId) -> Result<(), AppError> {
        let fold = self.view(workpack_id)?;
        let readiness = self.readiness_of(&fold)?;
        self.deps.store.commit(Commit {
            workpack_id,
            new_events: &[],
            upload: false,
            fold: &fold,
            readiness: &readiness,
            audit: &[],
        })?;
        Ok(())
    }

    fn readiness_of(&self, fold: &Fold) -> Result<TenderReadiness, AppError> {
        let bands = self.deps.policy.org_policy()?.bands;
        Ok(self.deps.readiness.compute(&fold.state, bands, self.deps.clock.now()))
    }

    fn commit(
        &self,
        workpack_id: WorkpackId,
        new_events: &[RecordedEvent],
        local: bool,
        before: &Fold,
        after: &Fold,
        audit: &[AuditEntry],
    ) -> Result<(), AppError> {
        let was = self.readiness_of(before)?;
        let readiness = self.readiness_of(after)?;
        self.deps.store.commit(Commit {
            workpack_id,
            new_events,
            upload: local,
            fold: after,
            readiness: &readiness,
            audit,
        })?;

        let event_ids = new_events.iter().map(|e| e.meta.event_id).collect();
        self.bus.publish(Notice::EventsCommitted { workpack_id, event_ids, local });
        if (was.band, was.blocked) != (readiness.band, readiness.blocked) {
            self.bus.publish(Notice::ReadinessChanged {
                workpack_id,
                band: readiness.band,
                blocked: readiness.blocked,
            });
        }
        Ok(())
    }
}
