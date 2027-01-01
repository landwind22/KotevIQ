//! The Work Pack use cases: write a local event, take in synced events, rebuild read models.
//!
//! Every path ends in one `WorkPackStore::commit`, so the event, its outbox row, the read
//! models and the audit entry are written together or not at all. Retries are safe because
//! the store skips an `event_id` it already holds, and an event's name is the hash of its
//! content, so a name it holds is this very event.
//!
//! The read models come from the events that were read before the commit. So one path at a time goes from reading
//! them to the commit. Otherwise a sync that lands between the two would be missing from every screen until the next
//! write.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kotev_domain::DomainError;
use kotev_domain::audit::AuditEntry;
use kotev_domain::event::{
    DocumentAdded, Draft, EventBody, KeyEpochRotated, RecordedEvent, RequirementsExtracted, ShredConfirmed,
    ShredReason, TakeOver, TenderCreated, TenderShredRequested,
};
use kotev_domain::fold::{Fold, Rejection, Reports, Standing};
use kotev_domain::ids::{Attestation, DeviceId, EventId, KeyCommitment, WorkpackId};
use kotev_domain::org::{Actor, Role};
use kotev_domain::readiness::{ScoreChange, TenderReadiness, explain_change};
use kotev_domain::state::TenderState;
use kotev_domain::tender::NonEmptyText;
use kotev_domain::time::UtcMillis;
use thiserror::Error;

use crate::bus::{Bus, Notice};
use crate::ports::{
    Clock, Commit, Digest, EventNames, IdGenerator, LocalDocumentArtifacts, LocalPolicy, OwnHistory, PortError,
    PortErrorKind, ReadinessCalculator, TenderPages, WorkPackStore,
};

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

const WEEK_MS: i64 = 7 * DAY_MS;
const AHEAD_MS: i64 = 10 * 60 * 1000;

/// N-19: whether a clock offset from [`WorkPackService::clock_offset`] says a clock is wrong:
/// the others wrote more than ten minutes ahead of this PC's clock, or their events reached it
/// more than an hour after they were written.
pub const fn clock_looks_wrong(offset_ms: i64) -> bool {
    offset_ms < -60 * 60 * 1000 || offset_ms > AHEAD_MS
}

/// A clock offset two ways: as measured, and as judged, without the lag this PC's own absence
/// explains. The judged one decides whether N-19 is raised.
#[derive(Debug, Clone, Copy)]
struct Offset {
    measured: i64,
    judged: i64,
}

impl Offset {
    /// The median over the devices. For an even count it is the middle value nearer zero, and
    /// zero when the two lie on either side of it, so the alert needs more than half of the
    /// devices: one colleague who wrote offline and uploaded hours later is not this PC's clock.
    fn median(offsets: &[Offset]) -> Option<Self> {
        let middle = |way: fn(&Offset) -> i64| {
            let mut values: Vec<i64> = offsets.iter().map(way).collect();
            values.sort_unstable();
            let at = |k: usize| values.get(k).copied();
            match values.len() {
                0 => None,
                n if n % 2 == 1 => at(n / 2),
                n => at(n / 2 - 1).zip(at(n / 2)).map(|(low, high)| 0.clamp(low, high)),
            }
        };
        Some(Self { measured: middle(|o| o.measured)?, judged: middle(|o| o.judged)? })
    }

    /// The value to report once the judged offset is wrong: behind, as measured, which is at
    /// least as far behind; ahead, as judged, which absence never changes.
    const fn reported(self) -> i64 {
        if self.judged < 0 { self.measured } else { self.judged }
    }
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
    #[error("what this command was allowed for no longer holds")]
    NoLongerStands,
    #[error("an event this large could never be sent, and it would hold up every later one")]
    TooLargeToSend,
}

/// The most that one event may say. Sealed, it still fits the largest envelope.
pub const MAX_PAYLOAD_BYTES: usize = (6 * 1024 - 64) * 1024;

/// The PC asked for a take-over proposal did not see the lost PC listed before the loss, so
/// it first held everything after it, as the thief's events are: run the proposal on a team PC
/// that synced before the loss.
pub const NOT_SYNCED_BEFORE_THE_LOSS: PortError =
    PortError::new(PortErrorKind::NotFound, "this pc did not sync the work pack before the loss");

