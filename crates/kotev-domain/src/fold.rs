//! The fold: the state of one tender as a pure function of the set of events a PC holds.
//!
//! Every rule reads the set, never the order events arrived in, and each reads data that the
//! party it judges cannot steer, or its harm falls only on that party.
//!
//! 1. **Waiting.** An event waits while anything in its causal past (`after`, and theirs in
//!    turn) is missing. Nothing else waits.
//! 2. **The spine.** The creation event names the sequencer. The spine is the sequencer's own
//!    `own_prev` chain from the creation, then, after a hand-over or a take-over, the next
//!    sequencer's chain. A take-over is valid only when the recovery key attested it, its
//!    writer is an Authority device not removed in its own past, `from` is the sequencer in
//!    that past and `keep` is an event of `from` there; it beats a hand-over, then the smaller
//!    name wins. A fork of the chain follows the branch that more distinct non-removed devices
//!    hold without the other, then the branch whose first event has the smaller name.
//! 3. **Removal.** A device leaves with the first rotation on the spine that names it, and
//!    keeps exactly the events in that rotation's past; a valid take-over removes `from` and
//!    keeps `keep` and its past, and the spine `from`'s tenure began on. A removed event has
//!    no place in the order.
//! 4. **Batches.** A spine event closes every event in its past that no earlier spine event
//!    closed, in the order it lists when that list is a topological order of exactly that
//!    batch, else in a fallback order by name. The tail, which no spine event has closed, is
//!    provisional: in topological order, events more devices rely on first.
//! 5. **Verdicts.** [`TenderState::apply`] runs in that order. Authority acts count only on the
//!    spine. A spine event's time is its own clock; any other event's time is bounded below by
//!    the latest spine event in its own past, other than the creation, and above by the spine
//!    event that closes its batch.
//! 6. **Shred.** A retention request is final once a confirmation from another device, not
//!    removed in its own past and written after retention, names it; an attested early request
//!    is final on its own. Only this module makes a [`Shredded`].

use std::cell::RefCell;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap};
use std::rc::Rc;

use crate::error::DomainError;
use crate::event::{
    Draft, EventBody, EventPayload, MAX_AFTER, RULES_VERSION, RecordedEvent, ShredReason, TenderShredRequested,
};
use crate::ids::{DeviceId, EventId, Salt, WorkpackId};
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
    /// Take-overs, each with the spine events of `from` it removes.
    pub spine_cut: BTreeMap<EventId, BTreeSet<EventId>>,
    /// Spine events whose `order` was not the batch they close in a topological order.
    pub order_invalid: BTreeSet<EventId>,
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
    /// Links followed while building this fold's graph: the cost that stays linear. Each shred
    /// request the sequencer writes also folds its own past once.
    pub link_visits: u64,
    /// Device, previous own event and links of every event that does not wait, for drafting.
    nodes: BTreeMap<EventId, Node>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Node {
    device: DeviceId,
    own_prev: Option<EventId>,
    links: Vec<EventId>,
    take_over: bool,
}

