//! The fold: the state of one tender as a pure function of the set of events a PC holds.
//!
//! Every rule reads the set, never the order events arrived in, and each reads data that the
//! party it judges cannot steer, or its harm falls only on that party.
//!
//! 1. **Waiting.** An event waits while anything in its causal past (`after`, and theirs in
//!    turn) is missing. Nothing else waits.
//! 2. **The spine.** The creation event names the sequencer. The spine is the sequencer's own
//!    `own_prev` chain from the creation, then, after a hand-over or a take-over, the next
//!    sequencer's chain. A take-over is valid only when the recovery key attested it, `from` is
//!    the sequencer in its own past, in that tenure, `keep` is none, an event of `from` or a
//!    spine event there, and no removal it keeps removes its writer; it beats a hand-over, then
//!    the smaller name wins. A take-over a change the spine already accepted has in its past
//!    lost there, one whose kept chain removes its own writer does not count, and one cuts back
//!    only across take-overs it saw. A fork of the chain follows the branch that more distinct
//!    non-removed devices hold without the other, then the branch whose first event has the
//!    smaller name.
//! 3. **Removal.** A device leaves with the first rotation on the spine that names it, and
//!    keeps exactly the events in that rotation's past. A take-over within `from`'s tenure
//!    removes `from`, which keeps `keep` and the spine its tenure began on; one whose `keep` is
//!    an earlier spine event cuts the spine back to it, undoes the removals made after it, and
//!    removes every later sequencer, which keeps every batch up to `keep`. Every further device
//!    the take-over names leaves with the same cut and keeps the same. Its writer, if it is
//!    `from` or held the role after `keep`, re-anchors instead: it stays, and loses only its
//!    events outside what it keeps that are not built on the take-over. A removed event has no
//!    place in the order.
//! 4. **Batches.** A spine event closes every event in its past that no earlier spine event
//!    closed, in the order it lists when that list is a topological order of exactly that
//!    batch, else in a fallback order by name. The tail, which no spine event has closed, is
//!    provisional: in topological order, events more devices rely on first.
//! 5. **Verdicts.** [`TenderState::apply`] runs in that order. Authority acts count only on the
//!    spine. A spine event's time is its own clock; any other event's time is bounded below by
//!    the latest spine event in its own past, other than the creation, and above by the spine
//!    event that closes its batch. A rotation names an epoch above the tender's that no
//!    rotation in its own past named.
//! 6. **Shred.** A retention request is final once a confirmation names it that the device
//!    which wrote the tender's creation wrote after retention, not removed in its own past and
//!    never the sequencer on the request's spine. An attested early request is final on its
//!    own. Only this module makes a [`Shredded`].

use std::cell::{Cell, RefCell};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap};
use std::rc::Rc;

use crate::error::DomainError;
use crate::event::{
    Draft, EventBody, EventPayload, MAX_AFTER, RULES_VERSION, RecordedEvent, ShredReason, TakeOver,
    TenderShredRequested,
};
use crate::ids::{DeviceId, EventId, KeyCommitment, Salt, VersionId, WorkpackId};
use crate::org::{Actor, Role};
use crate::state::{Author, Place, TenderState};
use crate::tender::TenderStatus;
use crate::time::UtcMillis;

/// Whether a verdict can still change as more events arrive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// In the batch the named spine event closes.
    Final { batch: EventId },
    /// In the tail. Irreversible side effects wait for `Final`.
    Provisional,
}

/// What applying one event did, at the time the fold gave it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judged {
    pub event_id: EventId,
    pub verdict: Result<(), DomainError>,
    pub standing: Standing,
    pub at: UtcMillis,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejection {
    pub event_id: EventId,
    pub reason: DomainError,
}

/// Proof that the set of events held shreds the tender. Only the fold makes one, and more
/// events never take it away, so a store purges only on a set that every superset shreds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shredded {
    request: EventId,
    at: UtcMillis,
}

impl Shredded {
    /// The final request with the smallest name.
    pub const fn request(&self) -> EventId {
        self.request
    }

    /// That request's time in the fold of its own past.
    pub const fn at(&self) -> UtcMillis {
        self.at
    }
}

/// What the fold noticed. None of it changes a verdict.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reports {
    /// Devices with two branches of their own history, and the tip of each: a restore from a
    /// backup or a modified client. The device's owner is asked before anyone acts.
    pub forked: BTreeMap<DeviceId, BTreeSet<EventId>>,
    /// Two forked statements of one author both relied on in one batch.
    pub contested: BTreeMap<DeviceId, BTreeSet<EventId>>,
    /// Forks of the sequencer's chain: the event it forked after, and the branches.
    pub anchor_forked: BTreeMap<EventId, BTreeSet<EventId>>,
    /// Changes of sequencer that their own past accepts and the whole set does not, each with
    /// the concurrent changes that won.
    pub succession_conflict: BTreeMap<EventId, BTreeSet<EventId>>,
    /// Changes of sequencer the fold did not check for `succession_conflict`, because walking the
    /// past of each of thousands would cost every fold seconds. Attested take-overs are always
    /// checked. A non-empty set is itself a sign that a device floods hand-overs.
    pub succession_unchecked: BTreeSet<EventId>,
    /// Take-overs, each with the spine events of `from` it removes.
    pub spine_cut: BTreeMap<EventId, BTreeSet<EventId>>,
    /// Spine events whose `order` was not the batch they close in a topological order.
    pub order_invalid: BTreeSet<EventId>,
}

impl Reports {
    /// What these reports say that `before` did not: each entry that is new or changed.
    #[must_use]
    pub fn new_since(&self, before: &Self) -> Self {
        fn changed<K: Ord + Copy>(
            now: &BTreeMap<K, BTreeSet<EventId>>,
            before: &BTreeMap<K, BTreeSet<EventId>>,
        ) -> BTreeMap<K, BTreeSet<EventId>> {
            now.iter().filter(|(key, set)| before.get(key) != Some(set)).map(|(key, set)| (*key, set.clone())).collect()
        }
        Self {
            forked: changed(&self.forked, &before.forked),
            contested: changed(&self.contested, &before.contested),
            anchor_forked: changed(&self.anchor_forked, &before.anchor_forked),
            succession_conflict: changed(&self.succession_conflict, &before.succession_conflict),
            succession_unchecked: self.succession_unchecked.difference(&before.succession_unchecked).copied().collect(),
            spine_cut: changed(&self.spine_cut, &before.spine_cut),
            order_invalid: self.order_invalid.difference(&before.order_invalid).copied().collect(),
        }
    }

    /// Adds what `later` reports to these reports. An entry both hold takes `later`'s value.
    pub fn merge(&mut self, later: Self) {
        let Self {
            forked,
            contested,
            anchor_forked,
            succession_conflict,
            succession_unchecked,
            spine_cut,
            order_invalid,
        } = later;
        self.forked.extend(forked);
        self.contested.extend(contested);
        self.anchor_forked.extend(anchor_forked);
        self.succession_conflict.extend(succession_conflict);
        self.succession_unchecked.extend(succession_unchecked);
        self.spine_cut.extend(spine_cut);
        self.order_invalid.extend(order_invalid);
    }

    /// Whether there is nothing to report.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// The result of folding a Work Pack's events.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fold {
    pub state: TenderState,
    /// Every event that neither waits nor is removed, in apply order.
    pub judged: Vec<Judged>,
    pub waiting: BTreeSet<EventId>,
    /// Events of removed devices outside what their removal keeps. They change nothing.
    pub removed: BTreeSet<EventId>,
    /// Judged events no judged event names: what an honest draft names.
    pub heads: BTreeSet<EventId>,
    pub spine: Vec<EventId>,
    pub sequencer: Option<DeviceId>,
    pub shredded: Option<Shredded>,
    pub reports: Reports,
    /// Links followed while building this fold's graph and the folds of the shred requests that
    /// could be final: the cost that stays linear.
    pub link_visits: u64,
    /// Device, previous own event and links of every event that does not wait, for drafting.
    nodes: BTreeMap<EventId, Node>,
    /// The sequencer right after each spine event, for drafting a take-over that cuts back.
    holders: Vec<DeviceId>,
    /// The tender's key epoch right after each spine event's batch, for sealing a take-over.
    epochs: Vec<u32>,
    /// Every epoch named by a rotation held here, removed and refused ones included.
    named_epochs: BTreeSet<u32>,
    /// The key commitment of the creation, for epoch 1, and of each applied rotation, for its epoch.
    key_commitments: BTreeMap<u32, KeyCommitment>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Node {
    device: DeviceId,
    own_prev: Option<EventId>,
    links: Vec<EventId>,
    /// A change of sequencer the spine accepted.
    succession: bool,
}

impl Fold {
    /// Folds a set of events. The result does not depend on the order given, and a duplicate
    /// changes nothing.
    pub fn of<'a>(events: impl IntoIterator<Item = &'a RecordedEvent>) -> Self {
        let mut held: BTreeMap<EventId, (&RecordedEvent, bool)> = BTreeMap::new();
        for event in events {
            // One name is one content, so copies differ only in whether `open` saw the attestation.
            held.entry(event.meta.event_id).or_insert((event, false)).1 |= event.attested();
        }
        Graph::build(held.into_values().collect()).fold(true)
    }

