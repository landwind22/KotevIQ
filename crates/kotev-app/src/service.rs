//! The Work Pack use cases: write a local event, take in synced events, rebuild read models.
//!
//! Every path ends in one `WorkPackStore::commit`, so the event, its outbox row, the read
//! models and the audit entry are written together or not at all. Retries are safe because
//! the store skips an `event_id` it already holds, and an event's name is the hash of its
//! content, so a name it holds is this very event.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use kotev_domain::DomainError;
use kotev_domain::audit::AuditEntry;
use kotev_domain::event::{
    EventBody, RecordedEvent, ShredConfirmed, ShredReason, TakeOver, TenderCreated, TenderShredRequested,
};
use kotev_domain::fold::{Fold, Rejection, Reports, Standing};
use kotev_domain::ids::{Attestation, DeviceId, EventId, WorkpackId};
use kotev_domain::org::Actor;
use kotev_domain::readiness::TenderReadiness;
use kotev_domain::tender::NonEmptyText;
use kotev_domain::time::UtcMillis;
use thiserror::Error;

use crate::bus::{Bus, Notice};
use crate::ports::{
    Clock, Commit, Digest, EventNames, IdGenerator, LocalPolicy, OwnHistory, PortError, ReadinessCalculator,
    WorkPackStore,
};

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// N-19: whether a clock offset from [`WorkPackService::clock_offset`] says this PC's clock is
/// wrong: the others wrote more than ten minutes ahead of it, or their events reached it more
/// than an hour after they were written.
pub const fn clock_looks_wrong(offset_ms: i64) -> bool {
    offset_ms < -60 * 60 * 1000 || offset_ms > 10 * 60 * 1000
}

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
    /// A restore from a backup, most likely: sync first to fetch it, or continue without it.
    #[error("this PC's store lacks the last of its own events the Work Pack showed")]
    OwnHistoryBehind,
    #[error("an event this PC wrote still waits for an event in its past")]
    OwnEventWaits,
    #[error("the sequencer writes only after a pull since the app started")]
    NotPulledSinceStart,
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
    pub own_history: Arc<dyn OwnHistory>,
}