/// What a team PC that synced before the loss proposes for a take-over (UC-13), from its own
/// clock, which a thief cannot set. The person confirms it on the successor's PC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TakeOverProposal {
    pub keep: ProposedKeep,
    /// The lost PC.
    pub removed: BTreeSet<DeviceId>,
    /// Every PC but the successor's that this PC first saw listed at or after the loss, such as a
    /// puppet the thief listed. It may also be an honest PC listed between this PC's last sync
    /// before the loss and the loss, so the person removes only those nobody recognises.
    pub review: BTreeSet<DeviceId>,
}

/// The `keep` of a take-over proposal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProposedKeep {
    /// The lost PC's last event written before the loss that this PC first held before it.
    Event(EventId),
    /// This PC held none of the lost PC's events before the loss: keep nothing of its tenure.
    Nothing,
    /// This PC held nothing of the Work Pack before the loss, so it cannot tell the lost PC's
    /// events from what a thief back-dated. Ask a team PC that did.
    Unknown,
}

impl ProposedKeep {
    /// The take-over's `keep`, or `None` when this PC cannot propose one.
    pub const fn known(self) -> Option<Option<EventId>> {
        match self {
            Self::Event(event_id) => Some(Some(event_id)),
            Self::Nothing => Some(None),
            Self::Unknown => None,
        }
    }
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
    /// New events of a PC that a rotation or a take-over removed, waiting or not: a sign that a
    /// removed PC is still writing (N-17). They change nothing.
    pub removed: Vec<EventId>,
    /// What the fold reports that it did not before this batch: forks, contested statements,
    /// sequencer forks, changes of sequencer, cut spine events and invalid orders.
    pub reports: Reports,
}

#[derive(Clone)]
pub struct WorkPackService {
    deps: Deps,
    bus: Bus,
    writing: Arc<Mutex<()>>,
}

impl std::fmt::Debug for WorkPackService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkPackService").finish_non_exhaustive()
    }
}

/// What [`WorkPackService::take_over`] asks of the fold that includes the take-over.
type Sealable<'a> = &'a dyn Fn(&Fold) -> Result<(), AppError>;

/// What a command asks of the Work Pack while no other event can come in.
#[derive(Clone, Copy)]
enum Asks<'a> {
    Nothing,
    /// Of the state that the event is added to, at the time that the event carries.
    Stands(&'a dyn Fn(&TenderState, UtcMillis) -> bool),
    Sealable(Sealable<'a>),
}

/// What one commit adds to the store.
#[derive(Clone, Copy)]
struct Written<'a> {
    new_events: &'a [RecordedEvent],
    audit: &'a [AuditEntry],
    pages: Option<TenderPages<'a>>,
    /// Written on this PC, so it is uploaded.
    local: bool,
}

impl WorkPackService {
    pub fn new(deps: Deps, bus: Bus) -> Self {
        Self { deps, bus, writing: Arc::default() }
    }