    /// The tender as its last release left it. `events` are the ones of this fold. What came later, such as an addendum or
    /// a section that was reworked, is not in it. `None` before the first release.
    pub fn as_released(&self, events: &[RecordedEvent]) -> Option<TenderState> {
        let releases: BTreeSet<_> = events
            .iter()
            .filter(|event| matches!(event.payload.body, EventBody::ApprovalReleased(_)))
            .map(|event| event.meta.event_id)
            .collect();
        let last = self.judged.iter().rposition(|j| j.verdict.is_ok() && releases.contains(&j.event_id))?;
        // An event of a removed device changes nothing, but what others built on it waits without it.
        let until = self.closure(self.judged.iter().take(last + 1).map(|j| j.event_id));
        Some(Self::of(events.iter().filter(|event| until.contains(&event.meta.event_id))).state)
    }

    pub fn applied(&self) -> impl Iterator<Item = EventId> + '_ {
        self.judged.iter().filter(|j| j.verdict.is_ok()).map(|j| j.event_id)
    }

    /// The epoch the next rotation names: the first above the tender's that no rotation held
    /// names and `taken` does not hold.
    pub fn next_epoch(&self, taken: impl Fn(u32) -> bool) -> Option<u32> {
        let current = self.state.tender.as_ref()?.key_epoch;
        (current.checked_add(1)?..=u32::MAX).find(|e| !self.named_epochs.contains(e) && !taken(*e))
    }

    /// The key the event that started `epoch` commits to: the creation for epoch 1, the applied
    /// rotation that names it for a later one. `None` when no such event counts here.
    pub fn key_commitment(&self, epoch: u32) -> Option<KeyCommitment> {
        self.key_commitments.get(&epoch).copied()
    }

    /// The key epoch a take-over is sealed under: that of the state it leaves, since a rotation it
    /// cuts may have a key nobody but the thief holds, or none.
    pub fn take_over_epoch(&self, take_over: &TakeOver) -> u32 {
        let (stays, _, _) = self.cut_by(take_over.from, take_over.keep);
        self.epochs
            .get(stays.saturating_sub(1))
            .copied()
            .or_else(|| self.state.tender.as_ref().map(|t| t.key_epoch))
            .unwrap_or(1)
    }

    pub fn rejected(&self) -> impl Iterator<Item = Rejection> + '_ {
        self.judged
            .iter()
            .filter_map(|j| j.verdict.clone().err().map(|reason| Rejection { event_id: j.event_id, reason }))
    }

    pub fn verdict(&self, event_id: EventId) -> Option<&Judged> {
        self.judged.iter().find(|j| j.event_id == event_id)
    }

    /// Writes the next local event, or refuses it by the same rules that judge synced events.
    /// It names this device's last own event and the heads held, at most [`MAX_AFTER`], and,
    /// written by the sequencer or as a take-over, the batch it closes in the provisional
    /// order. The `EventNames` port then names it from its content.
    pub fn draft(
        &self,
        workpack_id: WorkpackId,
        actor: &Actor,
        now: UtcMillis,
        salt: Salt,
        body: EventBody,
    ) -> Result<Draft, DomainError> {
        let device_id = actor.device_id;
        if self.shredded.is_some() {
            return Err(DomainError::Shredded);
        }
        // A take-over can cut the removal, so the fold judges it.
        if self.state.removed_devices.contains(&device_id) && !matches!(body, EventBody::TakeOver(_)) {
            return Err(DomainError::NotAllowed);
        }
        let sequencer = self.sequencer == Some(device_id);
        let tips = self.tips(false);
        // The sequencer drafts after the spine tip, even when a restore forked its own history.
        let spine_tip =
            self.spine.last().copied().filter(|tip| self.nodes.get(tip).is_some_and(|n| n.device == device_id));
        // A removed device's take-over names its own last event, removed or not, so as not to fork.
        let own_tip = if self.state.removed_devices.contains(&device_id) { self.tips(true) } else { tips.clone() };
        let own_prev = spine_tip.filter(|_| sequencer).or_else(|| own_tip.get(&device_id).copied());
        let mut after: BTreeSet<EventId> = own_prev.into_iter().collect();
        // Every other device's newest event first, so no device's heads crowd out another's work.
        let others = tips.iter().filter(|(device, _)| **device != device_id).map(|(_, tip)| tip);
        for head in self.spine.last().into_iter().chain(others).chain(&self.heads) {
            if after.len() >= MAX_AFTER {
                break;
            }
            after.insert(*head);
        }
        let place = match &body {
            EventBody::TakeOver(_) => Place::Succession,
            EventBody::HandOver(_) if sequencer => Place::Succession,
            _ if sequencer => Place::Spine,
            _ => Place::Ordinary,
        };
        // These count only with the recovery key, so they are drafted for its ceremony.
        let attested = matches!(
            &body,
            EventBody::TakeOver(_)
                | EventBody::TenderShredRequested(TenderShredRequested { reason: ShredReason::ClientRequested })
        );
        self.state.check(workpack_id, &Author::new(actor, place, attested), now, &body)?;
        if let EventBody::KeyEpochRotated(rotation) = &body
            && self.named_epochs.contains(&rotation.new_epoch)
        {
            return Err(DomainError::WrongKeyEpoch);
        }
        let order = match &body {
            EventBody::TakeOver(take_over) => {
                let named = take_over.removed.iter().copied().filter(|d| *d != device_id).collect();
                self.batch_of(&after, Some((take_over.from, take_over.keep, named)))
            }
            _ if sequencer => self.batch_of(&after, None),
            _ => Vec::new(),
        };
        let key_epoch = match &body {
            EventBody::TakeOver(take_over) => self.take_over_epoch(take_over),
            _ => self.state.tender.as_ref().map_or(1, |t| t.key_epoch),
        };
        Ok(Draft {
            workpack_id,
            key_epoch,
            device_id,
            payload: EventPayload {
                rules: RULES_VERSION,
                salt,
                author_key_id: actor.key_id,
                office: actor.role,
                own_prev,
                after,
                written_at: now,
                order,
                key_commitment: None,
                body,
            },
        })
    }

    /// Every device that ever held the sequencer role, on the branch that this fold picked.
    pub fn had_charge(&self) -> BTreeSet<DeviceId> {
        self.holders.iter().copied().collect()
    }

    /// Each device's last own event that does not wait, and is not removed unless `with_removed`: of its own tips,
    /// the latest in time, then the larger name.
    fn tips(&self, with_removed: bool) -> BTreeMap<DeviceId, EventId> {
        let at: HashMap<EventId, UtcMillis> = self.judged.iter().map(|j| (j.event_id, j.at)).collect();
        let kept = || self.nodes.iter().filter(|(id, _)| with_removed || !self.removed.contains(id));
        let named: BTreeSet<EventId> = kept().filter_map(|(_, n)| n.own_prev).collect();
        let mut tips: BTreeMap<DeviceId, (Option<UtcMillis>, EventId)> = BTreeMap::new();
        for (id, node) in kept().filter(|(id, _)| !named.contains(id)) {
            let newest = tips.entry(node.device).or_insert((at.get(id).copied(), *id));
            *newest = (*newest).max((at.get(id).copied(), *id));
        }
        tips.into_iter().map(|(device, (_, tip))| (device, tip)).collect()
    }

    /// The events a new spine event naming `after` closes, in the provisional order. For a
    /// take-over, the events of the sequencers and the further devices it removes leave first,
    /// outside what they keep, and the batches of the spine events it cuts open again.
    // shortcut: a device that a cut rotation removed comes back with the take-over, but its events
    // after the rotation are not in this order, so the fold reports `order_invalid` and orders the
    // batch by its fallback; list them too if a thief rotating out a member who writes on happens.
    fn batch_of(
        &self,
        after: &BTreeSet<EventId>,
        take_over: Option<(DeviceId, Option<EventId>, BTreeSet<DeviceId>)>,
    ) -> Vec<EventId> {
        let past = self.closure(after.iter().copied());
        let Some((from, keep, named)) = take_over else {
            return self
                .judged
                .iter()
                .filter(|j| j.standing == Standing::Provisional && past.contains(&j.event_id))
                .map(|j| j.event_id)
                .collect();
        };
        let (stays, kept, mut leaving) = self.cut_by(from, keep);
        leaving.extend(named);
        let leaves =
            |id: &EventId| self.nodes.get(id).is_some_and(|n| leaving.contains(&n.device)) && !kept.contains(id);
        let closed: BTreeSet<EventId> = self.spine.iter().take(stays).copied().collect();
        self.judged
            .iter()
            .filter(|j| past.contains(&j.event_id) && !leaves(&j.event_id))
            .filter(|j| !matches!(j.standing, Standing::Final { batch } if closed.contains(&batch)))
            .map(|j| j.event_id)
            .collect()
    }

    /// What a take-over from `from` keeping `keep` leaves of this spine: how many spine events
    /// stay, what the sequencers it removes keep, and those sequencers. `keep` before `from`'s
    /// tenure cuts back to it, and every later sequencer leaves; else `from` leaves, keeping its
    /// tenure's start and `keep`.
    fn cut_by(&self, from: DeviceId, keep: Option<EventId>) -> (usize, BTreeSet<EventId>, BTreeSet<DeviceId>) {
        let start = self.tenure_start(from);
        let start_at = self.spine.iter().position(|id| Some(*id) == start).unwrap_or(0);
        if let Some(p) = keep.and_then(|k| self.spine[..start_at].iter().position(|id| *id == k)) {
            let kept = self.closure(self.spine[..=p].iter().copied());
            return (p + 1, kept, self.holders[p..].iter().copied().chain([from]).collect());
        }
        let kept = self.closure(keep.into_iter().chain(start));
        let stays = self
            .spine
            .iter()
            .position(|id| self.nodes.get(id).is_some_and(|n| n.device == from) && !kept.contains(id))
            .unwrap_or(self.spine.len());
        (stays, kept, BTreeSet::from([from]))
    }

    /// The spine event that began `from`'s tenure as the sequencer: its own accepted take-over,
    /// or the last spine event before its own chain (a hand-over, or the creation).
    fn tenure_start(&self, from: DeviceId) -> Option<EventId> {
        let mut start = None;
        for id in self.spine.iter().rev() {
            let node = self.nodes.get(id);
            start = Some(*id);
            if node.is_none_or(|n| n.device != from || n.succession) {
                break;
            }
        }
        start
    }

    /// These events and everything in their past.
    fn closure(&self, from: impl IntoIterator<Item = EventId>) -> BTreeSet<EventId> {
        let mut seen = BTreeSet::new();
        let mut open: Vec<EventId> = from.into_iter().collect();
        while let Some(id) = open.pop() {
            if seen.insert(id)
                && let Some(node) = self.nodes.get(&id)
            {
                open.extend(&node.links);
            }
        }
        seen
    }
}

