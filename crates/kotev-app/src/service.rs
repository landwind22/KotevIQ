//! The Work Pack use cases: write a local event, take in synced events, rebuild read models.
//!
//! Every path ends in one `WorkPackStore::commit`, so the event, its outbox row, the read
//! models and the audit entry are written together or not at all. Retries are safe because
//! the store skips an `event_id` it already holds, and an event's name is the hash of its
//! content, so a name it holds is this very event.

use std::collections::BTreeSet;
use std::sync::Arc;

use kotev_domain::DomainError;
use kotev_domain::audit::AuditEntry;
use kotev_domain::event::{EventBody, RecordedEvent, TenderCreated};
use kotev_domain::hlc::Hlc;
use kotev_domain::ids::{EventId, WorkpackId};
use kotev_domain::org::{Actor, Roster};
use kotev_domain::readiness::TenderReadiness;
use kotev_domain::state::{Authoring, Fold, Rejection};
use kotev_domain::tender::NonEmptyText;
use thiserror::Error;

use crate::bus::{Bus, Notice};
use crate::ports::{
    Clock, Commit, Digest, EventNames, IdGenerator, LocalPolicy, PortError, ReadinessCalculator, RosterSource,
    WorkPackStore,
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
    pub rosters: Arc<dyn RosterSource>,
    pub policy: Arc<dyn LocalPolicy>,
}

/// How far ahead of this PC's clock a synced event's clock value may be and still be stored.
pub const MAX_CLOCK_AHEAD_MS: i64 = 10 * 60 * 1000;