impl Fold {
    /// Folds a set of events. The result does not depend on the order given, and a duplicate
    /// changes nothing.
    pub fn of<'a>(events: impl IntoIterator<Item = &'a RecordedEvent>) -> Self {
        let mut held: BTreeMap<EventId, (&RecordedEvent, bool)> = BTreeMap::new();
        for event in events {
            // One name is one content, so copies differ only in whether `open` saw the attestation.
            held.entry(event.meta.event_id).or_insert((event, false)).1 |= event.attested;
        }
        Graph::build(held.into_values().collect()).fold(true)
    }

    pub fn applied(&self) -> impl Iterator<Item = EventId> + '_ {
        self.judged.iter().filter(|j| j.verdict.is_ok()).map(|j| j.event_id)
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
        if self.state.removed_devices.contains(&device_id) {
            return Err(DomainError::NotAllowed);
        }
        let sequencer = self.sequencer == Some(device_id);
        // The sequencer drafts after the spine tip, even when a restore forked its own history.
        let spine_tip =
            self.spine.last().copied().filter(|tip| self.nodes.get(tip).is_some_and(|n| n.device == device_id));
        let own_prev = spine_tip.filter(|_| sequencer).or_else(|| self.own_tip(device_id));
        let mut after: BTreeSet<EventId> = own_prev.into_iter().collect();
        let tip = self.spine.last().filter(|tip| self.heads.contains(tip));
        for head in tip.into_iter().chain(&self.heads) {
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
        let order = match &body {
            EventBody::TakeOver(take_over) => self.batch_of(&after, Some((take_over.from, take_over.keep))),
            _ if sequencer => self.batch_of(&after, None),
            _ => Vec::new(),
        };
        Ok(Draft {
            workpack_id,
            key_epoch: self.state.tender.as_ref().map_or(1, |t| t.key_epoch),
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
                body,
            },
        })
    }

    /// This device's last own event that does not wait and is not removed.
    fn own_tip(&self, device_id: DeviceId) -> Option<EventId> {
        let own: Vec<(&EventId, &Node)> =
            self.nodes.iter().filter(|(id, n)| n.device == device_id && !self.removed.contains(id)).collect();
        let named: BTreeSet<EventId> = own.iter().filter_map(|(_, n)| n.own_prev).collect();
        let tips = own.iter().map(|(id, _)| **id).filter(|id| !named.contains(id));
        tips.max_by_key(|id| (self.verdict(*id).map(|j| j.at), *id))
    }

    /// The events a new spine event naming `after` closes, in the provisional order. For a
    /// take-over, `from`'s events outside `keep`'s past leave first, and so do the batches of
    /// its spine events among them.
    fn batch_of(&self, after: &BTreeSet<EventId>, take_over: Option<(DeviceId, Option<EventId>)>) -> Vec<EventId> {
        let past = self.closure(after.iter().copied());
        let Some((from, keep)) = take_over else {
            return self
                .judged
                .iter()
                .filter(|j| j.standing == Standing::Provisional && past.contains(&j.event_id))
                .map(|j| j.event_id)
                .collect();
        };
        let kept = self.closure(keep.into_iter().chain(self.tenure_start(from)));
        let leaves = |id: &EventId| self.nodes.get(id).is_some_and(|n| n.device == from) && !kept.contains(id);
        let cut = self.spine.iter().position(leaves).unwrap_or(self.spine.len());
        let closed: BTreeSet<EventId> = self.spine.iter().take(cut).copied().collect();
        self.judged
            .iter()
            .filter(|j| past.contains(&j.event_id) && !leaves(&j.event_id))
            .filter(|j| !matches!(j.standing, Standing::Final { batch } if closed.contains(&batch)))
            .map(|j| j.event_id)
            .collect()
    }

    /// The spine event that began `from`'s tenure as the sequencer: its own take-over, or the
    /// last spine event before its own chain (a hand-over, or the creation).
    fn tenure_start(&self, from: DeviceId) -> Option<EventId> {
        let mut start = None;
        for id in self.spine.iter().rev() {
            let node = self.nodes.get(id);
            start = Some(*id);
            if node.is_none_or(|n| n.device != from || n.take_over) {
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

    fn ones(&self) -> impl Iterator<Item = usize> + '_ {
        self.0
            .iter()
            .enumerate()
            .flat_map(|(w, word)| (0..64).filter(move |b| (word >> b) & 1 == 1).map(move |b| w * 64 + b))
    }
}

/// Which events a walk of the spine may read: all that do not wait, or one event's past.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Scope {
    All,
    Before(usize),
    Upto(usize),
}