/// The strict causal past of each event a rule reads it of: a spine candidate (an Authority
/// act), a confirmation, a creation, a change that the trace keeps with what its author had read,
/// and an event a take-over keeps. Any other past is dropped once its last child has its own, so
/// memory grows with those events, not with every event.
fn causal_pasts(
    events: &[&RecordedEvent],
    index: &BTreeMap<EventId, usize>,
    parents: &[Vec<usize>],
    children: &[Vec<usize>],
    waiting: &[bool],
    topo: &[usize],
) -> Vec<Bits> {
    let n = events.len();
    let mut reads_past: Vec<bool> = events
        .iter()
        .map(|e| {
            e.payload.office == Role::Authority
                || matches!(
                    e.payload.body,
                    EventBody::ShredConfirmed(_)
                        | EventBody::TenderCreated(_)
                        | EventBody::GateRuled(_)
                        | EventBody::CountingRuled(_)
                        | EventBody::RequirementReassigned(_)
                )
        })
        .collect();
    for event in events {
        if let EventBody::TakeOver(take_over) = &event.payload.body
            && let Some(&k) = take_over.keep.as_ref().and_then(|keep| index.get(keep))
        {
            reads_past[k] = true;
        }
    }
    let mut unbuilt: Vec<usize> = children.iter().map(|c| c.iter().filter(|&&c| !waiting[c]).count()).collect();
    let mut past = vec![Bits::new(0); n];
    for &i in topo {
        let mut mine = Bits::new(n);
        for &p in &parents[i] {
            mine.union(&past[p]);
            mine.set(p);
            unbuilt[p] -= 1;
            if unbuilt[p] == 0 && !reads_past[p] {
                past[p] = Bits::new(0);
            }
        }
        if unbuilt[i] > 0 || reads_past[i] {
            past[i] = mine;
        }
    }
    past
}

/// Each device whose events are all Authority acts, as `own_prev` chains: a chain runs from a
/// root, or from an event whose previous one has another next event, down each first next event.
/// Every event is on one chain, so a fork or a second root only adds a chain.
fn own_chains(
    events: &[&RecordedEvent],
    by_device: &BTreeMap<DeviceId, Vec<usize>>,
    own: &[Option<usize>],
    own_children: &[Vec<usize>],
) -> BTreeMap<DeviceId, Vec<Vec<usize>>> {
    let mut chains = BTreeMap::new();
    for (device, mine) in by_device {
        if mine.iter().any(|&i| events[i].payload.office != Role::Authority) {
            continue;
        }
        let heads = mine.iter().copied().filter(|&i| own[i].is_none_or(|p| own_children[p].first() != Some(&i)));
        let split = heads
            .map(|head| std::iter::successors(Some(head), |&i| own_children[i].first().copied()).collect())
            .collect();
        chains.insert(*device, split);
    }
    chains
}

/// A set of event indices, one bit each.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Bits(Vec<u64>);

impl Bits {
    fn new(len: usize) -> Self {
        Self(vec![0; len.div_ceil(64)])
    }

    fn has(&self, i: usize) -> bool {
        self.0.get(i / 64).is_some_and(|word| (word >> (i % 64)) & 1 == 1)
    }

    fn set(&mut self, i: usize) {
        if let Some(word) = self.0.get_mut(i / 64) {
            *word |= 1 << (i % 64);
        }
    }

    fn union(&mut self, other: &Self) {
        self.0.iter_mut().zip(&other.0).for_each(|(a, b)| *a |= b);
    }

    fn subtract(&mut self, other: &Self) {
        self.0.iter_mut().zip(&other.0).for_each(|(a, b)| *a &= !b);
    }

    fn ones(&self) -> impl Iterator<Item = usize> + '_ {
        self.0.iter().enumerate().flat_map(|(w, &word)| {
            std::iter::successors((word != 0).then_some(word), |&rest| Some(rest & (rest - 1)).filter(|&r| r != 0))
                .map(move |rest| w * 64 + rest.trailing_zeros() as usize)
        })
    }
}

/// Which events a walk of the spine may read: all that do not wait, or one event's past.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Scope {
    All,
    Before(usize),
    Upto(usize),
}

/// Which branches of a fork of the spine an event has in its past.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Branches {
    None,
    Only(usize),
    Several,
}

/// What a removed device keeps: these events and their pasts.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Kept {
    /// A rotation's past, without the rotation.
    PastOf(usize),
    /// After a take-over within `from`'s tenure: the spine event that began the tenure, and `keep`.
    Upto(usize, Option<usize>),
    /// After a take-over that cut the spine back to an earlier tenure: every batch up to `keep`.
    Batches(Rc<Bits>),
}

/// How an accepted take-over changes the spine.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Cut {
    /// `keep` is none or within `from`'s tenure: `from` keeps this, or re-anchors when it wrote the take-over.
    Tenure(Kept),
    /// `keep` is the spine event at this position, before `from`'s tenure: everything after it
    /// goes, and every later sequencer but the take-over's writer is removed.
    Back(usize),
}

/// The classes of change of sequencer the succession report checks, in the order it checks them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Check {
    /// Take-overs the recovery key attested.
    AttestedTakeOver,
    /// Changes by a device the spine did not remove.
    NotRemoved,
    /// Changes by a removed device.
    Removed,
}

/// A removal or an accepted change, logged so a take-over that cuts back can undo the later ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Change {
    Rotated(DeviceId),
    /// A take-over removed a device that held the sequencer role.
    Ousted(DeviceId),
    Accepted(usize),
}

/// How far the walk's logs were when a spine event was pushed, before its own effects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Mark {
    log: usize,
    anchors: usize,
    forks: usize,
    cuts: usize,
}

/// The spine of one scope, and what it removed.
#[derive(Debug, Clone, Default)]
struct Walk {
    spine: Vec<usize>,
    /// The sequencer right after each spine event.
    holders: Vec<DeviceId>,
    marks: Vec<Mark>,
    log: Vec<Change>,
    /// The position of the spine event that began the current tenure.
    start: usize,
    sequencer: Option<DeviceId>,
    /// Each removed device, with the events it keeps. Its other events are removed.
    kept: BTreeMap<DeviceId, Kept>,
    /// What the sequencer keeps while the walk follows its chain up to a take-over.
    pending: Option<(DeviceId, Kept)>,
    /// Sequencers that took over from themselves: each keeps this, the take-over and every event
    /// with the take-over in its past.
    anchors: Vec<(DeviceId, Kept, usize)>,
    forks: Vec<(usize, Vec<usize>)>,
    /// Hand-overs and take-overs the spine accepted.
    accepted: BTreeSet<usize>,
    cuts: Vec<(usize, Vec<usize>)>,
}

impl Walk {
    fn now(&self) -> Mark {
        Mark { log: self.log.len(), anchors: self.anchors.len(), forks: self.forks.len(), cuts: self.cuts.len() }
    }

    fn push(&mut self, i: usize, holder: DeviceId) {
        self.marks.push(self.now());
        self.spine.push(i);
        self.holders.push(holder);
    }

    /// The logs right after the spine event at `p` and its own effects.
    fn after(&self, p: usize) -> Mark {
        self.marks.get(p + 1).copied().unwrap_or_else(|| self.now())
    }

    /// Removes a device that is not removed yet.
    fn remove(&mut self, device: DeviceId, kept: Kept, change: fn(DeviceId) -> Change) {
        if let std::collections::btree_map::Entry::Vacant(slot) = self.kept.entry(device) {
            slot.insert(kept);
            self.log.push(change(device));
        }
    }

    fn accept(&mut self, i: usize) {
        if self.accepted.insert(i) {
            self.log.push(Change::Accepted(i));
        }
    }