    /// Hold it from reading the events of a Work Pack to committing what follows from them.
    fn one_writer(&self) -> MutexGuard<'_, ()> {
        // It guards no data, so a writer that panicked left nothing half done here.
        self.writing.lock().unwrap_or_else(PoisonError::into_inner)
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
        self.write(workpack_id, actor, body, None, None, Asks::Nothing)
    }

    /// As [`Self::execute`], but only when `stands` holds for the very state that the event is added to, at the time
    /// that the event carries. An event of another PC that a sync takes in meanwhile is in that state or comes after
    /// this one.
    pub fn execute_when(
        &self,
        workpack_id: WorkpackId,
        actor: &Actor,
        body: EventBody,
        stands: &dyn Fn(&TenderState, UtcMillis) -> bool,
    ) -> Result<EventId, AppError> {
        self.write(workpack_id, actor, body, None, None, Asks::Stands(stands))
    }

    /// Writes a rotation to the key the sync adapter made for its epoch (UC-13, UC-16). The event
    /// commits to that key, and a PC keeps the epoch's key only from a grant that matches it.
    pub fn rotate(
        &self,
        workpack_id: WorkpackId,
        actor: &Actor,
        rotation: KeyEpochRotated,
        key: KeyCommitment,
    ) -> Result<EventId, AppError> {
        self.write(workpack_id, actor, EventBody::KeyEpochRotated(rotation), None, Some(key), Asks::Nothing)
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
        self.write(workpack_id, actor, body, Some(attest), None, Asks::Nothing)
    }

    /// UC-13 (ADR-0053): writes a take-over as [`Self::execute_attested`] does, sealed under the key
    /// epoch of the state it leaves. Only the fold that includes the take-over knows that state:
    /// when `keep` sits on a branch of a forked spine that this PC's fold did not pick, the fold
    /// before the take-over gives the epoch before the fork. `sealable` sees the fold with the
    /// take-over before anything is stored, and refuses a take-over this PC has no key to seal.
    pub fn take_over(
        &self,
        workpack_id: WorkpackId,
        actor: &Actor,
        take_over: TakeOver,
        attest: &dyn Fn(EventId) -> Attestation,
        sealable: &dyn Fn(&Fold) -> Result<(), AppError>,
    ) -> Result<EventId, AppError> {
        self.write(workpack_id, actor, EventBody::TakeOver(take_over), Some(attest), None, Asks::Sealable(sealable))
    }

    fn write(
        &self,
        workpack_id: WorkpackId,
        actor: &Actor,
        body: EventBody,
        attest: Option<&dyn Fn(EventId) -> Attestation>,
        key: Option<KeyCommitment>,
        asks: Asks<'_>,
    ) -> Result<EventId, AppError> {
        if matches!(body, EventBody::TenderCreated(_)) {
            return Err(AppError::CreatesAWorkPack);
        }
        if let EventBody::SectionVersionPublished(version) = &body
            && !self.deps.policy.section_publishable(version.section_id)?
        {
            return Err(AppError::SectionPrivate);
        }
        let _writing = self.one_writer();
        if self.deps.store.shredded(workpack_id)?.is_some() {
            return Err(DomainError::Shredded.into());
        }
        let events = self.deps.store.events(workpack_id)?;
        let before = Fold::of(&events);
        let guarded_section = match &body {
            EventBody::ManifestPublished(manifest) => before
                .state
                .sections
                .values()
                .find(|s| s.versions.iter().any(|v| v.version_id == manifest.version_id))
                .map(|s| s.section_id),
            EventBody::MissingItemOpened(opened) if actor.role == kotev_domain::org::Role::DepartmentLead => {
                before.state.requirements.get(&opened.req_id).map(|r| r.section_id)
            }
            EventBody::MissingItemResolved(resolved) if actor.role == kotev_domain::org::Role::DepartmentLead => before
                .state
                .missing_items
                .get(&resolved.item_id)
                .and_then(|item| before.state.requirements.get(&item.req_id))
                .map(|r| r.section_id),
            _ => None,
        };
        if let Some(section_id) = guarded_section
            && !self.deps.policy.section_publishable(section_id)?
        {
            return Err(AppError::SectionPrivate);
        }
        let now = self.deps.clock.now();
        if let Asks::Stands(stands) = asks
            && !stands(&before.state, now)
        {
            return Err(AppError::NoLongerStands);
        }
        // A take-over from this PC itself re-anchors its chain past an own event nobody holds.
        let reanchor = attest.is_some() && matches!(&body, EventBody::TakeOver(t) if t.from == actor.device_id);
        self.own_history_holds(workpack_id, actor.device_id, &events, &before, reanchor)?;
        let mut draft = before.draft(workpack_id, actor, now, self.deps.ids.salt()?, body)?;
        draft.payload.key_commitment = key;
        let named = |draft: Draft| {
            let mut event = self.deps.names.name(draft);
            event.attestation = attest.map(|attest| attest(event.meta.event_id));
            event
        };
        let mut event = named(draft);
        if let Asks::Sealable(sealable) = asks {
            let mut after = Fold::of(events.iter().chain([&event]));
            let epoch = after.state.tender.as_ref().map_or(event.meta.key_epoch, |tender| tender.key_epoch);
            if epoch != event.meta.key_epoch {
                // An event's name covers its key epoch, so the take-over is named and attested again.
                let RecordedEvent { meta, payload, .. } = event;
                event = named(Draft { workpack_id, key_epoch: epoch, device_id: meta.device_id, payload });
                after = Fold::of(events.iter().chain([&event]));
            }
            if after.verdict(event.meta.event_id).is_none_or(|judged| judged.verdict.is_err()) {
                return Err(DomainError::NotSequencer.into());
            }
            sealable(&after)?;
        }
        let written = event.meta.event_id;
        self.commit_local(workpack_id, events, &before, vec![event], None)?;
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
        let body = EventBody::TakeOver(TakeOver { from: actor.device_id, keep, removed: BTreeSet::new() });
        self.write(workpack_id, actor, body, Some(attest), None, Asks::Nothing)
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
        let recorded = self.deps.own_history.last_listed(workpack_id)?;
        let newest = match recorded {
            Some(recorded) => self.newest_listed_after(workpack_id, me, recorded, listed)?,
            None => self.newest_listed(workpack_id, me, listed)?,
        };
        if let Some(newest) = newest.filter(|newest| Some(*newest) != recorded) {
            self.deps.own_history.record_listed(workpack_id, Some(newest))?;
        }
        self.deps.own_history.mark_pulled(workpack_id)?;
        Ok(())
    }

    /// The listed own event furthest along this PC's own chain after `recorded`, or `recorded`
    /// itself.
    fn newest_listed_after(
        &self,
        workpack_id: WorkpackId,
        me: DeviceId,
        recorded: EventId,
        listed: &BTreeSet<EventId>,
    ) -> Result<Option<EventId>, AppError> {
        let mut newest = listed.contains(&recorded).then_some((0, recorded));
        let mut next = vec![(0_usize, recorded)];
        while let Some((steps, at)) = next.pop() {
            for event in self.deps.store.next_own_events(workpack_id, at)? {
                if event.meta.device_id != me {
                    continue;
                }
                let found = (steps + 1, event.meta.event_id);
                if listed.contains(&found.1) {
                    newest = newest.max(Some(found));
                }
                next.push(found);
            }
        }
        Ok(newest.map(|(_, id)| id))
    }

    /// Without a record, the listed own event with the longest own chain: itself and every
    /// `own_prev` back to the first or to a name not held.
    fn newest_listed(
        &self,
        workpack_id: WorkpackId,
        me: DeviceId,
        listed: &BTreeSet<EventId>,
    ) -> Result<Option<EventId>, AppError> {
        let mine: BTreeMap<EventId, Option<EventId>> = self
            .deps
            .store
            .events_of_device(workpack_id, me)?
            .iter()
            .map(|e| (e.meta.event_id, e.payload.own_prev))
            .collect();
        let mut length: BTreeMap<EventId, usize> = BTreeMap::new();
        for &start in mine.keys() {
            let mut path = Vec::new();
            let mut at = Some(start);
            let mut below = 0;
            while let Some(id) = at {
                if let Some(&known) = length.get(&id) {
                    below = known;
                    break;
                }
                path.push(id);
                at = mine.get(&id).copied().flatten();
            }
            for id in path.into_iter().rev() {
                below += 1;
                length.insert(id, below);
            }
        }
        Ok(length
            .into_iter()
            .filter(|(id, _)| mine.contains_key(id) && listed.contains(id))
            .max_by_key(|&(id, n)| (n, id))
            .map(|(id, _)| id))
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

    /// The `keep` this PC proposes for a take-over from `lost` (UC-13), from its own clock: the
    /// lost PC's last event written before `lost_at`, the time the person gives for the loss, that
    /// this PC first held before it. A thief that sets the stolen PC's clock back writes events this
    /// PC first holds after the loss, so none of them is proposed. [`ProposedKeep::Unknown`] when
    /// this PC held nothing of the Work Pack before the loss.
    pub fn keep_held_before(
        &self,
        workpack_id: WorkpackId,
        lost: DeviceId,
        lost_at: UtcMillis,
    ) -> Result<ProposedKeep, AppError> {
        let held = self.deps.store.first_held(workpack_id)?;
        if !held.values().any(|at| *at < lost_at) {
            return Ok(ProposedKeep::Unknown);
        }
        let waiting = self.view(workpack_id)?.waiting;
        let before_the_loss = |e: &&RecordedEvent| {
            e.payload.written_at < lost_at
                && held.get(&e.meta.event_id).is_some_and(|at| *at < lost_at)
                && !waiting.contains(&e.meta.event_id)
        };
        Ok(self
            .deps
            .store
            .events_of_device(workpack_id, lost)?
            .iter()
            .filter(before_the_loss)
            .max_by_key(|e| (e.payload.written_at, e.meta.event_id))
            .map_or(ProposedKeep::Nothing, |e| ProposedKeep::Event(e.meta.event_id)))
    }

    /// The PC whose confirmation can make a retention shred final: the one that wrote the tender's
    /// creation. None when it held the sequencer role in any event this PC holds, because the fold
    /// then never counts its confirmation (ADR-0044) and only an attested request deletes the tender.
    pub fn retention_confirming_device(&self, workpack_id: WorkpackId) -> Result<Option<DeviceId>, AppError> {
        let events = self.deps.store.events(workpack_id)?;
        let creation = events.iter().find_map(|e| match &e.payload.body {
            EventBody::TenderCreated(created) => Some((e.meta.device_id, created.sequencer)),
            _ => None,
        });
        let Some((creator, first_sequencer)) = creation else { return Ok(None) };
        let became_sequencer = events.iter().any(|e| match &e.payload.body {
            EventBody::HandOver(hand_over) => hand_over.to == creator,
            EventBody::TakeOver(_) => e.meta.device_id == creator,
            _ => false,
        });
        Ok((creator != first_sequencer && !became_sequencer).then_some(creator))
    }

    /// Writes this PC's confirmation of the tender's retention shred request, when the software
    /// rule allows it (FR-23, C-15): this PC wrote the tender's creation, the only device whose
    /// confirmation the fold counts, the request is Final, another device and another key wrote
    /// it, and this PC's own clock is past retention counted from the moment this PC first held
    /// the close, and past the close's own retention date. So a sequencer whose clock was wrong
    /// at the close cannot shorten retention on this PC. Call it right after a pull. A
    /// confirmation this PC already wrote is returned, not written twice. Any other PC is
    /// refused `NotAllowed`.
    pub fn confirm_retention_shred(&self, workpack_id: WorkpackId, actor: &Actor) -> Result<EventId, AppError> {
        let is_request = |e: &RecordedEvent| {
            matches!(
                e.payload.body,
                EventBody::TenderShredRequested(TenderShredRequested { reason: ShredReason::RetentionReached })
            )
        };
        if !self.deps.store.events_of_type(workpack_id, "TenderShredRequested")?.iter().any(is_request) {
            return Err(DomainError::UnknownReference.into());
        }
        let events = self.deps.store.events(workpack_id)?;
        let created_here = |e: &RecordedEvent| {
            matches!(e.payload.body, EventBody::TenderCreated(_)) && e.meta.device_id == actor.device_id
        };
        if !events.iter().any(created_here) {
            return Err(DomainError::NotAllowed.into());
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

    /// N-19's measure over the Work Packs given, from the events of other PCs that this PC first
    /// held in the last day. Each event's offset is its `written_at` minus this PC's clock when
    /// it first held it. Late delivery only lowers an offset, so each PC counts by its highest.
    /// A lag that this PC's own absence explains is no evidence: an event written after the
    /// last time before its arrival that this PC took anything from another PC counts as on
    /// time, and one written before counts only by how much earlier.
    ///
    /// The measure is the median over those PCs, so one wrong clock among them cannot move it,
    /// and for an even count the middle value nearer zero, so neither can half of them.
    /// The sequencer's clock bounds every other event's time, so an Authority PC's own offset
    /// counts too, when it is more than a day behind or more than ten minutes ahead. An offset
    /// that is wrong and behind is returned as measured, lag from absence included. Otherwise
    /// the value returned discounts that lag. [`clock_looks_wrong`] on it says whether to raise
    /// N-19. `None` when no other PC wrote in the last day.
    pub fn clock_offset(&self, workpack_ids: &[WorkpackId], me: DeviceId) -> Result<Option<i64>, AppError> {
        let now = self.deps.clock.now().get();
        // A week back, for when this PC last took something before each arrival of the last day.
        let week_ago = UtcMillis::new(now.saturating_sub(WEEK_MS))?;
        let mut held = Vec::new();
        for &workpack_id in workpack_ids {
            held.extend(self.deps.store.held_since(workpack_id, week_ago)?);
        }
        held.retain(|(event, _)| event.meta.device_id != me);
        let arrivals: BTreeSet<i64> = held.iter().map(|(_, at)| at.get()).collect();
        let mut by_device: BTreeMap<DeviceId, (Offset, bool)> = BTreeMap::new();
        for (event, at) in &held {
            let (written, at) = (event.payload.written_at.get(), at.get());
            if now.saturating_sub(at) > DAY_MS {
                continue;
            }
            let measured = written.saturating_sub(at);
            let unexplained = match arrivals.range(..at).next_back() {
                Some(&before) if written < before => written.saturating_sub(before),
                _ => 0,
            };
            let offset = Offset { measured, judged: if measured > 0 { measured } else { unexplained } };
            let authority = event.payload.office == Role::Authority;
            let (best, is_authority) = by_device.entry(event.meta.device_id).or_insert((offset, authority));
            *best = Offset { measured: best.measured.max(offset.measured), judged: best.judged.max(offset.judged) };
            *is_authority |= authority;
        }
        let offsets: Vec<Offset> = by_device.values().map(|(offset, _)| *offset).collect();
        let Some(team) = Offset::median(&offsets) else { return Ok(None) };
        let authority_wrong = by_device
            .values()
            .filter(|(offset, authority)| *authority && !(-DAY_MS..=AHEAD_MS).contains(&offset.judged))
            .map(|(offset, _)| *offset)
            .min_by_key(|offset| offset.judged);
        Ok(Some(if clock_looks_wrong(team.judged) {
            team.reported()
        } else if let Some(authority) = authority_wrong {
            authority.reported()
        } else {
            team.judged
        }))
    }

    /// Writes the event that opens a new Work Pack, and returns the Work Pack's ID: the name
    /// of that event under [`WorkpackId::ZERO`]. The event commits to `key`, the tender's first
    /// key, so the Work Pack's ID depends on it. `before_commit` runs with that ID before anything
    /// is stored, so the key can exist before its creation event.
    pub fn create(
        &self,
        actor: &Actor,
        tender: TenderCreated,
        key: KeyCommitment,
        before_commit: impl FnOnce(WorkpackId) -> Result<(), AppError>,
    ) -> Result<WorkpackId, AppError> {
        let now = self.deps.clock.now();
        let mut draft = Fold::default().draft(
            WorkpackId::ZERO,
            actor,
            now,
            self.deps.ids.salt()?,
            EventBody::TenderCreated(tender),
        )?;
        draft.payload.key_commitment = Some(key);
        let event = self.deps.names.name_creation(draft);
        let workpack_id = event.meta.workpack_id;
        before_commit(workpack_id)?;
        self.commit_local(workpack_id, Vec::new(), &Fold::default(), vec![event], None)?;
        Ok(workpack_id)
    }

    /// Adds a tender document with its page texts and the requirements read from it, all or nothing. Its hash is
    /// known once it is added, so a document that was stored without them could never be added again.
    pub fn add_document(
        &self,
        workpack_id: WorkpackId,
        actor: &Actor,
        document: DocumentAdded,
        read: RequirementsExtracted,
        artifacts: &LocalDocumentArtifacts<'_>,
    ) -> Result<(), AppError> {
        let _writing = self.one_writer();
        if self.deps.store.shredded(workpack_id)?.is_some() {
            return Err(DomainError::Shredded.into());
        }
        let events = self.deps.store.events(workpack_id)?;
        let before = Fold::of(&events);
        self.own_history_holds(workpack_id, actor.device_id, &events, &before, false)?;
        let named = |fold: &Fold, body| -> Result<RecordedEvent, AppError> {
            let draft = fold.draft(workpack_id, actor, self.deps.clock.now(), self.deps.ids.salt()?, body)?;
            Ok(self.deps.names.name(draft))
        };
        let doc_sha256 = document.sha256.clone();
        let pages = TenderPages {
            doc_id: document.doc_id,
            pages: artifacts.pages,
            ocr_run: artifacts.ocr_run,
            reviews: artifacts.reviews,
            source_path: artifacts.source_path.map(|path| (path, &doc_sha256)),
        };
        let mut new_events = vec![named(&before, EventBody::DocumentAdded(document))?];
        if !read.requirements.is_empty() || !read.superseded.is_empty() {
            let with_document = Fold::of(events.iter().chain(&new_events));
            new_events.push(named(&with_document, EventBody::RequirementsExtracted(read))?);
        }
        self.commit_local(workpack_id, events, &before, new_events, Some(pages))
    }

    /// Commits events written on this PC after `events`, each with its audit entry.
    fn commit_local(
        &self,
        workpack_id: WorkpackId,
        mut events: Vec<RecordedEvent>,
        before: &Fold,
        new_events: Vec<RecordedEvent>,
        pages: Option<TenderPages<'_>>,
    ) -> Result<(), AppError> {
        let mut audit = Vec::with_capacity(new_events.len());
        for event in &new_events {
            let payload = serde_json::to_vec(&event.payload).map_err(|_| AppError::Encoding)?;
            if payload.len() > MAX_PAYLOAD_BYTES {
                return Err(AppError::TooLargeToSend);
            }
            audit.push(AuditEntry {
                ts: event.payload.written_at,
                actor_key_id: event.payload.author_key_id,
                event_type: NonEmptyText::new(event.payload.body.type_name())?,
                object_id: Some(event.meta.event_id.to_string()),
                payload_hash: self.deps.digest.sha256(&payload),
            });
        }
        if let Some(tender_pages) = pages
            && let Some(run) = tender_pages.ocr_run
            && let Some(first) = new_events.first()
        {
            let summary = serde_json::json!({
                "run_id": run.run_id.to_string(),
                "tender_id": workpack_id.to_string(),
                "doc_id": tender_pages.doc_id.to_string(),
                "doc_sha256": run.doc_sha256.as_str(),
                "engine": run.engine,
                "model_manifest_sha256": run.model_manifest_sha256.as_ref().map(kotev_domain::tender::Sha256Hex::as_str),
                "languages": run.languages,
                "pages_total": run.pages_total,
                "pages_ocr": run.pages_ocr,
                "mean_confidence": run.mean_confidence,
                "min_confidence": run.min_confidence,
            });
            audit.push(AuditEntry {
                ts: run.created_at,
                actor_key_id: first.payload.author_key_id,
                event_type: NonEmptyText::new("OcrRunCompleted")?,
                object_id: Some(tender_pages.doc_id.to_string()),
                payload_hash: self.deps.digest.sha256(summary.to_string().as_bytes()),
            });
        }
        let held = events.len();
        events.extend(new_events);
        let after = Fold::of(&events);
        let new_events = &events[held..];
        // The ceremony never writes a take-over that changes nothing on any PC.
        let changes_nothing = |event: &RecordedEvent| {
            matches!(event.payload.body, EventBody::TakeOver(_))
                && after.verdict(event.meta.event_id).is_none_or(|judged| judged.verdict.is_err())
        };
        if new_events.iter().any(changes_nothing) {
            return Err(DomainError::NotSequencer.into());
        }
        self.commit(workpack_id, before, &after, Written { new_events, audit: &audit, pages, local: true })
    }

    /// Takes in events the sync adapter has already verified and decrypted, and commits the
    /// fold of everything the Work Pack then holds. Receiving the same event twice changes
    /// nothing, except that a copy the recovery key attested counts over one without it,
    /// whichever came first. No event is held back for its clock: the fold bounds every time
    /// by the spine.
    ///
    /// A Work Pack this PC has shredded takes nothing.
    pub fn receive(&self, workpack_id: WorkpackId, incoming: Vec<RecordedEvent>) -> Result<ReceiveReport, AppError> {
        let _writing = self.one_writer();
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
        let written = Written { new_events: &events[first_new..], audit: &[], pages: None, local: false };
        self.commit(workpack_id, &before, &after, written)?;

        let stored: Vec<EventId> = events[first_new..].iter().map(|e| e.meta.event_id).collect();
        let is_new = |id: &EventId| stored.contains(id);
        let rejected: Vec<Rejection> = after.rejected().filter(|r| is_new(&r.event_id)).collect();
        if !rejected.is_empty() {
            let event_ids = rejected.iter().map(|r| r.event_id).collect();
            self.bus.publish(Notice::EventsRejected { workpack_id, event_ids });
        }
        // A removed device's event that waits is outside what its removal keeps, whatever it names.
        let waits_removed = events[first_new..].iter().filter(|e| {
            after.waiting.contains(&e.meta.event_id) && after.state.removed_devices.contains(&e.meta.device_id)
        });
        Ok(ReceiveReport {
            waiting: after.waiting.iter().copied().filter(is_new).collect(),
            removed: after
                .removed
                .iter()
                .copied()
                .filter(is_new)
                .chain(waits_removed.map(|e| e.meta.event_id))
                .collect(),
            reports: after.reports.new_since(&before.reports),
            stored,
            rejected,
        })
    }

    /// Rewrites the read models from the stored events alone. Any projection can be dropped
    /// and rebuilt this way, and the result must equal the live state.
    pub fn rebuild(&self, workpack_id: WorkpackId) -> Result<(), AppError> {
        let _writing = self.one_writer();
        let fold = self.view(workpack_id)?;
        let readiness = self.readiness_of(&fold);
        self.deps.store.commit(Commit {
            workpack_id,
            new_events: &[],
            upload: false,
            fold: &fold,
            readiness: &readiness,
            change: self.change_of_score(workpack_id, &fold, (&readiness, &fold))?,
            audit: &[],
            held_at: self.deps.clock.now(),
            pages: None,
        })?;
        Ok(())
    }

    /// What moved the score since the store last kept one. The state before this commit is read as of that day, so what
    /// ran out in the meantime shows beside what the team did. That state can be ahead of the saved score, because a commit
    /// that moves no figure saves none. What lies between the two is work of the team as well.
    fn change_of_score(
        &self,
        workpack_id: WorkpackId,
        before: &Fold,
        (readiness, after): (&TenderReadiness, &Fold),
    ) -> Result<Option<ScoreChange>, AppError> {
        let Some(saved) = self.deps.store.last_score(workpack_id)? else { return Ok(None) };
        let rule = before.state.rules.release;
        let then = self.deps.readiness.compute(&before.state, saved.at);
        let ahead = rule
            .deciding(&then.score)
            .basis_points()
            .map_or(0, |read_again| i32::from(read_again) - i32::from(rule.deciding_of(saved.all_bp, saved.others_bp)));
        let change = explain_change((&then, rule), (readiness, after.state.rules.release));
        Ok(change.map(|change| ScoreChange { work_bp: change.work_bp + ahead, ..change }))
    }

    fn readiness_of(&self, fold: &Fold) -> TenderReadiness {
        self.deps.readiness.compute(&fold.state, self.deps.clock.now())
    }

    fn commit(
        &self,
        workpack_id: WorkpackId,
        before: &Fold,
        after: &Fold,
        written: Written<'_>,
    ) -> Result<(), AppError> {
        let Written { new_events, audit, pages, local } = written;
        let was = self.readiness_of(before);
        let readiness = self.readiness_of(after);
        self.deps.store.commit(Commit {
            workpack_id,
            new_events,
            upload: local,
            fold: after,
            readiness: &readiness,
            change: self.change_of_score(workpack_id, before, (&readiness, after))?,
            audit,
            held_at: self.deps.clock.now(),
            pages,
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