/// What happened to a batch of synced events.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReceiveReport {
    /// Events this PC had not seen before.
    pub stored: Vec<EventId>,
    pub rejected: Vec<Rejection>,
    pub pending: Vec<EventId>,
    /// Events not stored, because their clock value is more than [`MAX_CLOCK_AHEAD_MS`] ahead
    /// of this PC's clock. Offer them again later.
    pub held: Vec<EventId>,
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
        let roster = self.deps.rosters.roster(workpack_id)?;
        Ok(Fold::of(&roster, &self.deps.store.events(workpack_id)?))
    }

    /// Runs one local command: the domain allows or refuses the event, and an allowed event
    /// is committed with its outbox row, the read models and an audit entry. The actor must
    /// be on the roster as given, because every peer refuses an event whose author is not.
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
        let roster = self.roster_with(workpack_id, actor)?;
        let events = self.deps.store.events(workpack_id)?;
        let before = Fold::of(&roster, &events);
        let local_clock = events
            .iter()
            .filter(|e| e.meta.device_id == actor.device_id)
            .map(|e| e.payload.hlc)
            .max()
            .unwrap_or_default();
        let draft = before.author(&self.authoring(workpack_id, actor, local_clock)?, body)?;
        let event = self.deps.names.name(draft);
        self.commit_local(&roster, events, &before, event)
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
        let ctx = self.authoring(WorkpackId::ZERO, actor, Hlc::default())?;
        let draft = Fold::default().author(&ctx, EventBody::TenderCreated(tender))?;
        let event = self.deps.names.name_creation(draft);
        let workpack_id = event.meta.workpack_id;
        let roster = self.roster_with(workpack_id, actor)?;
        before_commit(workpack_id)?;
        self.commit_local(&roster, Vec::new(), &Fold::default(), event)?;
        Ok(workpack_id)
    }

    /// The roster of the Work Pack, which must list `actor` as given.
    fn roster_with(&self, workpack_id: WorkpackId, actor: &Actor) -> Result<Roster, AppError> {
        let roster = self.deps.rosters.roster(workpack_id)?;
        if roster.author(actor.key_id, actor.device_id) != Some(*actor) {
            return Err(DomainError::UnknownAuthor.into());
        }
        Ok(roster)
    }

    fn authoring<'a>(
        &self,
        workpack_id: WorkpackId,
        actor: &'a Actor,
        local_clock: Hlc,
    ) -> Result<Authoring<'a>, AppError> {
        Ok(Authoring { workpack_id, actor, now: self.deps.clock.now(), local_clock, salt: self.deps.ids.salt()? })
    }

    /// Commits one event written on this PC after `events`, with its audit entry.
    fn commit_local(
        &self,
        roster: &Roster,
        mut events: Vec<RecordedEvent>,
        before: &Fold,
        event: RecordedEvent,
    ) -> Result<EventId, AppError> {
        let (workpack_id, event_id) = (event.meta.workpack_id, event.meta.event_id);
        let payload = serde_json::to_vec(&event.payload).map_err(|_| AppError::Encoding)?;
        let audit = AuditEntry {
            ts: event.payload.created_at,
            actor_key_id: event.payload.author_key_id,
            event_type: NonEmptyText::new(event.payload.body.type_name())?,
            object_id: Some(event_id.to_string()),
            payload_hash: self.deps.digest.sha256(&payload),
        };
        events.push(event);
        let after = Fold::of(roster, &events);
        let new_events = &events[events.len() - 1..];
        self.commit(workpack_id, new_events, true, before, &after, &[audit])?;
        Ok(event_id)
    }

    /// Takes in events the sync adapter has already verified and decrypted.
    /// Receiving the same event twice changes nothing.
    ///
    /// An event whose clock value is more than [`MAX_CLOCK_AHEAD_MS`] ahead of this PC's
    /// clock is not stored. It is reported as held, and the next pull offers it again. Once
    /// stored, an applied event's clock value is one every later event must sort after, so
    /// one far in the future would drag the whole tender's clock there. This check reads the
    /// local clock, which is why it stands here at the boundary and not in the fold: the
    /// fold stays a pure function of the stored events. The cost is that a PC whose own
    /// clock runs far ahead has its events held by its peers until their clocks catch up.
    /// Alert N-19 warns that key holder about the clock.
    ///
    /// A Work Pack this PC has shredded takes nothing.
    pub fn receive(&self, workpack_id: WorkpackId, incoming: Vec<RecordedEvent>) -> Result<ReceiveReport, AppError> {
        if self.deps.store.shredded(workpack_id)?.is_some() {
            return Ok(ReceiveReport::default());
        }
        let roster = self.deps.rosters.roster(workpack_id)?;
        let mut events = self.deps.store.events(workpack_id)?;
        let mut known: BTreeSet<EventId> = events.iter().map(|e| e.meta.event_id).collect();
        let latest_clock = u64::try_from(self.deps.clock.now().get().saturating_add(MAX_CLOCK_AHEAD_MS)).unwrap_or(0);
        let (fresh, ahead): (Vec<RecordedEvent>, Vec<RecordedEvent>) = incoming
            .into_iter()
            .filter(|e| e.meta.workpack_id == workpack_id && known.insert(e.meta.event_id))
            .partition(|e| e.payload.hlc.wall_ms() <= latest_clock);
        let held: Vec<EventId> = ahead.iter().map(|e| e.meta.event_id).collect();
        if fresh.is_empty() {
            return Ok(ReceiveReport { held, ..ReceiveReport::default() });
        }
        let before = Fold::of(&roster, &events);
        let first_new = events.len();
        events.extend(fresh);
        let after = Fold::of(&roster, &events);
        self.commit(workpack_id, &events[first_new..], false, &before, &after, &[])?;

        let stored: Vec<EventId> = events[first_new..].iter().map(|e| e.meta.event_id).collect();
        let is_new = |id: &EventId| stored.contains(id);
        let rejected: Vec<Rejection> = after.rejected.iter().filter(|r| is_new(&r.event_id)).cloned().collect();
        if !rejected.is_empty() {
            let event_ids = rejected.iter().map(|r| r.event_id).collect();
            self.bus.publish(Notice::EventsRejected { workpack_id, event_ids });
        }
        Ok(ReceiveReport { pending: after.pending.iter().copied().filter(is_new).collect(), stored, rejected, held })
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