    fn removed_before(&self, device: DeviceId, mark: Mark) -> bool {
        self.log[..mark.log].iter().any(|c| matches!(c, Change::Rotated(d) | Change::Ousted(d) if *d == device))
    }

    /// Whether the walk had removed `device` by the end of the spine event at `p`.
    fn removed_by(&self, device: DeviceId, p: usize) -> bool {
        self.removed_before(device, self.after(p))
    }

    /// Every device that held the sequencer role after the spine event at `p`: `cur`, each
    /// holder on the spine since, and each one a take-over removed since.
    fn holders_since(&self, p: usize, cur: DeviceId) -> BTreeSet<DeviceId> {
        let ousted = self.log[self.after(p).log..].iter().filter_map(|c| match c {
            Change::Ousted(d) => Some(*d),
            _ => None,
        });
        self.holders[p..].iter().copied().chain([cur]).chain(ousted).collect()
    }

    /// Goes back to right after the spine event at `p`, undoing every later effect.
    fn rewind(&mut self, p: usize) {
        let mark = self.after(p);
        let undone: Vec<Change> = self.log.drain(mark.log..).collect();
        for change in undone {
            match change {
                Change::Rotated(d) | Change::Ousted(d) => {
                    self.kept.remove(&d);
                }
                Change::Accepted(i) => {
                    self.accepted.remove(&i);
                }
            }
        }
        self.anchors.truncate(mark.anchors);
        self.forks.truncate(mark.forks);
        self.cuts.truncate(mark.cuts);
        self.spine.truncate(p + 1);
        self.holders.truncate(p + 1);
        self.marks.truncate(p + 1);
    }
}

/// The state so far, the event that brought each draft into it, and every event that says each entry of `lead_claims`.
#[derive(Default)]
struct Told {
    state: TenderState,
    drafts: BTreeMap<VersionId, usize>,
    claims: Vec<Vec<usize>>,
}

/// The events of one fold, indexed in name order, with their links and pasts.
struct Graph<'a> {
    events: Vec<&'a RecordedEvent>,
    attested: Vec<bool>,
    index: BTreeMap<EventId, usize>,
    parents: Vec<Vec<usize>>,
    children: Vec<Vec<usize>>,
    waiting: Vec<bool>,
    /// Events that do not wait, parents first.
    topo: Vec<usize>,
    /// The strict causal past of each event a rule reads it of, and empty for every other.
    past: Vec<Bits>,
    own: Vec<Option<usize>>,
    own_children: Vec<Vec<usize>>,
    by_device: BTreeMap<DeviceId, Vec<usize>>,
    /// Each device whose events are all Authority acts, as `own_prev` chains, each from its head.
    chains: BTreeMap<DeviceId, Vec<Vec<usize>>>,
    take_overs: Vec<usize>,
    rotations: Vec<usize>,
    creation: Option<usize>,
    visits: u64,
    /// Events the walks examined: the cost `visits` does not see.
    walk_visits: Cell<u64>,
    walks: RefCell<HashMap<Scope, Rc<Walk>>>,
}