/// The spine of one scope, and what it removed.
#[derive(Debug, Clone)]
struct Walk {
    spine: Vec<usize>,
    sequencer: Option<DeviceId>,
    removed: Bits,
    /// Each removed device, with the events it keeps.
    kept: BTreeMap<DeviceId, Bits>,
    forks: Vec<(usize, Vec<usize>)>,
    /// Hand-overs and take-overs the spine accepted.
    accepted: BTreeSet<usize>,
    cuts: Vec<(usize, Vec<usize>)>,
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
    /// Each event's strict causal past. Empty for an event that waits.
    past: Vec<Bits>,
    own: Vec<Option<usize>>,
    own_children: Vec<Vec<usize>>,
    by_device: BTreeMap<DeviceId, Vec<usize>>,
    take_overs: Vec<usize>,
    creation: Option<usize>,
    visits: u64,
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
        let mut past = vec![Bits::new(0); n];
        let mut topo = Vec::with_capacity(n);
        for i in order {
            if missing[i] || parents[i].iter().any(|&p| waiting[p]) {
                continue;
            }
            waiting[i] = false;
            let mut mine = Bits::new(n);
            for &p in &parents[i] {
                visits += 1;
                mine.union(&past[p]);
                mine.set(p);
            }
            past[i] = mine;
            topo.push(i);
        }
        let mut own = vec![None; n];
        let mut own_children = vec![Vec::new(); n];
        let mut by_device: BTreeMap<DeviceId, Vec<usize>> = BTreeMap::new();
        let (mut take_overs, mut creation) = (Vec::new(), None);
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
                EventBody::TenderCreated(_)
                    if creation.is_none() && event.payload.after.is_empty() && event.payload.own_prev.is_none() =>
                {
                    creation = Some(i);
                }
                _ => {}
            }
        }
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
            take_overs,
            creation,
            visits,
            walks: RefCell::new(HashMap::new()),
        }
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
        self.in_scope(scope, i) && !walk.removed.has(i)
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
        let n = self.events.len();
        let mut walk = Walk {
            spine: Vec::new(),
            sequencer: None,
            removed: Bits::new(n),
            kept: BTreeMap::new(),
            forks: Vec::new(),
            accepted: BTreeSet::new(),
            cuts: Vec::new(),
        };
        let Some(creation) = self.creation.filter(|&c| self.in_scope(scope, c)) else {
            return walk;
        };
        let EventBody::TenderCreated(created) = &self.events[creation].payload.body else {
            return walk;
        };
        let mut cur = created.sequencer;
        walk.spine.push(creation);
        let mut last = creation;
        loop {
            let take_over = self.take_overs.iter().copied().find(|&t| self.take_over_ok(t, cur, scope, &walk));
            if let Some(t) = take_over {
                let kept = self.kept_by(t, last);
                let would_be = self.chain(last, cur, scope, &walk);
                let cut: Vec<usize> = would_be.into_iter().filter(|&i| !kept.has(i)).collect();
                if !cut.is_empty() {
                    walk.cuts.push((t, cut));
                }
                self.remove(&mut walk, scope, cur, kept);
            }
            let (mut x, mut next) = (last, None);
            loop {
                let candidates = self.successors(x, cur, scope, &walk);
                let pick = match candidates[..] {
                    [] => break,
                    [only] => only,
                    _ => {
                        let pick = self.fork_pick(&candidates, cur, scope, &walk);
                        walk.forks.push((x, candidates));
                        pick
                    }
                };
                walk.spine.push(pick);
                x = pick;
                match &self.events[pick].payload.body {
                    EventBody::KeyEpochRotated(rotation) => {
                        for device in &rotation.removed {
                            // An entry naming the sequencer is ignored; a device leaves once.
                            if *device != cur && !walk.kept.contains_key(device) {
                                self.remove(&mut walk, scope, *device, self.past[pick].clone());
                            }
                        }
                    }
                    EventBody::HandOver(hand_over) if hand_over.to != cur && !walk.kept.contains_key(&hand_over.to) => {
                        walk.accepted.insert(pick);
                        next = Some(hand_over.to);
                        break;
                    }
                    _ => {}
                }
            }
            if let Some(t) = take_over {
                walk.spine.push(t);
                walk.accepted.insert(t);
                last = t;
                cur = self.device(t);
            } else if let Some(to) = next {
                last = x;
                cur = to;
            } else {
                break;
            }
        }
        walk.sequencer = Some(cur);
        walk
    }

    /// The take-over that wins now: valid, and the smallest name, since every valid one is attested.
    fn take_over_ok(&self, t: usize, cur: DeviceId, scope: Scope, walk: &Walk) -> bool {
        let EventBody::TakeOver(take_over) = &self.events[t].payload.body else {
            return false;
        };
        let writer = self.device(t);
        let keep_ok = take_over.keep.is_none_or(|keep| {
            self.index.get(&keep).is_some_and(|&k| self.past[t].has(k) && self.device(k) == take_over.from)
        });
        self.alive(scope, walk, t)
            && !walk.accepted.contains(&t)
            && take_over.from == cur
            && writer != cur
            && !walk.kept.contains_key(&writer)
            && keep_ok
            && {
                let before = self.walk(Scope::Before(t));
                before.sequencer == Some(cur) && !before.kept.contains_key(&writer)
            }
    }

    /// What `from` keeps after the take-over `t`: `keep` and its past, and always the spine
    /// event `start` that began `from`'s tenure and its past. A take-over cuts only what `from`
    /// wrote as the sequencer, so the spine it rests on, the creation included, stays.
    fn kept_by(&self, t: usize, start: usize) -> Bits {
        let mut kept = self.past[start].clone();
        kept.set(start);
        if let EventBody::TakeOver(take_over) = &self.events[t].payload.body
            && let Some(&k) = take_over.keep.as_ref().and_then(|keep| self.index.get(keep))
        {
            kept.union(&self.past[k]);
            kept.set(k);
        }
        kept
    }

    fn remove(&self, walk: &mut Walk, scope: Scope, device: DeviceId, kept: Bits) {
        for &i in self.by_device.get(&device).into_iter().flatten() {
            if self.in_scope(scope, i) && !kept.has(i) {
                walk.removed.set(i);
            }
        }
        walk.kept.entry(device).or_insert(kept);
    }

    /// The sequencer's next events on the spine after `x`: its own next events when `x` is
    /// its own, else its first events that have `x` in their past. Only Authority events.
    fn successors(&self, x: usize, cur: DeviceId, scope: Scope, walk: &Walk) -> Vec<usize> {
        let fits = |j: &usize| self.alive(scope, walk, *j) && self.events[*j].payload.office == Role::Authority;
        if self.device(x) == cur {
            return self.own_children[x].iter().copied().filter(fits).collect();
        }
        let after_x: Vec<usize> = self
            .by_device
            .get(&cur)
            .into_iter()
            .flatten()
            .copied()
            .filter(|j| fits(j) && self.past[*j].has(x))
            .collect();
        after_x.iter().copied().filter(|&j| self.own[j].is_none_or(|p| !after_x.contains(&p))).collect()
    }

    /// The branch held, without the others, by more distinct non-removed devices other than
    /// the sequencer, then the one whose first event has the smaller name.
    fn fork_pick(&self, branches: &[usize], cur: DeviceId, scope: Scope, walk: &Walk) -> usize {
        let holders = |b: usize| {
            let mut devices = BTreeSet::new();
            for j in (0..self.events.len()).filter(|&j| self.alive(scope, walk, j) && self.past[j].has(b)) {
                let in_other = branches.iter().any(|&o| o != b && (o == j || self.past[j].has(o)));
                let device = self.device(j);
                if !in_other && device != cur && !walk.kept.contains_key(&device) {
                    devices.insert(device);
                }
            }
            devices.len()
        };
        branches.iter().copied().min_by_key(|&b| (Reverse(holders(b)), b)).unwrap_or(branches[0])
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
            if !walk.removed.has(i) {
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
        let mut state = TenderState::default();
        let mut judged = Vec::new();
        let mut assigned = Bits::new(n);
        let mut batches = Vec::new();
        for &s in &walk.spine {
            let mut batch = self.past[s].clone();
            batch.set(s);
            let members: Vec<usize> = batch.ones().filter(|&i| i != s && live.has(i) && !assigned.has(i)).collect();
            for &i in &members {
                assigned.set(i);
            }
            assigned.set(s);
            let order = self.batch_order(s, &members, &mut reports);
            let close = self.events[s].payload.written_at;
            for i in order {
                let at = if position[i].is_some() {
                    self.events[i].payload.written_at
                } else {
                    self.time(i, &walk, &last_spine).min(close)
                };
                judged.push(self.judge(&mut state, i, at, &walk, &position, Standing::Final { batch: self.name(s) }));
            }
            batches.push((s, members));
        }
        let tail: Vec<usize> = (0..n).filter(|&i| live.has(i) && !assigned.has(i)).collect();
        for i in self.tail_order(&tail, &live) {
            let at = self.time(i, &walk, &last_spine);
            judged.push(self.judge(&mut state, i, at, &walk, &position, Standing::Provisional));
        }
        state.removed_devices = walk.kept.keys().copied().collect();

        self.report(&walk, &batches, &mut reports);
        let shredded = if with_shred { self.shredded() } else { None };
        if let (Some(shred), Some(tender)) = (shredded, state.tender.as_mut()) {
            tender.status = TenderStatus::Shredded;
            tender.shredded_at = Some(shred.at);
        }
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
                    take_over: matches!(self.events[i].payload.body, EventBody::TakeOver(_)),
                };
                (self.name(i), node)
            })
            .collect();
        Fold {
            state,
            judged,
            waiting: self.names((0..n).filter(|&i| self.waiting[i])),
            removed: self.names(walk.removed.ones()),
            heads: self.names(live.ones().filter(|&i| !named.has(i))),
            spine: walk.spine.iter().map(|&s| self.name(s)).collect(),
            sequencer: walk.sequencer,
            shredded,
            reports,
            link_visits: self.visits,
            nodes,
        }
    }

    fn judge(
        &self,
        state: &mut TenderState,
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
        let verdict = state.apply(event.meta.workpack_id, &author, at, &event.payload.body);
        Judged { event_id: self.name(i), verdict, standing, at }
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

    fn report(&self, walk: &Walk, batches: &[(usize, Vec<usize>)], reports: &mut Reports) {
        for (device, events) in &self.by_device {
            let tips: Vec<usize> = events.iter().copied().filter(|&i| self.own_children[i].is_empty()).collect();
            if tips.len() > 1 {
                reports.forked.insert(*device, self.names(tips));
            }
        }
        for (s, members) in batches {
            let relied =
                |i: usize| members.iter().chain([s]).any(|&j| self.device(j) != self.device(i) && self.past[j].has(i));
            let mut by_author: BTreeMap<DeviceId, Vec<usize>> = BTreeMap::new();
            for &i in members.iter().filter(|&&i| relied(i)) {
                by_author.entry(self.device(i)).or_default().push(i);
            }
            for (device, events) in by_author {
                let mut forked = BTreeSet::new();
                for (k, &a) in events.iter().enumerate() {
                    for &b in &events[k + 1..] {
                        if !self.on_own_chain(a, b) && !self.on_own_chain(b, a) {
                            forked.extend([self.name(a), self.name(b)]);
                        }
                    }
                }
                if !forked.is_empty() {
                    reports.contested.entry(device).or_default().extend(forked);
                }
            }
        }
        for (x, branches) in &walk.forks {
            reports.anchor_forked.entry(self.name(*x)).or_default().extend(self.names(branches.iter().copied()));
        }
        for (t, cut) in &walk.cuts {
            reports.spine_cut.insert(self.name(*t), self.names(cut.iter().copied()));
        }
        let changes = self.topo.iter().copied().filter(|&i| {
            matches!(self.events[i].payload.body, EventBody::HandOver(_) | EventBody::TakeOver(_))
                && self.events[i].payload.office == Role::Authority
        });
        for x in changes.filter(|x| !walk.accepted.contains(x)) {
            if self.walk(Scope::Upto(x)).accepted.contains(&x) {
                let concurrent =
                    walk.accepted.iter().copied().filter(|&c| !self.past[c].has(x) && !self.past[x].has(c));
                reports.succession_conflict.insert(self.name(x), self.names(concurrent));
            }
        }
    }

    /// Whether `a` is `b` or on `b`'s own previous-event chain.
    fn on_own_chain(&self, a: usize, b: usize) -> bool {
        let mut x = Some(b);
        while let Some(i) = x {
            if i == a {
                return true;
            }
            x = self.own[i];
        }
        false
    }

    /// The final shred request with the smallest name, judged in the fold of its own past.
    fn shredded(&self) -> Option<Shredded> {
        let requests = (0..self.events.len()).filter(|&i| !self.waiting[i]);
        for i in requests {
            let EventBody::TenderShredRequested(request) = &self.events[i].payload.body else {
                continue;
            };
            // Folding a request's past costs a fold, so skip a request its own past must refuse.
            let may_apply = self.events[i].payload.office == Role::Authority
                && match request.reason {
                    ShredReason::ClientRequested => self.attested[i],
                    ShredReason::RetentionReached => self.walk(Scope::Upto(i)).spine.contains(&i),
                };
            if !may_apply {
                continue;
            }
            let own_past: Vec<(&RecordedEvent, bool)> = (0..self.events.len())
                .filter(|&j| j == i || self.past[i].has(j))
                .map(|j| (self.events[j], self.attested[j]))
                .collect();
            let sub_fold = Graph::build(own_past).fold(false);
            let Some(judged) = sub_fold.verdict(self.name(i)).filter(|j| j.verdict.is_ok()) else {
                continue;
            };
            let until = sub_fold.state.tender.as_ref().and_then(|t| t.retention_until);
            let is_final = match request.reason {
                ShredReason::ClientRequested => true,
                ShredReason::RetentionReached => until.is_some_and(|until| self.confirmed(i, until)),
            };
            if is_final {
                return Some(Shredded { request: self.name(i), at: judged.at });
            }
        }
        None
    }

    /// A confirmation naming the request `r`, with `r` in its past, from another device and
    /// another key (another person) not removed by the spine of its own past, written at or
    /// after `until`.
    fn confirmed(&self, r: usize, until: UtcMillis) -> bool {
        let request = self.name(r);
        self.topo.iter().copied().any(|c| {
            let event = self.events[c];
            matches!(&event.payload.body, EventBody::ShredConfirmed(confirm) if confirm.request == request)
                && self.past[c].has(r)
                && self.device(c) != self.device(r)
                && event.payload.author_key_id != self.events[r].payload.author_key_id
                && event.payload.written_at >= until
                && !self.walk(Scope::Before(c)).kept.contains_key(&self.device(c))
        })
    }
}