/// What happened to a batch of synced events, in the fold of everything the Work Pack holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReceiveReport {
    /// Events this PC had not seen before, or had seen only without the recovery key's attestation.
    pub stored: Vec<EventId>,
    pub rejected: Vec<Rejection>,
    /// New events whose causal past this PC does not hold yet.
    pub waiting: Vec<EventId>,
    /// New events of a PC that a rotation or a take-over removed: a sign that a removed PC is
    /// still writing (N-17). They change nothing.
    pub removed: Vec<EventId>,
    /// What the fold reports that it did not before this batch: forks, contested statements,
    /// sequencer forks, changes of sequencer, cut spine events and invalid orders.
    pub reports: Reports,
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
    ///
    /// This PC's own history comes first: no event is written while the store lacks the last
    /// of this PC's own events a listing of the Work Pack showed, or while one of its own events
    /// waits, and the sequencer writes only after a pull since the app started. So a PC restored
    /// from a backup does not fork its own history.
    pub fn execute(&self, workpack_id: WorkpackId, actor: &Actor, body: EventBody) -> Result<EventId, AppError> {
        self.write(workpack_id, actor, body, None)
    }

    /// Runs one local command whose event counts only with the recovery key's attestation: a
    /// take-over (UC-13) or an early deletion (FR-88). `attest` is the recovery key, rebuilt
    /// from two shares for this ceremony, signing the event's name. The event is stored and
    /// later sealed with it. A take-over the fold would not accept is refused, not written.
    pub fn execute_attested(
        &self,
        workpack_id: WorkpackId,
        actor: &Actor,
        body: EventBody,
        attest: &dyn Fn(EventId) -> Attestation,
    ) -> Result<EventId, AppError> {
        self.write(workpack_id, actor, body, Some(attest))
    }

    fn write(
        &self,
        workpack_id: WorkpackId,
        actor: &Actor,
        body: EventBody,
        attest: Option<&dyn Fn(EventId) -> Attestation>,
    ) -> Result<EventId, AppError> {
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
        // A take-over from this PC itself re-anchors its chain past an own event nobody holds.
        let reanchor = attest.is_some() && matches!(&body, EventBody::TakeOver(t) if t.from == actor.device_id);
        self.own_history_holds(workpack_id, actor.device_id, &events, &before, reanchor)?;
        let draft = before.draft(workpack_id, actor, self.deps.clock.now(), self.deps.ids.salt()?, body)?;
        let mut event = self.deps.names.name(draft);
        event.attestation = attest.map(|attest| attest(event.meta.event_id));
        let written = self.commit_local(events, &before, event)?;
        if reanchor {
            self.deps.own_history.record_listed(workpack_id, None)?;
        }
        Ok(written)
    }

    /// F9: the sequencer, restored from a backup that lacks its last own event, which no PC and
    /// no folder holds any more, takes over from itself with the recovery key: the take-over
    /// keeps the spine tip this PC holds. A copy of the lost event that turns up later is
    /// removed and changes nothing, so the PC writes on without forking the spine.
    pub fn reanchor(
        &self,
        workpack_id: WorkpackId,
        actor: &Actor,
        attest: &dyn Fn(EventId) -> Attestation,
    ) -> Result<EventId, AppError> {
        let events = self.deps.store.events(workpack_id)?;
        let tip = Fold::of(&events).spine.last().copied();
        let keep =
            tip.filter(|tip| events.iter().any(|e| e.meta.event_id == *tip && e.meta.device_id == actor.device_id));
        let body = EventBody::TakeOver(TakeOver { from: actor.device_id, keep });
        self.write(workpack_id, actor, body, Some(attest))
    }

    /// The write guard of section 11: the store holds the last own event a listing showed, no
    /// own event waits, and the sequencer has pulled since the app started. A re-anchor goes on
    /// without the last listed own event: that is what it is for.
    fn own_history_holds(
        &self,
        workpack_id: WorkpackId,
        me: DeviceId,
        events: &[RecordedEvent],
        fold: &Fold,
        reanchor: bool,
    ) -> Result<(), AppError> {
        let history = &self.deps.own_history;
        if !reanchor
            && let Some(last) = history.last_listed(workpack_id)?
            && !events.iter().any(|e| e.meta.event_id == last)
        {
            return Err(AppError::OwnHistoryBehind);
        }
        if events.iter().any(|e| e.meta.device_id == me && fold.waiting.contains(&e.meta.event_id)) {
            return Err(AppError::OwnEventWaits);
        }
        if fold.sequencer == Some(me) && !history.pulled_since_start(workpack_id)? {
            return Err(AppError::NotPulledSinceStart);
        }
        Ok(())
    }

    /// Records what a pull's listing showed of this PC's own events: the last of them in its
    /// own chain, and that this PC has pulled the Work Pack since the app started. The record
    /// only moves forward along that chain, so a listing that lost an event changes nothing.
    pub fn listed(&self, workpack_id: WorkpackId, me: DeviceId, listed: &BTreeSet<EventId>) -> Result<(), AppError> {
        let events = self.deps.store.events(workpack_id)?;
        let mine: BTreeMap<EventId, Option<EventId>> =
            events.iter().filter(|e| e.meta.device_id == me).map(|e| (e.meta.event_id, e.payload.own_prev)).collect();
        let mine = &mine;
        let chain = move |mut at: Option<EventId>| {
            std::iter::from_fn(move || {
                let id = at?;
                at = mine.get(&id).copied().flatten();
                Some(id)
            })
        };
        let recorded = self.deps.own_history.last_listed(workpack_id)?;
        let newest = mine
            .keys()
            .filter(|id| listed.contains(id))
            .filter(|id| recorded.is_none_or(|recorded| chain(Some(**id)).any(|past| past == recorded)))
            .max_by_key(|id| (chain(Some(**id)).count(), **id));
        if let Some(newest) = newest.copied().filter(|newest| Some(*newest) != recorded) {
            self.deps.own_history.record_listed(workpack_id, Some(newest))?;
        }
        self.deps.own_history.mark_pulled(workpack_id)?;
        Ok(())
    }

    /// After a pull found neither the event nor any copy of it, the key holder of a PC that is
    /// not the sequencer may continue without the last own event a listing showed, once
    /// warned: the PC's next event forks its own history, and the fold reports it. The
    /// sequencer is refused: it re-anchors with the recovery key instead ([`Self::reanchor`]).
    pub fn continue_without_own_event(&self, workpack_id: WorkpackId, me: DeviceId) -> Result<(), AppError> {
        let fold = self.view(workpack_id)?;
        if fold.sequencer == Some(me) {
            return Err(DomainError::NotAllowed.into());
        }
        if !self.deps.own_history.pulled_since_start(workpack_id)? {
            return Err(AppError::NotPulledSinceStart);
        }
        self.deps.own_history.record_listed(workpack_id, None)?;
        Ok(())
    }

    /// The `keep` a successor's software proposes for taking over from `from` (section 11): the
    /// last event of `from` written before `lost_at`, the time the person gives for the loss.
    /// The person confirms it. `None` when `from` wrote nothing before then.
    pub fn proposed_keep(
        &self,
        workpack_id: WorkpackId,
        from: DeviceId,
        lost_at: UtcMillis,
    ) -> Result<Option<EventId>, AppError> {
        let fold = self.view(workpack_id)?;
        Ok(self
            .deps
            .store
            .events(workpack_id)?
            .iter()
            .filter(|e| {
                e.meta.device_id == from && e.payload.written_at < lost_at && !fold.waiting.contains(&e.meta.event_id)
            })
            .max_by_key(|e| (e.payload.written_at, e.meta.event_id))
            .map(|e| e.meta.event_id))
    }

    /// Writes this PC's confirmation of the tender's retention shred request, when the software
    /// rule allows it (FR-23, C-15): the request is Final, another device and another key wrote
    /// it, and this PC's own clock is past retention counted from the moment this PC first held
    /// the close, and past the close's own retention date. So a sequencer whose clock was wrong
    /// at the close cannot shorten retention on this PC. Call it right after a pull. A
    /// confirmation this PC already wrote is returned, not written twice.
    pub fn confirm_retention_shred(&self, workpack_id: WorkpackId, actor: &Actor) -> Result<EventId, AppError> {
        let is_request = |e: &RecordedEvent| {
            matches!(
                e.payload.body,
                EventBody::TenderShredRequested(TenderShredRequested { reason: ShredReason::RetentionReached })
            )
        };
        let events = self.deps.store.events(workpack_id)?;
        // Every sync asks this of every Work Pack, so one without a request is not folded.
        if !events.iter().any(is_request) {
            return Err(DomainError::UnknownReference.into());
        }
        let fold = Fold::of(&events);
        let applied: BTreeSet<EventId> = fold.applied().collect();
        let mut applied_events = events.iter().filter(|e| applied.contains(&e.meta.event_id));
        let is_final = |id| fold.verdict(id).is_some_and(|j| matches!(j.standing, Standing::Final { .. }));
        let request = applied_events
            .clone()
            .filter(|e| is_request(e) && is_final(e.meta.event_id))
            .min_by_key(|e| e.meta.event_id)
            .ok_or(DomainError::UnknownReference)?;
        let request_id = request.meta.event_id;
        let mine = events.iter().find(|e| {
            e.meta.device_id == actor.device_id
                && matches!(&e.payload.body, EventBody::ShredConfirmed(c) if c.request == request_id)
        });
        if let Some(confirmation) = mine {
            return Ok(confirmation.meta.event_id);
        }
        if request.meta.device_id == actor.device_id || request.payload.author_key_id == actor.key_id {
            return Err(DomainError::NotAllowed.into());
        }
        let (close, retention_days) = applied_events
            .find_map(|e| match e.payload.body {
                EventBody::OutcomeRecorded(outcome) => Some((e.meta.event_id, outcome.retention_days)),
                _ => None,
            })
            .ok_or(DomainError::WrongTenderState)?;
        // The close names its own retention, which a thief holding the sequencer can set to zero;
        // this PC never counts less than its own organisation policy says.
        let retention_days = retention_days.max(self.deps.policy.org_policy()?.retention_days_after_close);
        let now = self.deps.clock.now();
        let held_long_enough = self
            .deps
            .store
            .first_held(workpack_id)?
            .get(&close)
            .is_some_and(|first| now >= first.plus_days(retention_days));
        let past_retention =
            fold.state.tender.as_ref().and_then(|t| t.retention_until).is_some_and(|until| now >= until);
        if !(held_long_enough && past_retention) {
            return Err(DomainError::RetentionNotReached.into());
        }
        self.execute(workpack_id, actor, EventBody::ShredConfirmed(ShredConfirmed { request: request_id }))
    }

    /// N-19's measure, over the Work Packs given: for each other PC this PC first held an event
    /// of in the last day, its freshest arrival, the event's `written_at` minus this PC's clock
    /// when it first held it; then the median over those PCs. A PC that syncs late pulls it
    /// down a little, and one wrong clock among the others cannot move it far. `None` when no
    /// other PC wrote in the last day.
    pub fn clock_offset(&self, workpack_ids: &[WorkpackId], me: DeviceId) -> Result<Option<i64>, AppError> {
        let now = self.deps.clock.now().get();
        let mut freshest: BTreeMap<DeviceId, (i64, i64)> = BTreeMap::new();
        for &workpack_id in workpack_ids {
            let held = self.deps.store.first_held(workpack_id)?;
            for event in self.deps.store.events(workpack_id)? {
                let Some(at) = held.get(&event.meta.event_id).map(|at| at.get()) else { continue };
                if event.meta.device_id == me || now.saturating_sub(at) > DAY_MS {
                    continue;
                }
                let arrival = (at, event.payload.written_at.get().saturating_sub(at));
                let newest = freshest.entry(event.meta.device_id).or_insert(arrival);
                *newest = (*newest).max(arrival);
            }
        }
        let mut offsets: Vec<i64> = freshest.into_values().map(|(_, offset)| offset).collect();
        offsets.sort_unstable();
        let middle = |k: usize| offsets.get(k).copied();
        Ok(match offsets.len() {
            0 => None,
            n if n % 2 == 1 => middle(n / 2),
            n => middle(n / 2 - 1).zip(middle(n / 2)).map(|(low, high)| low + (high - low) / 2),
        })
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
        let take_over = matches!(event.payload.body, EventBody::TakeOver(_));
        events.push(event);
        let after = Fold::of(&events);
        // The ceremony never writes a take-over that changes nothing on any PC.
        if take_over && after.verdict(event_id).is_none_or(|j| j.verdict.is_err()) {
            return Err(DomainError::NotSequencer.into());
        }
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
        let mut attested: BTreeMap<EventId, bool> = events.iter().map(|e| (e.meta.event_id, e.attested())).collect();
        let fresh: Vec<RecordedEvent> = incoming
            .into_iter()
            .filter(|e| {
                if e.meta.workpack_id != workpack_id {
                    return false;
                }
                let held = attested.get(&e.meta.event_id).copied();
                attested.insert(e.meta.event_id, held.unwrap_or(false) || e.attested());
                held.is_none_or(|held| e.attested() && !held)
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
        Ok(ReceiveReport {
            waiting: after.waiting.iter().copied().filter(is_new).collect(),
            removed: after.removed.iter().copied().filter(is_new).collect(),
            reports: after.reports.new_since(&before.reports),
            stored,
            rejected,
        })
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
            held_at: self.deps.clock.now(),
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
            held_at: self.deps.clock.now(),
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