impl<'a> Graph<'a> {
    /// `held` is in name order with no name twice.
    fn build(held: Vec<(&'a RecordedEvent, bool)>) -> Self {
        let (events, attested): (Vec<&RecordedEvent>, Vec<bool>) = held.into_iter().unzip();
        let n = events.len();
        let index: BTreeMap<EventId, usize> = events.iter().enumerate().map(|(i, e)| (e.meta.event_id, i)).collect();
        let mut visits = 0;
        let (mut parents, mut children, mut missing) = (vec![Vec::new(); n], vec![Vec::new(); n], vec![false; n]);
        for (i, event) in events.iter().enumerate() {
            let p = &event.payload;
            let links = p.after.iter().chain(p.own_prev.iter().filter(|own| !p.after.contains(own)));
            for link in links {
                visits += 1;
                match index.get(link) {
                    Some(&j) => {
                        parents[i].push(j);
                        children[j].push(i);
                    }
                    None => missing[i] = true,
                }
            }
        }
        let mut unmet: Vec<usize> = parents.iter().map(Vec::len).collect();
        let mut order: Vec<usize> = (0..n).filter(|&i| unmet[i] == 0).collect();
        let mut k = 0;
        while let Some(&i) = order.get(k) {
            k += 1;
            for &c in &children[i] {
                unmet[c] -= 1;
                if unmet[c] == 0 {
                    order.push(c);
                }
            }
        }
        // An event no topological order reaches is in a cycle of links, and waits for ever.
        let mut waiting = vec![true; n];
        let mut topo = Vec::with_capacity(n);
        for i in order {
            if !missing[i] && parents[i].iter().all(|&p| !waiting[p]) {
                waiting[i] = false;
                topo.push(i);
            }
        }
        let past = causal_pasts(&events, &index, &parents, &children, &waiting, &topo);
        visits += parents.iter().zip(&waiting).filter(|(_, w)| !**w).map(|(p, _)| p.len() as u64).sum::<u64>();
        let mut own = vec![None; n];
        let mut own_children = vec![Vec::new(); n];
        let mut by_device: BTreeMap<DeviceId, Vec<usize>> = BTreeMap::new();
        let (mut take_overs, mut rotations, mut creation) = (Vec::new(), Vec::new(), None);
        for i in (0..n).filter(|&i| !waiting[i]) {
            let event = events[i];
            let device = event.meta.device_id;
            by_device.entry(device).or_default().push(i);
            own[i] = event
                .payload
                .own_prev
                .and_then(|p| index.get(&p).copied())
                .filter(|&j| events[j].meta.device_id == device);
            if let Some(j) = own[i] {
                own_children[j].push(i);
            }
            match &event.payload.body {
                EventBody::TakeOver(_) if attested[i] && event.payload.office == Role::Authority => take_overs.push(i),
                EventBody::KeyEpochRotated(_) => rotations.push(i),
                EventBody::TenderCreated(_)
                    if creation.is_none() && event.payload.after.is_empty() && event.payload.own_prev.is_none() =>
                {
                    creation = Some(i);
                }
                _ => {}
            }
        }
        let chains = own_chains(&events, &by_device, &own, &own_children);
        Self {
            events,
            attested,
            index,
            parents,
            children,
            waiting,
            topo,
            past,
            own,
            own_children,
            by_device,
            chains,
            take_overs,
            rotations,
            creation,
            visits,
            walk_visits: Cell::new(0),
            walks: RefCell::new(HashMap::new()),
        }
    }

    fn count(&self, examined: usize) {
        self.walk_visits.set(self.walk_visits.get() + examined as u64);
    }

    fn device(&self, i: usize) -> DeviceId {
        self.events[i].meta.device_id
    }

    fn name(&self, i: usize) -> EventId {
        self.events[i].meta.event_id
    }

    fn names(&self, is: impl IntoIterator<Item = usize>) -> BTreeSet<EventId> {
        is.into_iter().map(|i| self.name(i)).collect()
    }

    fn in_scope(&self, scope: Scope, i: usize) -> bool {
        match scope {
            Scope::All => !self.waiting[i],
            Scope::Before(t) => self.past[t].has(i),
            Scope::Upto(t) => i == t || self.past[t].has(i),
        }
    }

    fn alive(&self, scope: Scope, walk: &Walk, i: usize) -> bool {
        self.in_scope(scope, i) && !self.removed(walk, i)
    }

    fn removed(&self, walk: &Walk, i: usize) -> bool {
        let device = self.device(i);
        walk.kept.get(&device).is_some_and(|kept| !self.keeps(kept, i))
            || walk.pending.as_ref().is_some_and(|(d, kept)| *d == device && !self.keeps(kept, i))
            || self.anchored_out(&walk.anchors, i)
    }

    /// Whether a re-anchor of `i`'s device removes it: outside what it keeps, and neither the
    /// take-over nor built on it. Every event of an Authority device keeps its past.
    fn anchored_out(&self, anchors: &[(DeviceId, Kept, usize)], i: usize) -> bool {
        let device = self.device(i);
        anchors.iter().any(|(d, kept, t)| *d == device && !self.keeps(kept, i) && i != *t && !self.past[i].has(*t))
    }

    fn keeps(&self, kept: &Kept, i: usize) -> bool {
        match kept {
            Kept::PastOf(r) => self.past[*r].has(i),
            Kept::Upto(start, keep) => {
                [Some(*start), *keep].into_iter().flatten().any(|k| k == i || self.past[k].has(i))
            }
            Kept::Batches(batches) => batches.has(i),
        }
    }

    fn walk(&self, scope: Scope) -> Rc<Walk> {
        if let Some(walk) = self.walks.borrow().get(&scope) {
            return walk.clone();
        }
        let walk = Rc::new(self.walk_uncached(scope));
        self.walks.borrow_mut().insert(scope, walk.clone());
        walk
    }

    fn walk_uncached(&self, scope: Scope) -> Walk {
        let mut walk = Walk::default();
        let Some(creation) = self.creation.filter(|&c| self.in_scope(scope, c)) else {
            return walk;
        };
        let EventBody::TenderCreated(created) = &self.events[creation].payload.body else {
            return walk;
        };
        let mut cur = created.sequencer;
        walk.push(creation, cur);
        // Take-overs of this tenure whose kept chain removes their own writer.
        let mut refused = BTreeSet::new();
        loop {
            let last = walk.spine[walk.start];
            let found = self
                .take_overs
                .iter()
                .copied()
                .filter(|t| !refused.contains(t))
                .find_map(|t| self.take_over_cut(t, cur, scope, &walk).map(|cut| (t, cut)));
            let Some((t, cut)) = found else {
                match self.follow(&mut walk, last, cur, scope) {
                    Some(to) => cur = to,
                    None => break,
                }
                walk.start = walk.spine.len() - 1;
                refused.clear();
                continue;
            };
            let writer = self.device(t);
            match cut {
                Cut::Back(p) => {
                    let mut gone = walk.spine[p + 1..].to_vec();
                    gone.extend(self.chain(last, cur, scope, &walk));
                    gone.retain(|&i| !self.built_on(i, t));
                    let mut ousted = walk.holders_since(p, cur);
                    ousted.extend(self.named(t));
                    let mut batches = Bits::new(self.events.len());
                    for &s in &walk.spine[..=p] {
                        batches.union(&self.past[s]);
                        batches.set(s);
                    }
                    let batches = Rc::new(batches);
                    walk.rewind(p);
                    walk.push(t, writer);
                    walk.accept(t);
                    if !gone.is_empty() {
                        walk.cuts.push((t, gone));
                    }
                    for device in ousted {
                        // Its own writer, if it held the role after `keep`, re-anchors instead.
                        if device == writer {
                            walk.anchors.push((writer, Kept::Batches(batches.clone()), t));
                        } else {
                            walk.remove(device, Kept::Batches(batches.clone()), Change::Ousted);
                        }
                    }
                }
                Cut::Tenure(kept) => {
                    let undo = walk.clone();
                    let would_be = self.chain(last, cur, scope, &walk);
                    let gone: Vec<usize> =
                        would_be.into_iter().filter(|&i| !self.keeps(&kept, i) && !self.built_on(i, t)).collect();
                    walk.pending = Some((cur, kept.clone()));
                    self.follow(&mut walk, last, cur, scope);
                    walk.pending = None;
                    if walk.kept.contains_key(&writer) {
                        walk = undo;
                        refused.insert(t);
                        continue;
                    }
                    walk.push(t, writer);
                    walk.accept(t);
                    if !gone.is_empty() {
                        walk.cuts.push((t, gone));
                    }
                    if writer == cur {
                        walk.anchors.push((cur, kept.clone(), t));
                    } else {
                        walk.remove(cur, kept.clone(), Change::Ousted);
                    }
                    for device in self.named(t) {
                        walk.remove(device, kept.clone(), Change::Ousted);
                    }
                }
            }
            walk.start = walk.spine.len() - 1;
            cur = writer;
            refused.clear();
        }
        walk.sequencer = Some(cur);
        walk
    }

    /// Follows `cur`'s chain from `x`, pushing each spine event with its effects, up to a
    /// hand-over that passes the role on: returns its receiver.
    fn follow(&self, walk: &mut Walk, mut x: usize, cur: DeviceId, scope: Scope) -> Option<DeviceId> {
        loop {
            let candidates = self.successors(x, cur, scope, walk);
            let pick = match candidates[..] {
                [] => return None,
                [only] => only,
                _ => self.fork_pick(&candidates, cur, scope, walk),
            };
            walk.push(pick, cur);
            if candidates.len() > 1 {
                walk.forks.push((x, candidates));
            }
            x = pick;
            match &self.events[pick].payload.body {
                EventBody::KeyEpochRotated(rotation) => {
                    // An entry naming the sequencer is ignored; a device leaves once.
                    for device in rotation.removed.iter().filter(|d| **d != cur) {
                        walk.remove(*device, Kept::PastOf(pick), Change::Rotated);
                    }
                }
                EventBody::HandOver(hand_over) if hand_over.to != cur && !walk.kept.contains_key(&hand_over.to) => {
                    walk.accept(pick);
                    if let Some(holder) = walk.holders.last_mut() {
                        *holder = hand_over.to;
                    }
                    return Some(hand_over.to);
                }
                _ => {}
            }
        }
    }

    /// How the take-over `t` changes the spine, if it wins now: it is valid, and the smallest
    /// name among the valid ones, since every valid one is attested. It is valid when `from` is
    /// the sequencer here and in its own past, in the same tenure, `keep` is none, an event of
    /// `from` or a spine event of its own past, no removal it keeps removes its writer, and it
    /// cuts back only across take-overs it saw. One that a change the spine already accepted has
    /// in its past lost there.
    fn take_over_cut(&self, t: usize, cur: DeviceId, scope: Scope, walk: &Walk) -> Option<Cut> {
        let EventBody::TakeOver(take_over) = &self.events[t].payload.body else {
            return None;
        };
        if take_over.from != cur || walk.accepted.iter().any(|&a| a == t || self.past[a].has(t)) {
            return None;
        }
        let keep = match &take_over.keep {
            None => None,
            Some(keep) => Some(self.index.get(keep).copied().filter(|&k| self.past[t].has(k))?),
        };
        let writer = self.device(t);
        // A removal after the point the take-over cuts back to does not count against it.
        let back = keep.and_then(|k| walk.spine[..walk.start].iter().position(|&s| s == k));
        let mark = back.map_or_else(|| walk.now(), |p| walk.after(p));
        if !self.in_scope(scope, t)
            || walk.removed_before(writer, mark)
            || self.anchored_out(&walk.anchors[..mark.anchors], t)
        {
            return None;
        }
        let before = self.walk(Scope::Before(t));
        let on_spine = keep.and_then(|k| before.spine.iter().position(|&s| s == k));
        if before.sequencer != Some(cur)
            // It belongs to `from`'s tenure in its own past, never to an earlier tenure of `from`.
            || before.spine[..before.start].contains(&walk.spine[walk.start])
            || keep.is_some_and(|k| self.device(k) != cur && on_spine.is_none())
            || before.removed_by(writer, on_spine.unwrap_or(before.start))
        {
            return None;
        }
        match back {
            // It cuts back only across take-overs it saw: a concurrent one already won by its name.
            Some(p)
                if walk.spine[p + 1..].iter().any(|&s| {
                    walk.accepted.contains(&s) && self.take_overs.binary_search(&s).is_ok() && !self.past[t].has(s)
                }) =>
            {
                None
            }
            Some(p) => Some(Cut::Back(p)),
            // A re-anchor rests on its own tenure: the spine event that began it is in its past.
            None if writer == cur && !self.past[t].has(walk.spine[walk.start]) => None,
            None => Some(Cut::Tenure(Kept::Upto(walk.spine[walk.start], keep))),
        }
    }

    /// The further devices the take-over `t` removes, never its writer.
    fn named(&self, t: usize) -> BTreeSet<DeviceId> {
        match &self.events[t].payload.body {
            EventBody::TakeOver(take_over) => {
                take_over.removed.iter().copied().filter(|d| *d != self.device(t)).collect()
            }
            _ => BTreeSet::new(),
        }
    }

    /// The first place on `chain` whose event has `x` in its past. A chain event's past holds its
    /// own previous event and that event's past, so the places that have `x` are a suffix.
    fn first_with_in_past(&self, chain: &[usize], x: usize) -> usize {
        chain.partition_point(|&j| !self.past[j].has(x))
    }

    fn built_on(&self, i: usize, t: usize) -> bool {
        i == t || self.past[i].has(t)
    }

    /// The sequencer's next events on the spine after `x`: its own next events when `x` is
    /// its own, else its first events that have `x` in their past. Only Authority events.
    ///
    /// What a scope holds and a removal keeps are pasts, so unless the device re-anchored, what
    /// is alive on each of its chains is a prefix. A first event is then the first event of a
    /// chain that has `x` in its past while its previous event does not, found by binary search.
    fn successors(&self, x: usize, cur: DeviceId, scope: Scope, walk: &Walk) -> Vec<usize> {
        let fits = |j: &usize| self.alive(scope, walk, *j) && self.events[*j].payload.office == Role::Authority;
        if self.device(x) == cur {
            self.count(self.own_children[x].len());
            return self.own_children[x].iter().copied().filter(fits).collect();
        }
        let anchored = walk.anchors.iter().any(|(d, _, _)| *d == cur);
        if let Some(chains) = self.chains.get(&cur).filter(|_| !anchored) {
            let mut first: Vec<usize> = chains
                .iter()
                .filter_map(|chain| {
                    self.count(chain.len().ilog2() as usize + 1);
                    let j = *chain.get(self.first_with_in_past(chain, x))?;
                    self.own[j].is_none_or(|p| !self.past[p].has(x)).then_some(j)
                })
                .filter(fits)
                .collect();
            first.sort_unstable();
            return first;
        }
        let mine = self.by_device.get(&cur).map_or(&[][..], Vec::as_slice);
        self.count(mine.len());
        let after_x: Vec<usize> = mine.iter().copied().filter(|j| fits(j) && self.past[*j].has(x)).collect();
        after_x.iter().copied().filter(|&j| self.own[j].is_none_or(|p| after_x.binary_search(&p).is_err())).collect()
    }

    /// The branch held, without the others, by more distinct non-removed devices other than
    /// the sequencer, then the one whose first event has the smaller name. `branches` is sorted.
    fn fork_pick(&self, branches: &[usize], cur: DeviceId, scope: Scope, walk: &Walk) -> usize {
        let is_branch = |i: usize| branches.binary_search(&i).is_ok();
        self.count(self.topo.len());
        let mut in_past = vec![Branches::None; self.events.len()];
        let mut holders: BTreeMap<usize, BTreeSet<DeviceId>> = BTreeMap::new();
        for &j in self.topo.iter().filter(|&&j| self.in_scope(scope, j)) {
            let mut seen = Branches::None;
            for &p in &self.parents[j] {
                let through_p = match in_past[p] {
                    Branches::None if is_branch(p) => Branches::Only(p),
                    _ if is_branch(p) => Branches::Several,
                    held => held,
                };
                seen = match (seen, through_p) {
                    (Branches::None, held) | (held, Branches::None) => held,
                    (a, b) if a == b => a,
                    _ => Branches::Several,
                };
            }
            in_past[j] = seen;
            let device = self.device(j);
            if let Branches::Only(b) = seen
                && device != cur
                && !walk.kept.contains_key(&device)
            {
                holders.entry(b).or_default().insert(device);
            }
        }
        let held = |b: usize| holders.get(&b).map_or(0, BTreeSet::len);
        branches.iter().copied().min_by_key(|&b| (Reverse(held(b)), b)).unwrap_or(branches[0])
    }

    /// The spine `cur` would have from `last` if no take-over cut it.
    fn chain(&self, last: usize, cur: DeviceId, scope: Scope, walk: &Walk) -> Vec<usize> {
        let (mut out, mut x) = (Vec::new(), last);
        loop {
            let candidates = self.successors(x, cur, scope, walk);
            let pick = match candidates[..] {
                [] => return out,
                [only] => only,
                _ => self.fork_pick(&candidates, cur, scope, walk),
            };
            out.push(pick);
            if matches!(&self.events[pick].payload.body, EventBody::HandOver(h) if h.to != cur) {
                return out;
            }
            x = pick;
        }
    }

    fn fold(&self, with_shred: bool) -> Fold {
        let n = self.events.len();
        let walk = self.walk(Scope::All);
        let mut live = Bits::new(n);
        for &i in &self.topo {
            if !self.removed(&walk, i) {
                live.set(i);
            }
        }
        let mut position = vec![None; n];
        for (k, &s) in walk.spine.iter().enumerate() {
            position[s] = Some(k);
        }
        // The latest spine position in each event's strict past.
        let mut last_spine: Vec<Option<usize>> = vec![None; n];
        for &i in &self.topo {
            last_spine[i] = self.parents[i].iter().filter_map(|&p| position[p].max(last_spine[p])).max();
        }

        let mut reports = Reports::default();
        let mut told = Told::default();
        let mut judged = Vec::new();
        // Every event in some spine event's past or on the spine, and the batch each first joined.
        let mut seen = Bits::new(n);
        let mut window_of = vec![None; n];
        let mut batches = Vec::new();
        let mut epochs = Vec::with_capacity(walk.spine.len());
        for (k, &s) in walk.spine.iter().enumerate() {
            let mut window = self.past[s].clone();
            window.set(s);
            window.subtract(&seen);
            seen.union(&window);
            let mut members = Vec::new();
            for i in window.ones() {
                window_of[i] = Some(k);
                if i != s && live.has(i) {
                    members.push(i);
                }
            }
            let order = self.batch_order(s, &members, &mut reports);
            let close = self.events[s].payload.written_at;
            for i in order {
                let at = if position[i].is_some() {
                    self.events[i].payload.written_at
                } else {
                    self.time(i, &walk, &last_spine).min(close)
                };
                judged.push(self.judge(&mut told, i, at, &walk, &position, Standing::Final { batch: self.name(s) }));
            }
            batches.push((s, members));
            epochs.push(told.state.tender.as_ref().map_or(1, |t| t.key_epoch));
        }
        let tail: Vec<usize> = (0..n).filter(|&i| live.has(i) && !seen.has(i)).collect();
        for i in self.tail_order(&tail, &live) {
            let at = self.time(i, &walk, &last_spine);
            judged.push(self.judge(&mut told, i, at, &walk, &position, Standing::Provisional));
        }
        let mut state = told.state;
        state.removed_devices = walk.kept.keys().copied().collect();

        self.report(&walk, &batches, &window_of, &mut reports);
        let (shredded, sub_fold_visits) = if with_shred { self.shredded() } else { (None, 0) };
        if let (Some(shred), Some(tender)) = (shredded, state.tender.as_mut()) {
            tender.status = TenderStatus::Shredded;
            tender.shredded_at = Some(shred.at);
        }
        let key_commitments = self.key_commitments(&judged);
        let mut named = Bits::new(n);
        for i in live.ones() {
            self.parents[i].iter().for_each(|&p| named.set(p));
        }
        let nodes = self
            .topo
            .iter()
            .map(|&i| {
                let node = Node {
                    device: self.device(i),
                    own_prev: self.own[i].map(|j| self.name(j)),
                    links: self.parents[i].iter().map(|&p| self.name(p)).collect(),
                    succession: walk.accepted.contains(&i),
                };
                (self.name(i), node)
            })
            .collect();
        Fold {
            state,
            judged,
            waiting: self.names((0..n).filter(|&i| self.waiting[i])),
            removed: self.names(self.topo.iter().copied().filter(|&i| self.removed(&walk, i))),
            heads: self.names(live.ones().filter(|&i| !named.has(i))),
            spine: walk.spine.iter().map(|&s| self.name(s)).collect(),
            sequencer: walk.sequencer,
            shredded,
            reports,
            link_visits: self.visits + sub_fold_visits + self.walk_visits.get(),
            nodes,
            holders: walk.holders.clone(),
            epochs,
            named_epochs: self.rotations.iter().filter_map(|&r| self.rotation_epoch(r)).collect(),
            key_commitments,
        }
    }

    /// The key commitment of the applied creation, for epoch 1, and of each applied rotation.
    fn key_commitments(&self, judged: &[Judged]) -> BTreeMap<u32, KeyCommitment> {
        judged
            .iter()
            .filter(|j| j.verdict.is_ok())
            .filter_map(|j| {
                let i = self.index[&j.event_id];
                let epoch = if Some(i) == self.creation { Some(1) } else { self.rotation_epoch(i) };
                Some((epoch?, self.events[i].payload.key_commitment?))
            })
            .collect()
    }

    fn judge(
        &self,
        told: &mut Told,
        i: usize,
        at: UtcMillis,
        walk: &Walk,
        position: &[Option<usize>],
        standing: Standing,
    ) -> Judged {
        let event = self.events[i];
        let place = if walk.accepted.contains(&i) {
            Place::Succession
        } else if position[i].is_some() {
            Place::Spine
        } else {
            Place::Ordinary
        };
        let author = Author::new(&event.author(), place, self.attested[i]);
        let (workpack_id, body) = (event.meta.workpack_id, &event.payload.body);
        let verdict = if self.names_an_epoch_its_past_named(i) {
            told.state.check(workpack_id, &author, at, body).and(Err(DomainError::WrongKeyEpoch))
        } else {
            self.tell(told, i, |state| state.apply(workpack_id, &author, at, body))
        };
        Judged { event_id: self.name(i), verdict, standing, at }
    }

    /// Applies event `i`. A change by hand then keeps only the drafts and claims that its author held: one that a lead
    /// sent at the same time can stand before it in the order of the team, and nobody had read it.
    fn tell(
        &self,
        told: &mut Told,
        i: usize,
        apply: impl FnOnce(&mut TenderState) -> Result<(), DomainError>,
    ) -> Result<(), DomainError> {
        let Told { state, drafts, claims } = told;
        let noted = state.hand_changes.len();
        apply(state)?;
        match &self.events[i].payload.body {
            EventBody::SectionVersionPublished(e) => {
                drafts.insert(e.version_id, i);
            }
            EventBody::ManifestPublished(e) => {
                claims.resize_with(state.lead_claims.len(), Vec::new);
                // The state keeps a repeated claim once, and somebody may hold only the event that repeats it.
                for entry in &e.entries {
                    if let Some(place) = state.lead_claims.iter().rposition(|c| c.req_id == entry.req_id) {
                        claims[place].push(i);
                    }
                }
            }
            _ => {}
        }
        let past = &self.past[i];
        state.keep_what_was_held(
            noted,
            |version| drafts.get(&version).is_some_and(|&d| past.has(d)),
            |claim| claims.get(claim).is_some_and(|said| said.iter().any(|&c| past.has(c))),
        );
        Ok(())
    }

    fn names_an_epoch_its_past_named(&self, i: usize) -> bool {
        self.rotation_epoch(i).is_some_and(|epoch| {
            self.rotations.iter().any(|&r| self.past[i].has(r) && self.rotation_epoch(r) == Some(epoch))
        })
    }

    fn rotation_epoch(&self, i: usize) -> Option<u32> {
        match &self.events[i].payload.body {
            EventBody::KeyEpochRotated(rotation) => Some(rotation.new_epoch),
            _ => None,
        }
    }

    /// An event's own clock, never earlier than the latest spine event in its past other than
    /// the creation. The caller bounds a batch member above by the spine event that closes it.
    fn time(&self, i: usize, walk: &Walk, last_spine: &[Option<usize>]) -> UtcMillis {
        let own = self.events[i].payload.written_at;
        let floor = last_spine[i]
            .filter(|&k| k > 0)
            .and_then(|k| walk.spine.get(k))
            .map(|&s| self.events[s].payload.written_at);
        floor.map_or(own, |floor| own.max(floor))
    }

    /// The sequencer's order when it lists exactly the batch in a topological order, else the
    /// fallback. The spine event applies last either way.
    fn batch_order(&self, s: usize, members: &[usize], reports: &mut Reports) -> Vec<usize> {
        let list = &self.events[s].payload.order;
        let mut place: HashMap<usize, usize> = HashMap::new();
        let listed = list.len() == members.len()
            && list.iter().enumerate().all(|(k, name)| {
                self.index.get(name).is_some_and(|&i| members.binary_search(&i).is_ok() && place.insert(i, k).is_none())
            });
        let topological = listed
            && place.iter().all(|(&i, &k)| self.parents[i].iter().all(|p| place.get(p).is_none_or(|&kp| kp < k)));
        let mut order: Vec<usize> = if topological {
            let mut by_place: Vec<(usize, usize)> = place.into_iter().map(|(i, k)| (k, i)).collect();
            by_place.sort_unstable();
            by_place.into_iter().map(|(_, i)| i).collect()
        } else {
            reports.order_invalid.insert(self.name(s));
            self.kahn(members, |i| i)
        };
        order.push(s);
        order
    }

    /// The tail: topological, and among events ready together, more distinct relier devices
    /// first, then the sorted list of those devices, then the name.
    fn tail_order(&self, tail: &[usize], live: &Bits) -> Vec<usize> {
        let devices: BTreeMap<DeviceId, usize> =
            self.by_device.keys().enumerate().map(|(k, device)| (*device, k)).collect();
        let mut below = vec![Bits::new(devices.len()); self.events.len()];
        for &i in self.topo.iter().rev() {
            let mut mine = Bits::new(devices.len());
            for &c in self.children[i].iter().filter(|&&c| !self.waiting[c]) {
                mine.union(&below[c]);
                if live.has(c)
                    && let Some(&d) = devices.get(&self.device(c))
                {
                    mine.set(d);
                }
            }
            below[i] = mine;
        }
        self.kahn(tail, |i| {
            let own = devices.get(&self.device(i)).copied();
            let reliers: Vec<usize> = below[i].ones().filter(|d| Some(*d) != own).collect();
            (Reverse(reliers.len()), reliers, i)
        })
    }

    /// A topological order of `members` (sorted), taking the smallest key among the ready.
    fn kahn<K: Ord>(&self, members: &[usize], key: impl Fn(usize) -> K) -> Vec<usize> {
        let inside = |i: &usize| members.binary_search(i).is_ok();
        let mut unmet: HashMap<usize, usize> =
            members.iter().map(|&i| (i, self.parents[i].iter().filter(|p| inside(p)).count())).collect();
        let mut ready: BinaryHeap<Reverse<(K, usize)>> =
            members.iter().copied().filter(|i| unmet.get(i) == Some(&0)).map(|i| Reverse((key(i), i))).collect();
        let mut out = Vec::with_capacity(members.len());
        while let Some(Reverse((_, i))) = ready.pop() {
            out.push(i);
            for &c in self.children[i].iter().filter(|c| inside(c)) {
                if let Some(left) = unmet.get_mut(&c) {
                    *left -= 1;
                    if *left == 0 {
                        ready.push(Reverse((key(c), c)));
                    }
                }
            }
        }
        out
    }

    fn report(&self, walk: &Walk, batches: &[(usize, Vec<usize>)], window_of: &[Option<usize>], reports: &mut Reports) {
        let alive = |i: usize| !self.removed(walk, i);
        for (device, events) in &self.by_device {
            let tips: Vec<usize> = events
                .iter()
                .copied()
                .filter(|&i| alive(i) && !self.own_children[i].iter().any(|&c| alive(c)))
                .collect();
            if tips.len() > 1 {
                reports.forked.insert(*device, self.names(tips));
            }
        }
        // The spine event relies on each member another device wrote. Whether a member of
        // another device has this event in its past, through the events its batch first holds.
        let mut relied_by_member = vec![false; self.events.len()];
        for &i in self.topo.iter().rev() {
            let Some(k) = window_of[i] else { continue };
            let seq_device = self.device(batches[k].0);
            relied_by_member[i] = self.children[i].iter().any(|&c| {
                window_of[c] == Some(k)
                    && (relied_by_member[c] || (self.device(c) != seq_device && !self.removed(walk, c)))
            });
        }
        let numbers = self.own_tree_numbers();
        for (s, members) in batches {
            let seq_device = self.device(*s);
            let mut by_author: BTreeMap<DeviceId, Vec<usize>> = BTreeMap::new();
            for &i in members.iter().filter(|&&i| self.device(i) != seq_device || relied_by_member[i]) {
                by_author.entry(self.device(i)).or_default().push(i);
            }
            for (device, mut events) in by_author {
                // In entry order, an event is on every later one's own chain while the last lies within it.
                events.sort_unstable_by_key(|&i| numbers[i].0);
                let Some(&last) = events.last() else { continue };
                let chain = events.iter().take_while(|&&a| numbers[last].0 < numbers[a].1).count();
                if chain < events.len() {
                    reports.contested.entry(device).or_default().extend(self.names(events[chain..].iter().copied()));
                }
            }
        }
        for (x, branches) in &walk.forks {
            reports.anchor_forked.entry(self.name(*x)).or_default().extend(self.names(branches.iter().copied()));
        }
        for (t, cut) in &walk.cuts {
            reports.spine_cut.insert(self.name(*t), self.names(cut.iter().copied()));
        }
        if !self.take_overs.is_empty() || !walk.forks.is_empty() {
            self.report_succession_conflicts(walk, reports);
        }
    }

    /// Each change of sequencer that its own past accepts and the whole set does not, unless an
    /// accepted change saw it. Without an attested take-over held and a fork on the spine there is
    /// none: a change's own past then walks the whole spine up to the last spine event it holds.
    ///
    /// Each change costs a walk of its own past, so a flood of hand-overs is capped, in an order no
    /// writer chooses: attested take-overs first and always, since only the recovery key makes them,
    /// then the changes of devices the spine did not remove, then the rest, each class in causal
    /// order. Once the walks of the last two classes reach half the cost invariant 9 allows, the
    /// changes left are listed in `succession_unchecked`. The fold's own work is not counted; the
    /// walks of attested take-overs are, though they always run.
    fn report_succession_conflicts(&self, walk: &Walk, reports: &mut Reports) {
        let budget = 2 * 64 * self.events.len() as u64;
        let unseen = |x: &usize| !walk.accepted.iter().any(|&a| a == *x || self.past[a].has(*x));
        let mut changes: Vec<(Check, usize)> = self
            .topo
            .iter()
            .copied()
            .filter(|&i| {
                matches!(self.events[i].payload.body, EventBody::HandOver(_) | EventBody::TakeOver(_))
                    && self.events[i].payload.office == Role::Authority
            })
            .filter(unseen)
            .map(|x| {
                let class = if self.take_overs.binary_search(&x).is_ok() {
                    Check::AttestedTakeOver
                } else if walk.kept.contains_key(&self.device(x)) {
                    Check::Removed
                } else {
                    Check::NotRemoved
                };
                (class, x)
            })
            .collect();
        changes.sort_by_key(|&(class, _)| class);
        let started = self.walk_visits.get();
        for (class, x) in changes {
            if class != Check::AttestedTakeOver && self.walk_visits.get() - started >= budget {
                reports.succession_unchecked.insert(self.name(x));
                continue;
            }
            if self.walk_uncached(Scope::Upto(x)).accepted.contains(&x) {
                let concurrent =
                    walk.accepted.iter().copied().filter(|&c| !self.past[c].has(x) && !self.past[x].has(c));
                reports.succession_conflict.insert(self.name(x), self.names(concurrent));
            }
        }
    }

    /// Entry and exit numbers of one depth-first pass over every device's `own_prev` tree: `a`
    /// is `b` or on `b`'s own chain exactly when `b`'s entry lies in `a`'s range.
    fn own_tree_numbers(&self) -> Vec<(usize, usize)> {
        let mut numbers = vec![(0, 0); self.events.len()];
        let mut next = 0;
        for root in self.topo.iter().copied().filter(|&i| self.own[i].is_none()) {
            let mut open = vec![(root, false)];
            while let Some((i, left)) = open.pop() {
                if left {
                    numbers[i].1 = next;
                    continue;
                }
                numbers[i].0 = next;
                next += 1;
                open.push((i, true));
                open.extend(self.own_children[i].iter().map(|&c| (c, false)));
            }
        }
        numbers
    }

    /// The final shred request with the smallest name, judged in the fold of its own past, and
    /// the link visits of the requests' folds.
    fn shredded(&self) -> (Option<Shredded>, u64) {
        let mut confirmations: HashMap<EventId, Vec<usize>> = HashMap::new();
        for &c in &self.topo {
            if let EventBody::ShredConfirmed(confirm) = &self.events[c].payload.body {
                confirmations.entry(confirm.request).or_default().push(c);
            }
        }
        let mut visits = 0;
        let requests = (0..self.events.len()).filter(|&i| !self.waiting[i]);
        for i in requests {
            let EventBody::TenderShredRequested(request) = &self.events[i].payload.body else {
                continue;
            };
            let candidates: Vec<usize> = confirmations
                .get(&self.name(i))
                .into_iter()
                .flatten()
                .copied()
                .filter(|&c| self.may_confirm(c, i))
                .collect();
            // Folding a request's past costs a fold, so skip a request that can never be final.
            let may_apply = self.events[i].payload.office == Role::Authority
                && match request.reason {
                    ShredReason::ClientRequested => self.attested[i],
                    ShredReason::RetentionReached => {
                        !candidates.is_empty() && self.walk(Scope::Upto(i)).spine.contains(&i)
                    }
                };
            if !may_apply {
                continue;
            }
            let own_past: Vec<(&RecordedEvent, bool)> = (0..self.events.len())
                .filter(|&j| j == i || self.past[i].has(j))
                .map(|j| (self.events[j], self.attested[j]))
                .collect();
            let sub_fold = Graph::build(own_past).fold(false);
            visits += sub_fold.link_visits;
            let Some(judged) = sub_fold.verdict(self.name(i)).filter(|j| j.verdict.is_ok()) else {
                continue;
            };
            let until = sub_fold.state.tender.as_ref().and_then(|t| t.retention_until);
            let is_final = match request.reason {
                ShredReason::ClientRequested => true,
                ShredReason::RetentionReached => until.is_some_and(|until| {
                    candidates.iter().any(|&c| {
                        self.events[c].payload.written_at >= until
                            && !self.walk(Scope::Upto(i)).holders.contains(&self.device(c))
                            // Read once each, so not kept for the rest of the fold.
                            && !self.walk_uncached(Scope::Before(c)).kept.contains_key(&self.device(c))
                    })
                }),
            };
            if is_final {
                return (Some(Shredded { request: self.name(i), at: judged.at }), visits);
            }
        }
        (None, visits)
    }

    /// Whether the confirmation `c` of the request `r` can count, before its time and its
    /// writer's standing are read: `r` is in its past, and the device that wrote the tender's
    /// creation wrote it, with another key (another person) than the request's. It counts once
    /// written at or after retention by a device not removed by the spine of its own past and
    /// never the sequencer on the request's spine.
    fn may_confirm(&self, c: usize, r: usize) -> bool {
        self.past[c].has(r)
            && self.creation.is_some_and(|k| self.device(k) == self.device(c))
            && self.device(c) != self.device(r)
            && self.events[c].payload.author_key_id != self.events[r].payload.author_key_id
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]
mod tests {
    use super::*;
    use crate::event::{CriticalFlagSet, DocumentAdded, EventMeta, TenderCreated};
    use crate::ids::{DocId, KeyId, OrgId, Uuid7};
    use crate::tender::{DocKind, NonEmptyText, ReadabilityReport, Sha256Hex};

    fn uid(n: u8) -> Uuid7 {
        Uuid7::from_parts(u64::from(n), &[n; 10])
    }

    fn dev(n: u8) -> DeviceId {
        uid(n).into()
    }

    fn ev_id(n: u8) -> EventId {
        EventId::from_bytes([n; 32])
    }

    fn sample_event(id_byte: u8, role: Role, after: &[EventId], body: EventBody) -> RecordedEvent {
        RecordedEvent {
            meta: EventMeta {
                event_id: ev_id(id_byte),
                workpack_id: WorkpackId::ZERO,
                key_epoch: 1,
                device_id: dev(id_byte),
            },
            payload: EventPayload {
                rules: RULES_VERSION,
                salt: Salt::from_bytes([id_byte; 16]),
                author_key_id: KeyId::from(uid(id_byte)),
                office: role,
                own_prev: None,
                after: after.iter().copied().collect(),
                written_at: UtcMillis::new(1_700_000_000_000 + i64::from(id_byte)).unwrap(),
                order: Vec::new(),
                key_commitment: None,
                body,
            },
            attestation: None,
        }
    }

    fn doc_body(n: u8) -> EventBody {
        EventBody::DocumentAdded(DocumentAdded {
            doc_id: DocId::from(uid(n)),
            file_name: NonEmptyText::new("doc.pdf").unwrap(),
            sha256: Sha256Hex::from_digest([n; 32]),
            pages: Some(1),
            kind: DocKind::Annex,
            readability: ReadabilityReport::default(),
        })
    }

    #[test]
    fn reports_is_empty_merge_and_new_since_cover_all_fields() {
        let empty = Reports::default();
        assert!(empty.is_empty());

        let mut base = Reports {
            forked: BTreeMap::from([(dev(1), BTreeSet::from([ev_id(10)]))]),
            contested: BTreeMap::from([(dev(2), BTreeSet::from([ev_id(11)]))]),
            anchor_forked: BTreeMap::from([(ev_id(3), BTreeSet::from([ev_id(12)]))]),
            succession_conflict: BTreeMap::from([(ev_id(4), BTreeSet::from([ev_id(13)]))]),
            succession_unchecked: BTreeSet::from([ev_id(14)]),
            spine_cut: BTreeMap::from([(ev_id(5), BTreeSet::from([ev_id(15)]))]),
            order_invalid: BTreeSet::from([ev_id(16)]),
        };
        assert!(!base.is_empty());

        let later = Reports {
            forked: BTreeMap::from([(dev(1), BTreeSet::from([ev_id(10), ev_id(20)]))]),
            contested: BTreeMap::from([(dev(7), BTreeSet::from([ev_id(21)]))]),
            anchor_forked: BTreeMap::from([(ev_id(8), BTreeSet::from([ev_id(22)]))]),
            succession_conflict: BTreeMap::from([(ev_id(9), BTreeSet::from([ev_id(23)]))]),
            succession_unchecked: BTreeSet::from([ev_id(24)]),
            spine_cut: BTreeMap::from([(ev_id(10), BTreeSet::from([ev_id(25)]))]),
            order_invalid: BTreeSet::from([ev_id(26)]),
        };
        let before = base.clone();
        base.merge(later);
        assert_eq!(base.forked[&dev(1)], BTreeSet::from([ev_id(10), ev_id(20)]));
        assert_eq!(base.contested.len(), 2);
        assert_eq!(base.anchor_forked.len(), 2);
        assert_eq!(base.succession_conflict.len(), 2);
        assert_eq!(base.succession_unchecked, BTreeSet::from([ev_id(14), ev_id(24)]));
        assert_eq!(base.spine_cut.len(), 2);
        assert_eq!(base.order_invalid, BTreeSet::from([ev_id(16), ev_id(26)]));

        let diff = base.new_since(&before);
        assert_eq!(diff.forked, BTreeMap::from([(dev(1), BTreeSet::from([ev_id(10), ev_id(20)]))]));
        assert_eq!(diff.contested, BTreeMap::from([(dev(7), BTreeSet::from([ev_id(21)]))]));
        assert_eq!(diff.anchor_forked, BTreeMap::from([(ev_id(8), BTreeSet::from([ev_id(22)]))]));
        assert_eq!(diff.succession_conflict, BTreeMap::from([(ev_id(9), BTreeSet::from([ev_id(23)]))]));
        assert_eq!(diff.succession_unchecked, BTreeSet::from([ev_id(24)]));
        assert_eq!(diff.spine_cut, BTreeMap::from([(ev_id(10), BTreeSet::from([ev_id(25)]))]));
        assert_eq!(diff.order_invalid, BTreeSet::from([ev_id(26)]));
        assert!(before.new_since(&before).is_empty());
    }

    #[test]
    fn causal_pasts_clears_finished_ordinary_nodes_and_keeps_readers() {
        let creation = sample_event(
            1,
            Role::Authority,
            &[],
            EventBody::TenderCreated(TenderCreated {
                org_id: OrgId::from(uid(1)),
                title: NonEmptyText::new("T").unwrap(),
                buyer: None,
                reference_no: None,
                jurisdiction: None,
                sequencer: dev(1),
                sections: Vec::new(),
            }),
        );
        let auth = sample_event(
            2,
            Role::Authority,
            &[ev_id(1)],
            EventBody::CriticalFlagSet(CriticalFlagSet { critical: true }),
        );
        let doc1 = sample_event(3, Role::DepartmentLead, &[ev_id(2)], doc_body(3));
        let doc2 = sample_event(4, Role::DepartmentLead, &[ev_id(3)], doc_body(4));
        let events = [&creation, &auth, &doc1, &doc2];
        let index: BTreeMap<EventId, usize> = events.iter().enumerate().map(|(i, e)| (e.meta.event_id, i)).collect();
        let parents = vec![vec![], vec![0], vec![1], vec![2]];
        let children = vec![vec![1], vec![2], vec![3], vec![]];
        let waiting = [false; 4];
        let topo = [0, 1, 2, 3];

        let pasts = causal_pasts(&events, &index, &parents, &children, &waiting, &topo);
        assert!(pasts[1].has(0), "Authority event past is retained");
        assert_eq!(pasts[2], Bits::new(0), "finished ordinary parent past is cleared");
        assert_eq!(pasts[3], Bits::new(0), "leaf ordinary event past is not retained");
    }
}
