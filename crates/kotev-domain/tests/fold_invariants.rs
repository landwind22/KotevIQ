//! The fold's invariants (design section 12), each a property over generated histories: honest
//! PCs drafting through `Fold::draft` from their own partial views and syncing at random, a
//! sequencer that hands over, rotates, closes, asks for shreds and sometimes writes a bad
//! `order`, successors that take over with the recovery key, and one insider that forks its own
//! history, links to events nobody holds, picks its own times and keeps writing once removed.
//! The model's generators (`model-v3/src/sim.py`) found bugs with these shapes.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
#![allow(clippy::many_single_char_names, reason = "events are named as the model's scenarios name them")]

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use common::{Mini, checkpoint, confirm, hand_over, rotate, shred, take_over, take_over_removing};
use kotev_domain::event::{
    EventBody, KeyEpochRotated, MissingItemRequested, OutcomeRecorded, RecordedEvent, ShredReason,
};
use kotev_domain::fold::{Fold, Standing};
use kotev_domain::ids::{DeviceId, EventId};
use kotev_domain::org::{Actor, Role};
use kotev_domain::tender::Outcome;
use kotev_testkit::fixtures::{event, id};
use proptest::prelude::*;
use proptest::test_runner::RngSeed;

const SEQ: usize = 0;
const A2: usize = 1;
const AN: usize = 2;
const BM: usize = 3;
const X: usize = 6;

/// One step of a history: who acts, what it does, and three numbers its choices read.
#[derive(Debug, Clone, Copy)]
struct Step {
    who: u8,
    what: u8,
    a: u16,
    b: u16,
    c: u16,
}

fn steps(len: std::ops::Range<usize>) -> impl Strategy<Value = Vec<Step>> {
    prop::collection::vec(
        (0u8..8, any::<u8>(), any::<u16>(), any::<u16>(), any::<u16>()).prop_map(|(who, what, a, b, c)| Step {
            who,
            what,
            a,
            b,
            c,
        }),
        len,
    )
}

#[derive(Debug, Clone, Copy)]
enum Act {
    Sync,
    Doc,
    Checkpoint,
    Rotate,
    HandOver,
    TakeOver,
    Close,
    Request,
    Confirm,
    BadOrder,
    Reanchor,
}

/// A history as it was built: every event, each PC's view, and who the insider is.
struct History {
    w: Mini,
    actors: Vec<Actor>,
    views: Vec<BTreeSet<EventId>>,
    t: i64,
    missing: u64,
}

fn close() -> EventBody {
    EventBody::OutcomeRecorded(OutcomeRecorded { because: None, outcome: Outcome::Withdrawn, retention_days: 2 })
}

impl History {
    fn new() -> Self {
        let mut w = Mini::new();
        let roles = [
            Role::Authority,
            Role::Authority,
            Role::Authority,
            Role::BidManager,
            Role::DepartmentLead,
            Role::DepartmentLead,
            Role::DepartmentLead,
        ];
        let actors: Vec<Actor> = roles.into_iter().map(|role| w.dev(role)).collect();
        let c = w.create(&actors[BM], &actors[SEQ], (&actors[4], &actors[5]));
        let views = vec![BTreeSet::from([c]); actors.len()];
        Self { w, actors, views, t: 0, missing: 0 }
    }

    fn build(steps: &[Step], adversary: bool) -> Self {
        let mut h = Self::new();
        for step in steps {
            h.t += 1;
            let who = match step.who {
                0 | 1 => SEQ,
                2 => A2,
                3 => AN,
                4 => BM,
                5 => 4 + usize::from(step.a % 2),
                _ => X,
            };
            if who != X {
                h.honest(who, *step);
            } else if adversary {
                h.insider(*step);
            }
        }
        h
    }

    fn all(&self) -> Vec<EventId> {
        self.w.all()
    }

    fn of_kind(&self, view: &BTreeSet<EventId>, kind: impl Fn(&EventBody) -> bool) -> Vec<EventId> {
        view.iter().copied().filter(|n| kind(&self.w.event(*n).payload.body)).collect()
    }

    fn pick<T: Copy>(items: &[T], n: u16) -> Option<T> {
        (!items.is_empty()).then(|| items[usize::from(n) % items.len()])
    }

    fn honest(&mut self, who: usize, s: Step) {
        use Act::{BadOrder, Checkpoint, Close, Confirm, Doc, HandOver, Reanchor, Request, Rotate, Sync, TakeOver};
        let actor = self.actors[who];
        let view = self.views[who].clone();
        let fold = self.w.fold(view.iter().copied());
        let acts: &[Act] = match who {
            _ if fold.sequencer == Some(actor.device_id) => {
                &[Doc, Checkpoint, Rotate, HandOver, Close, Request, Request, BadOrder, Reanchor, Sync, Sync, Sync]
            }
            A2 | AN => &[TakeOver, Doc, Sync, Sync, Checkpoint, Doc],
            _ => &[Doc, Doc, Sync, Sync, Confirm],
        };
        let body = match acts[usize::from(s.what) % acts.len()] {
            Sync => {
                let from = usize::from(s.a) % self.actors.len();
                let theirs = self.views[from].clone();
                self.views[who].extend(theirs);
                return;
            }
            Doc => self.w.doc(1 + u8::try_from(s.b % 4).unwrap()),
            Checkpoint => checkpoint(),
            Rotate => {
                let epoch = fold.state.tender.as_ref().map_or(1, |t| t.key_epoch) + 1;
                // Prefer a device with a refused event in view: invariant 5 is about that removal.
                let refused: Vec<usize> = [X, 5, A2]
                    .into_iter()
                    .filter(|d| {
                        fold.rejected().any(|r| self.w.event(r.event_id).meta.device_id == self.actors[*d].device_id)
                    })
                    .collect();
                let held: Vec<usize> = [X, 5, A2]
                    .into_iter()
                    .filter(|d| view.iter().any(|n| self.w.event(*n).meta.device_id == self.actors[*d].device_id))
                    .collect();
                let out = Self::pick(&refused, s.b)
                    .or_else(|| Self::pick(&held, s.b))
                    .unwrap_or([X, 5, A2][usize::from(s.b) % 3]);
                EventBody::KeyEpochRotated(KeyEpochRotated {
                    new_epoch: epoch,
                    removed: [self.actors[out].device_id].into(),
                })
            }
            HandOver => hand_over(&self.actors[[A2, AN][usize::from(s.b) % 2]]),
            TakeOver => {
                let Some(from) = fold.sequencer.and_then(|d| self.actors.iter().find(|a| a.device_id == d).copied())
                else {
                    return;
                };
                let theirs: Vec<EventId> =
                    view.iter().copied().filter(|n| self.w.event(*n).meta.device_id == from.device_id).collect();
                // `keep` is none, an event of `from`, or any spine event, of an earlier tenure too.
                let keep = match s.c % 4 {
                    0 => None,
                    1 => Self::pick(&fold.spine, s.b),
                    _ => Self::pick(&theirs, s.b),
                };
                if let Ok(n) = self.w.draft(&actor, &view, take_over(&from, keep), self.t) {
                    self.w.set_attested(n);
                    self.views[who].insert(n);
                }
                return;
            }
            Close => close(),
            Request => shred(ShredReason::RetentionReached),
            Confirm => {
                // A PC confirms only after a pull: here, from the sequencer its view names.
                let from =
                    fold.sequencer.and_then(|d| self.actors.iter().position(|a| a.device_id == d)).unwrap_or(SEQ);
                let theirs = self.views[from].clone();
                self.views[who].extend(theirs);
                let view = self.views[who].clone();
                let requests = self.of_kind(&view, |b| matches!(b, EventBody::TenderShredRequested(_)));
                let Some(request) = Self::pick(&requests, s.b) else { return };
                confirm(request)
            }
            BadOrder => {
                // A sequencer whose software writes no `order`: the fold falls back and reports it.
                if let Some(n) = self.w.draft_without_order(&actor, &view, checkpoint(), self.t) {
                    self.views[who].insert(n);
                }
                return;
            }
            Reanchor => {
                self.reanchor(who, &fold);
                return;
            }
        };
        let view = self.views[who].clone();
        if let Ok(n) = self.w.draft(&actor, &view, body, self.t) {
            self.views[who].insert(n);
        }
    }

    /// Its last own spine event lost everywhere, as finding F9 has it, and the PC restored from a
    /// backup without it, the sequencer takes over from itself with the recovery key, keeping the
    /// spine tip it still holds.
    fn reanchor(&mut self, who: usize, fold: &Fold) {
        let actor = self.actors[who];
        let mut restored = self.views[who].clone();
        let last = fold.spine.last().copied().filter(|n| self.w.event(*n).meta.device_id == actor.device_id);
        if let Some(last) = last {
            if self.views.iter().enumerate().any(|(d, v)| d != who && v.contains(&last)) {
                return;
            }
            restored.remove(&last);
            self.w.events.remove(&last);
        }
        let tip = self.w.fold(restored.iter().copied()).spine.last().copied();
        let keep = tip.filter(|n| self.w.event(*n).meta.device_id == actor.device_id);
        if let Ok(n) = self.w.draft(&actor, &restored, take_over(&actor, keep), self.t) {
            self.w.set_attested(n);
            restored.insert(n);
            self.views[who] = restored;
        }
    }

    /// The insider knows every event, forks its own history, names events nobody holds and
    /// writes at any time it likes, before and after any removal.
    fn insider(&mut self, s: Step) {
        let x = self.actors[X];
        let all = self.all();
        let own: Vec<EventId> =
            all.iter().copied().filter(|n| self.w.event(*n).meta.device_id == x.device_id).collect();
        let own_prev = if s.a.is_multiple_of(3) { None } else { Self::pick(&own, s.a) };
        let mut after: Vec<EventId> =
            [s.b, s.c, s.a ^ s.b].iter().filter_map(|n| Self::pick(&all, *n)).take(1 + usize::from(s.c % 3)).collect();
        if s.c.is_multiple_of(7) {
            self.missing += 1;
            after.push(event(10_000 + self.missing));
        }
        let requests =
            self.of_kind(&all.iter().copied().collect(), |b| matches!(b, EventBody::TenderShredRequested(_)));
        let body = match s.what % 8 {
            0 | 7 => self.w.doc(1 + u8::try_from(s.b % 4).unwrap()),
            1 => checkpoint(),
            2 => close(),
            3 => take_over(&self.actors[SEQ], None),
            4 => rotate(2, &[&self.actors[4]]),
            5 => shred(ShredReason::RetentionReached),
            _ => Self::pick(&requests, s.b).map_or_else(checkpoint, confirm),
        };
        let at = self.t + i64::from(s.c % 300) - 150;
        let n = self.w.write(&x, &after, own_prev, body, at, false, false, |_| true);
        self.views[X].extend(all);
        self.views[X].insert(n);
    }

    /// The insider's further events, written into a finished history.
    fn insider_burst(&mut self, burst: &[Step]) -> Vec<EventId> {
        let before: BTreeSet<EventId> = self.all().into_iter().collect();
        for s in burst {
            self.t += 1;
            self.insider(*s);
        }
        self.all().into_iter().filter(|n| !before.contains(n)).collect()
    }
}

fn mask(all: &[EventId], bits: u64) -> Vec<EventId> {
    all.iter().enumerate().filter(|(i, _)| (bits >> (i % 64)) & 1 == 1).map(|(_, n)| *n).collect()
}

fn verdicts(fold: &Fold) -> BTreeMap<EventId, Result<(), kotev_domain::DomainError>> {
    fold.judged.iter().map(|j| (j.event_id, j.verdict.clone())).collect()
}

fn order(fold: &Fold) -> Vec<EventId> {
    fold.judged.iter().map(|j| j.event_id).collect()
}

fn is_final(fold: &Fold, n: EventId) -> bool {
    fold.verdict(n).is_some_and(|j| matches!(j.standing, Standing::Final { .. }))
}

/// Whether `a` and `b` are concurrent: neither in the other's past.
fn concurrent(w: &Mini, a: EventId, b: EventId) -> bool {
    a != b && !w.closure([a]).contains(&b) && !w.closure([b]).contains(&a)
}

fn changes(w: &Mini, set: &[EventId]) -> Vec<EventId> {
    set.iter()
        .copied()
        .filter(|n| matches!(w.event(*n).payload.body, EventBody::HandOver(_) | EventBody::TakeOver(_)))
        .collect()
}

/// Seeded, so every run checks the same histories; `PROPTEST_RNG_SEED` picks others.
fn cases() -> ProptestConfig {
    let mut config = ProptestConfig { cases: 48, failure_persistence: None, ..ProptestConfig::default() };
    if config.rng_seed == RngSeed::Random {
        config.rng_seed = RngSeed::Fixed(2026);
    }
    config
}

/// Invariant 1: any permutation, split and duplication of a set gives the same fold, and a PC
/// that purges on a part of it purges on the whole.
fn i1_convergence(history: &[Step], cut: u64) -> Result<(), TestCaseError> {
    let h = History::build(history, true);
    let all = h.all();
    let whole = h.w.fold(all.iter().copied());
    let mut shuffled: Vec<EventId> = all.iter().rev().copied().collect();
    shuffled.rotate_left(usize::try_from(cut % (all.len() as u64)).unwrap());
    shuffled.extend(all.iter().step_by(3));
    prop_assert_eq!(&h.w.fold(shuffled.iter().copied()), &whole);
    let mut held = BTreeSet::new();
    for chunk in shuffled.chunks(1 + usize::try_from(cut % 5).unwrap()) {
        held.extend(chunk);
        if h.w.fold(held.iter().copied()).shredded.is_some() {
            prop_assert!(whole.shredded.is_some(), "a part shredded and the whole did not");
        }
    }
    Ok(())
}

/// Invariant 2: More events never clear a shred.
fn i2_monotone_shred(history: &[Step], bits: &[u64]) -> Result<(), TestCaseError> {
    let h = History::build(history, true);
    let all = h.all();
    let whole = h.w.fold(all.iter().copied());
    let parts = bits.iter().map(|b| mask(&all, *b)).chain(h.views.iter().map(|v| v.iter().copied().collect()));
    for part in parts {
        let fold = h.w.fold(part.iter().copied());
        if fold.shredded.is_some() {
            prop_assert!(whole.shredded.is_some(), "a subset shredded, the superset not");
            let more: Vec<EventId> = part.iter().chain(all.iter().take(5)).copied().collect();
            prop_assert!(h.w.fold(more).shredded.is_some());
        }
    }
    Ok(())
}

/// Invariant 3: For a spine event with no change of sequencer or spine fork concurrent with it, the
/// order and verdicts of its past are the same in every superset.
fn i3_final_past(history: &[Step]) -> Result<(), TestCaseError> {
    let h = History::build(history, true);
    let all = h.all();
    let whole = h.w.fold(all.iter().copied());
    prop_assume!(whole.reports.anchor_forked.is_empty());
    for &a in &whole.spine {
        if changes(&h.w, &all).iter().any(|c| concurrent(&h.w, a, *c)) {
            continue;
        }
        let past = h.w.closure([a]);
        let own = h.w.fold(past.iter().copied());
        let in_past = |fold: &Fold| order(fold).into_iter().filter(|n| past.contains(n)).collect::<Vec<_>>();
        prop_assert_eq!(in_past(&own), in_past(&whole), "order of the past of a spine event changed");
        for n in &past {
            prop_assert_eq!(own.verdict(*n).map(|j| &j.verdict), whole.verdict(*n).map(|j| &j.verdict));
        }
    }
    Ok(())
}

/// Invariant 4: Events added by one non-sequencer PC never change a batch's verdicts or order, never
/// make a held event wait, and never move one of its own events ahead of another device's
/// Final or relied event.
fn i4_no_self_serving_choice(history: &[Step], burst: &[Step]) -> Result<(), TestCaseError> {
    let mut h = History::build(history, true);
    let x = h.actors[X].device_id;
    let s: Vec<EventId> = h.all();
    let fs = h.w.fold(s.iter().copied());
    prop_assume!(fs.waiting.iter().all(|n| h.w.event(*n).meta.device_id == x), "the additions unblock nothing");
    let added = h.insider_burst(burst);
    let ft = h.w.fold(s.iter().chain(&added).copied());
    for n in &s {
        prop_assert!(fs.waiting.contains(n) || !ft.waiting.contains(n), "a held event was made to wait");
        if is_final(&fs, *n) {
            prop_assert_eq!(fs.verdict(*n).map(|j| &j.verdict), ft.verdict(*n).map(|j| &j.verdict));
        }
    }
    let finals: Vec<EventId> = order(&fs).into_iter().filter(|n| is_final(&fs, *n)).collect();
    let kept: Vec<EventId> = order(&ft).into_iter().filter(|n| finals.contains(n)).collect();
    prop_assert_eq!(kept, finals.clone(), "order inside batches changed");

    let live: Vec<EventId> = order(&fs);
    let relied = |e: EventId| {
        let by = h.w.event(e).meta.device_id;
        live.iter().any(|j| {
            h.w.event(*j).meta.device_id != by && h.w.closure(h.w.event(*j).payload.after.iter().copied()).contains(&e)
        })
    };
    let protected: Vec<EventId> = live
        .iter()
        .copied()
        .filter(|e| h.w.event(*e).meta.device_id != x && (finals.contains(e) || relied(*e)))
        .collect();
    let ps: BTreeMap<EventId, usize> = order(&fs).into_iter().enumerate().map(|(i, n)| (n, i)).collect();
    let pt: BTreeMap<EventId, usize> = order(&ft).into_iter().enumerate().map(|(i, n)| (n, i)).collect();
    for e in &protected {
        prop_assert!(pt.contains_key(e), "another PC's protected event left the order");
    }
    for (xe, at) in pt.iter().filter(|(n, _)| h.w.event(**n).meta.device_id == x) {
        for e in &protected {
            let was_ahead = ps.get(xe).is_some_and(|before| before < &ps[e]);
            prop_assert!(*at > pt[e] || was_ahead, "the insider's event moved ahead of another PC's");
        }
    }
    Ok(())
}

/// Invariant 5: A removed device keeps exactly what the rotation's past holds, an ordinary refused
/// event of its own included, and, with no change of sequencer or spine fork concurrent with
/// the rotation (invariant 3's premise), each with the verdict it has there.
fn i5_removal_keeps_the_past(history: &[Step]) -> Result<(), TestCaseError> {
    let h = History::build(history, true);
    let all = h.all();
    let whole = h.w.fold(all.iter().copied());
    let settled = |r: EventId| {
        whole.reports.anchor_forked.is_empty() && !changes(&h.w, &all).iter().any(|c| concurrent(&h.w, r, *c))
    };
    // Walk the spine as the fold does: a rotation removes a device only if it is not the
    // sequencer then and no earlier rotation or take-over removed it.
    let mut out = BTreeSet::new();
    let mut cur = h.actors[SEQ].device_id;
    for &r in &whole.spine {
        let event = h.w.event(r);
        match &event.payload.body {
            EventBody::HandOver(hand_over) if hand_over.to != cur && !out.contains(&hand_over.to) => {
                cur = hand_over.to;
                continue;
            }
            EventBody::TakeOver(_) => {
                // `from` and, cutting back, every later sequencer leave: as the take-over's own fold says.
                out.extend(h.w.fold(h.w.closure([r])).state.removed_devices);
                cur = event.meta.device_id;
                continue;
            }
            _ => {}
        }
        let EventBody::KeyEpochRotated(rotation) = &event.payload.body else { continue };
        let past = h.w.closure([r]);
        let own = h.w.fold(past.iter().copied());
        for device in rotation.removed.iter().filter(|d| **d != cur && out.insert(**d)) {
            for n in past.iter().filter(|n| h.w.event(**n).meta.device_id == *device) {
                prop_assert!(!whole.removed.contains(n), "an event in the rotation's past was removed");
                if settled(r) {
                    prop_assert_eq!(own.verdict(*n).map(|j| &j.verdict), whole.verdict(*n).map(|j| &j.verdict));
                }
            }
        }
        for n in &past {
            prop_assert!(own.waiting.contains(n) || !whole.waiting.contains(n));
        }
    }
    Ok(())
}

/// Invariant 6: An event waits if and only if something in its past is missing, and with an honest
/// sequencer and honest syncing every honest event becomes Final.
fn i6_liveness(history: &[Step], bits: u64) -> Result<(), TestCaseError> {
    let h = History::build(history, true);
    let all = h.all();
    for part in [mask(&all, bits), mask(&all, !bits), all.clone()] {
        let held: BTreeSet<EventId> = part.iter().copied().collect();
        let fold = h.w.fold(part.iter().copied());
        for n in &part {
            let past = h.w.closure(h.w.event(*n).payload.after.iter().copied());
            prop_assert_eq!(fold.waiting.contains(n), !past.is_subset(&held), "waiting is not 'past missing'");
        }
    }

    let mut h = History::build(history, false);
    let everything: BTreeSet<EventId> = h.all().into_iter().collect();
    let sequencer = h.w.fold(everything.iter().copied()).sequencer.unwrap();
    let by = *h.actors.iter().find(|a| a.device_id == sequencer).unwrap();
    let epoch = h.w.fold(everything.iter().copied()).next_epoch(|_| false).unwrap_or(2);
    let last = EventBody::KeyEpochRotated(KeyEpochRotated { new_epoch: epoch, removed: BTreeSet::new() });
    h.t += 1;
    if h.w.draft(&by, &everything, last, h.t).is_err() {
        prop_assert!(h.w.fold(h.all()).shredded.is_some(), "an honest sequencer could not write");
        return Ok(());
    }
    let fold = h.w.fold(h.all());
    prop_assert!(fold.waiting.is_empty());
    for j in &fold.judged {
        prop_assert!(matches!(j.standing, Standing::Final { .. }), "an honest event never became Final");
    }
    Ok(())
}

/// Invariant 7: A refused event changes no other verdict: with any other refused body under its name,
/// every other event is judged the same.
fn i7_no_cascade(history: &[Step]) -> Result<(), TestCaseError> {
    let h = History::build(history, true);
    let all = h.all();
    let base = h.w.fold(all.iter().copied());
    let structural = |b: &EventBody| {
        matches!(
            b,
            EventBody::TenderCreated(_)
                | EventBody::KeyEpochRotated(_)
                | EventBody::HandOver(_)
                | EventBody::TakeOver(_)
                | EventBody::TenderShredRequested(_)
                | EventBody::ShredConfirmed(_)
        )
    };
    for rejection in base.rejected().filter(|r| !structural(&h.w.event(r.event_id).payload.body)) {
        let mut events: Vec<RecordedEvent> = all.iter().map(|n| h.w.event(*n).clone()).collect();
        if let Some(e) = events.iter_mut().find(|e| e.meta.event_id == rejection.event_id) {
            e.payload.body = EventBody::MissingItemRequested(MissingItemRequested { item_id: id(77_777) });
        }
        let swapped = Fold::of(&events);
        let mut a = verdicts(&base);
        let mut b = verdicts(&swapped);
        a.remove(&rejection.event_id);
        b.remove(&rejection.event_id);
        prop_assert_eq!(a, b, "a refused event changed another verdict");
    }
    Ok(())
}

/// Invariant 8: One name, one content: copies of a name differ at most in whether `open` saw the
/// attestation, and the fold does not depend on which copy came first.
fn i8_one_name_one_content(history: &[Step]) -> Result<(), TestCaseError> {
    let h = History::build(history, true);
    let mut events: Vec<RecordedEvent> = h.all().iter().map(|n| h.w.event(*n).clone()).collect();
    let contents: BTreeSet<String> =
        events.iter().map(|e| format!("{:?}{:?}", e.meta.workpack_id, e.payload)).collect();
    prop_assert_eq!(contents.len(), events.len(), "two events share a content");
    let whole = Fold::of(&events);
    let copies: Vec<RecordedEvent> = events
        .iter()
        .map(|e| RecordedEvent {
            attestation: e.attestation.xor(Some(kotev_testkit::fixtures::attestation())),
            ..e.clone()
        })
        .collect();
    let first = Fold::of(copies.iter().chain(&events));
    events.extend(copies);
    let last = Fold::of(&events);
    prop_assert_eq!(&first, &last);
    let merged: Vec<RecordedEvent> = h
        .all()
        .iter()
        .map(|n| RecordedEvent { attestation: Some(kotev_testkit::fixtures::attestation()), ..h.w.event(*n).clone() })
        .collect();
    prop_assert_eq!(&first, &Fold::of(&merged));
    prop_assert_eq!(whole.judged.len(), first.judged.len());
    Ok(())
}

/// Invariant 9: Link visits stay under a fixed multiple of events times 64.
fn i9_cost(history: &[Step]) -> Result<(), TestCaseError> {
    let h = History::build(history, true);
    let fold = h.w.fold(h.all());
    let bound = 4 * 64 * u64::try_from(h.all().len()).unwrap();
    prop_assert!(fold.link_visits <= bound, "{} link visits for {} events", fold.link_visits, h.all().len());
    Ok(())
}

/// Invariant 10: An attested take-over that is valid in its own past wins, whatever hand-over is
/// concurrent with it, when it is the only take-over and the spine does not fork.
fn i10_an_attested_take_over_wins(history: &[Step]) -> Result<(), TestCaseError> {
    let h = History::build(history, true);
    let all = h.all();
    let whole = h.w.fold(all.iter().copied());
    let take_overs: Vec<EventId> = all
        .iter()
        .copied()
        .filter(|n| matches!(h.w.event(*n).payload.body, EventBody::TakeOver(_)) && h.w.event(*n).attested())
        .collect();
    prop_assume!(take_overs.len() == 1 && whole.reports.anchor_forked.is_empty());
    let t = take_overs[0];
    prop_assume!(!whole.waiting.contains(&t));
    let own = h.w.fold(h.w.closure([t]));
    prop_assume!(own.spine.contains(&t));
    prop_assert!(whole.spine.contains(&t), "a valid attested take-over did not win");
    Ok(())
}

/// Succession (findings F2, F3 and F9 of the unit 2b review): a take-over on the spine, with no
/// change of sequencer concurrent with it and no spine fork, removes every spine event its own
/// past has after `keep`, whichever tenure `keep` is in, its own writer's included, and in its own
/// fold its writer is the sequencer and not removed.
fn i11_a_take_over_cuts_everything_after_keep(history: &[Step]) -> Result<(), TestCaseError> {
    let h = History::build(history, true);
    let all = h.all();
    let whole = h.w.fold(all.iter().copied());
    prop_assume!(whole.reports.anchor_forked.is_empty());
    for &t in &whole.spine {
        let EventBody::TakeOver(take_over) = &h.w.event(t).payload.body else { continue };
        if changes(&h.w, &all).iter().any(|c| concurrent(&h.w, t, *c)) {
            continue;
        }
        let before = h.w.fold(h.w.closure([t]).into_iter().filter(|n| *n != t));
        let Some(p) = take_over.keep.and_then(|k| before.spine.iter().position(|s| *s == k)) else { continue };
        if !before.reports.anchor_forked.is_empty() {
            continue;
        }
        for s in &before.spine[p + 1..] {
            prop_assert!(whole.removed.contains(s), "a spine event after `keep` was not cut");
        }
        let own = h.w.fold(h.w.closure([t]));
        let writer = h.w.event(t).meta.device_id;
        if own.spine.last() == Some(&t) {
            prop_assert!(!own.state.removed_devices.contains(&writer), "the take-over removed its own writer");
            prop_assert_eq!(own.sequencer, Some(writer));
        }
    }
    Ok(())
}

/// Every event has exactly one verdict: judged once, removed, or waiting. No removed event is
/// on the spine and no removed device is the sequencer.
fn one_verdict_each(history: &[Step]) -> Result<(), TestCaseError> {
    let h = History::build(history, true);
    let all = h.all();
    let fold = h.w.fold(all.iter().copied());
    let mut judged = BTreeSet::new();
    for j in &fold.judged {
        prop_assert!(judged.insert(j.event_id), "an event was judged twice");
        prop_assert!(!fold.removed.contains(&j.event_id) && !fold.waiting.contains(&j.event_id));
    }
    for n in &all {
        let places = [judged.contains(n), fold.removed.contains(n), fold.waiting.contains(n)];
        prop_assert_eq!(places.iter().filter(|p| **p).count(), 1, "an event has no verdict or two");
    }
    prop_assert!(fold.spine.iter().all(|n| !fold.removed.contains(n)), "a removed event is on the spine");
    prop_assert!(fold.sequencer.is_none_or(|s| !fold.state.removed_devices.contains(&s)), "a removed sequencer");
    Ok(())
}

/// Liveness against a flood: whatever one insider adds, more heads than a draft can name
/// included, the honest sequencer's next spine event has every other device's held event in
/// its past.
fn a_flood_never_keeps_others_out_of_the_next_batch(history: &[Step], flood: &[Step]) -> Result<(), TestCaseError> {
    let mut h = History::build(history, true);
    let x = h.actors[X].device_id;
    // Each flood event names one other device's event and nothing of its own, so each is a head.
    let others: Vec<EventId> = h.all().into_iter().filter(|n| h.w.event(*n).meta.device_id != x).collect();
    for s in flood.iter().cycle().take(80) {
        let target = History::pick(&others, s.a).unwrap();
        h.w.ev(&h.actors[X], &[target], None, checkpoint(), h.t + i64::from(s.b % 5));
    }
    let everything: BTreeSet<EventId> = h.all().into_iter().collect();
    let fold = h.w.fold(everything.iter().copied());
    let Some(by) = fold.sequencer.and_then(|d| h.actors.iter().find(|a| a.device_id == d).copied()) else {
        return Err(TestCaseError::reject("no sequencer"));
    };
    let epoch = fold.state.tender.as_ref().map_or(1, |t| t.key_epoch) + 1;
    let next = EventBody::KeyEpochRotated(KeyEpochRotated { new_epoch: epoch, removed: BTreeSet::new() });
    h.t += 1;
    let Ok(k) = h.w.draft(&by, &everything, next, h.t) else {
        return Err(TestCaseError::reject("the sequencer cannot write"));
    };
    let past = h.w.closure([k]);
    for j in fold.judged.iter().filter(|j| h.w.event(j.event_id).meta.device_id != x) {
        prop_assert!(past.contains(&j.event_id), "another device's event is not in the next batch");
    }
    Ok(())
}

proptest! {
    #![proptest_config(cases())]

    #[test]
    fn i1_convergence_holds(history in steps(8..36), cut in any::<u64>()) {
        i1_convergence(&history, cut)?;
    }

    #[test]
    fn i2_monotone_shred_holds(history in steps(8..36), bits in prop::collection::vec(any::<u64>(), 4)) {
        i2_monotone_shred(&history, &bits)?;
    }

    #[test]
    fn i3_final_past_holds(history in steps(8..36)) {
        i3_final_past(&history)?;
    }

    #[test]
    fn i4_no_self_serving_choice_holds(history in steps(8..36), burst in steps(1..5)) {
        i4_no_self_serving_choice(&history, &burst)?;
    }

    #[test]
    fn i5_removal_keeps_the_past_holds(history in steps(8..36)) {
        i5_removal_keeps_the_past(&history)?;
    }

    #[test]
    fn i6_liveness_holds(history in steps(8..36), bits in any::<u64>()) {
        i6_liveness(&history, bits)?;
    }

    #[test]
    fn i7_no_cascade_holds(history in steps(8..36)) {
        i7_no_cascade(&history)?;
    }

    #[test]
    fn i8_one_name_one_content_holds(history in steps(8..36)) {
        i8_one_name_one_content(&history)?;
    }

    #[test]
    fn i9_cost_holds(history in steps(8..36)) {
        i9_cost(&history)?;
    }

    #[test]
    fn i10_an_attested_take_over_wins_holds(history in steps(8..36)) {
        i10_an_attested_take_over_wins(&history)?;
    }

    #[test]
    fn i11_a_take_over_cuts_everything_after_keep_holds(history in steps(8..36)) {
        i11_a_take_over_cuts_everything_after_keep(&history)?;
    }

    #[test]
    fn every_event_has_exactly_one_verdict(history in steps(8..36)) {
        one_verdict_each(&history)?;
    }

    #[test]
    fn a_flood_never_keeps_others_out_of_the_next_batch_holds(history in steps(8..36), flood in steps(4..12)) {
        a_flood_never_keeps_others_out_of_the_next_batch(&history, &flood)?;
    }
}

/// Guards the generator: the shapes each property needs do occur.
#[test]
fn the_generated_histories_reach_every_shape_the_properties_need() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;

    let mut runner = TestRunner::deterministic();
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for _ in 0..200 {
        let history = steps(8..36).new_tree(&mut runner).unwrap().current();
        let h = History::build(&history, true);
        let fold = h.w.fold(h.all());
        let x = h.actors[X].device_id;
        let mut count = |shape, hit: bool| *seen.entry(shape).or_default() += usize::from(hit);
        count("waiting", !fold.waiting.is_empty());
        count("removed", !fold.removed.is_empty());
        count("forked insider", fold.reports.forked.contains_key(&x));
        count(
            "rotation on the spine",
            fold.spine.iter().any(|n| matches!(h.w.event(*n).payload.body, EventBody::KeyEpochRotated(_))),
        );
        count(
            "hand-over on the spine",
            fold.spine.iter().any(|n| matches!(h.w.event(*n).payload.body, EventBody::HandOver(_))),
        );
        count(
            "take-over on the spine",
            fold.spine.iter().any(|n| matches!(h.w.event(*n).payload.body, EventBody::TakeOver(_))),
        );
        count(
            "take-over cutting back across a tenure",
            fold.reports.spine_cut.values().any(|cut| {
                cut.iter()
                    .any(|n| matches!(h.w.event(*n).payload.body, EventBody::HandOver(_) | EventBody::TakeOver(_)))
            }),
        );
        count(
            "take-over from itself on the spine",
            fold.spine.iter().any(|n| {
                matches!(&h.w.event(*n).payload.body, EventBody::TakeOver(t) if t.from == h.w.event(*n).meta.device_id)
            }),
        );
        count("order invalid", !fold.reports.order_invalid.is_empty());
        count("shredded", fold.shredded.is_some());
        count("refused", fold.rejected().next().is_some());
        count("removed device with a refused event in the rotation's past", {
            let removed: BTreeSet<DeviceId> = fold.state.removed_devices.clone();
            fold.rejected()
                .any(|r| removed.contains(&h.w.event(r.event_id).meta.device_id) && !fold.removed.contains(&r.event_id))
        });
    }
    let missing: Vec<_> = seen.iter().filter(|(_, n)| **n == 0).map(|(s, _)| *s).collect();
    assert!(missing.is_empty(), "never generated: {missing:?} (counts {seen:?})");
}

/// Invariant 9, storms: a confirmation storm and a take-over storm stay near linear.
#[test]
fn i9_a_confirmation_storm_and_a_take_over_storm_stay_near_linear() {
    let mut costs = Vec::new();
    for k in [50u64, 200] {
        let mut w = Mini::new();
        let (seq, bm) = (w.dev(Role::Authority), w.dev(Role::BidManager));
        let c = w.create(&bm, &seq, (&bm, &bm));
        let o = w.seq(&seq, &[c], None, close(), 1);
        let q = w.seq(&seq, &[o], Some(o), shred(ShredReason::RetentionReached), 10);
        let confirmers: Vec<Actor> = (0..k).map(|_| w.dev(Role::DepartmentLead)).collect();
        for by in &confirmers {
            w.ev(by, &[q], None, confirm(q), 1);
        }
        let successors: Vec<Actor> = (0..k).map(|_| w.dev(Role::Authority)).collect();
        for by in &successors {
            w.write(by, &[o], None, take_over(&seq, Some(o)), 2, false, true, |_| true);
        }
        let n = u64::try_from(w.all().len()).unwrap();
        let started = Instant::now();
        let fold = w.fold(w.all());
        let seconds = started.elapsed().as_secs_f64();
        assert!(fold.link_visits <= 4 * 64 * n, "{} link visits for {n} events", fold.link_visits);
        eprintln!(
            "storm of {k} confirmations and {k} take-overs: {n} events, {} link visits, {seconds:.3} s",
            fold.link_visits
        );
        costs.push((n, fold.link_visits));
    }
    let ((n1, v1), (n2, v2)) = (costs[0], costs[1]);
    assert!(v2 * n1 <= 2 * v1 * n2, "link visits grew faster than the events: {v1} for {n1}, {v2} for {n2}");
}

/// Invariant 9, finding C1 of the review of ADR-0044: a thief holding the sequencer and a puppet
/// Authority hand the role back and forth, one hand-over of the thief has a sibling, so the spine
/// forks, and each has a second root event, so neither is one own chain. The succession report
/// walks the past of every change of sequencer; it stops at half the bound and says so, and the
/// successors of a forked or re-rooted chain are found by search, so the cost stays linear. The
/// same holds after the honest take-over, when the removed pair goes on writing.
#[test]
fn i9_a_fork_and_a_second_root_keep_a_hand_over_storm_within_the_cost_bound() {
    for after_take_over in [false, true] {
        let mut costs = Vec::new();
        for h in [125usize, 500] {
            let mut w = Mini::new();
            let (a1, p, a2) = (w.dev(Role::Authority), w.dev(Role::Authority), w.dev(Role::Authority));
            let bm = w.dev(Role::BidManager);
            let c = w.create(&bm, &a1, (&bm, &bm));
            let keep = w.ev(&a1, &[c], None, checkpoint(), 1);
            if after_take_over {
                let t = w.write(&a2, &[keep], None, take_over(&a1, Some(keep)), 3, false, true, |_| true);
                w.ev(&a2, &[t], Some(t), checkpoint(), 4);
            }
            w.ev(&a1, &[c], None, checkpoint(), 1);
            w.ev(&p, &[c], None, checkpoint(), 1);
            let devs = [&a1, &p];
            let (mut own, mut last) = ([Some(keep), None], keep);
            for k in 0..h {
                let who = k % 2;
                let e = w.ev(devs[who], &[last], own[who], hand_over(devs[1 - who]), 5);
                if k == 0 && !after_take_over {
                    w.ev(&a1, &[keep], Some(keep), checkpoint(), 5);
                }
                (own[who], last) = (Some(e), e);
            }
            if !after_take_over {
                let other = 1 - (h % 2);
                for _ in 0..h {
                    let e = w.ev(devs[other], &[last], own[other], hand_over(devs[h % 2]), 5);
                    own[other] = Some(e);
                }
            }
            let n = u64::try_from(w.all().len()).unwrap();
            let fold = w.fold(w.all());
            assert!(fold.link_visits <= 4 * 64 * n, "{} link visits for {n} events", fold.link_visits);
            assert_eq!(fold.sequencer == Some(a2.device_id), after_take_over);
            costs.push((n, fold.link_visits, fold.reports.succession_unchecked.len()));
        }
        let ((n1, v1, _), (n2, v2, unchecked)) = (costs[0], costs[1]);
        assert!(v2 * n1 <= 2 * v1 * n2, "link visits grew faster than the events: {v1} for {n1}, {v2} for {n2}");
        assert!(unchecked > 0, "the report of {n2} events lists the changes it did not check");
    }
}

/// The cap on the succession report cannot hide a real conflict (ADR-0048). Two successors take
/// over from the stolen sequencer at once, after a long run of the team's documents, and the
/// removed thief and its puppet write a flood of hand-overs from its last event, all before the
/// losing take-over in causal order. Attested take-overs are checked first and always, so the
/// losing one is reported though the flood exhausts the budget. The changes left unchecked are
/// named, so a longer flood raises the report again, and every order of the events gives the
/// same report.
#[test]
fn a_flood_of_hand_overs_before_a_concurrent_take_over_cannot_keep_it_out_of_the_report() {
    let build = |flood: usize| {
        let mut w = Mini::new();
        let (a1, p, a2, a3) =
            (w.dev(Role::Authority), w.dev(Role::Authority), w.dev(Role::Authority), w.dev(Role::Authority));
        let bm = w.dev(Role::BidManager);
        let c = w.create(&bm, &a1, (&bm, &bm));
        let keep = w.ev(&a1, &[c], None, checkpoint(), 1);
        let (mut tip, mut own) = (keep, None);
        for k in 0..600 {
            let d = w.doc(u8::try_from(k % 200).unwrap());
            tip = w.ev(&bm, &[tip], own, d, 2);
            own = Some(tip);
        }
        let x = w.write(&a2, &[tip], None, take_over(&a1, Some(keep)), 3, false, true, |_| true);
        let y = w.write(&a3, &[tip], None, take_over(&a1, Some(keep)), 3, false, true, |_| true);
        let (mut mine, mut last) = ([Some(keep), None], keep);
        let devs = [&a1, &p];
        for k in 0..flood {
            let who = k % 2;
            last = w.ev(devs[who], &[last], mine[who], hand_over(devs[1 - who]), 2);
            mine[who] = Some(last);
        }
        (w, x.max(y))
    };
    let (w, losing) = build(700);
    let fold = w.fold(w.all());
    assert!(!fold.reports.succession_unchecked.is_empty(), "the flood exhausts the budget");
    assert!(fold.reports.succession_conflict.contains_key(&losing), "the losing take-over is reported");
    let n = u64::try_from(w.all().len()).unwrap();
    assert!(fold.link_visits <= 4 * 64 * n, "{} link visits for {n} events", fold.link_visits);
    let reversed: Vec<EventId> = w.all().into_iter().rev().collect();
    assert_eq!(w.fold(reversed).reports, fold.reports, "every order gives the same report and the same cut");

    let (longer, _) = build(800);
    let after = longer.fold(longer.all());
    let raised = after.reports.new_since(&fold.reports).succession_unchecked;
    assert!(!raised.is_empty(), "a longer flood names changes the earlier report did not");
}

/// The cap checks the changes of devices the spine did not remove before those of removed devices
/// (ADR-0048).
#[test]
fn a_flood_by_removed_devices_cannot_keep_a_losing_hand_over_of_a_device_not_removed_out_of_the_report() {
    let mut w = Mini::new();
    let (a1, p, a2, a3, a4) = (
        w.dev(Role::Authority),
        w.dev(Role::Authority),
        w.dev(Role::Authority),
        w.dev(Role::Authority),
        w.dev(Role::Authority),
    );
    let bm = w.dev(Role::BidManager);
    let c = w.create(&bm, &a1, (&bm, &bm));
    let keep = w.ev(&a1, &[c], None, checkpoint(), 1);
    let (mut tip, mut own) = (keep, None);
    for k in 0..600 {
        let d = w.doc(u8::try_from(k % 200).unwrap());
        tip = w.ev(&bm, &[tip], own, d, 2);
        own = Some(tip);
    }
    let x = w.write(&a2, &[tip], None, take_over_removing(&a1, Some(keep), &[&p]), 3, false, true, |_| true);
    let (mut mine, mut last) = ([Some(keep), None], keep);
    let devs = [&a1, &p];
    for k in 0..700 {
        let who = k % 2;
        last = w.ev(devs[who], &[last], mine[who], hand_over(devs[1 - who]), 2);
        mine[who] = Some(last);
    }
    let won = w.ev(&a2, &[x], Some(x), hand_over(&a3), 4);
    let losing = w.ev(&a2, &[x, last], Some(x), hand_over(&a4), 4);
    let d = w.doc(200);
    w.ev(&bm, &[won], own, d, 5);

    let fold = w.fold(w.all());
    assert_eq!(fold.sequencer, Some(a3.device_id), "the branch the team built on wins");
    assert!(!fold.reports.succession_unchecked.is_empty(), "the flood exhausts the budget");
    assert!(fold.reports.succession_conflict.contains_key(&losing), "the losing hand-over is reported");
}

/// Invariant 9, finding 6 of the second review: a thief holding the sequencer forks off many
/// retention requests nobody confirms, and a take-over removes them. Such a request can never
/// be final, so its past is never folded again: the link visits, sub-folds counted, stay linear.
#[test]
fn i9_a_storm_of_requests_nobody_confirmed_is_never_folded_again() {
    let mut costs = Vec::new();
    for k in [20u64, 80] {
        let mut w = Mini::new();
        let (seq, a2, bm) = (w.dev(Role::Authority), w.dev(Role::Authority), w.dev(Role::BidManager));
        let c = w.create(&bm, &seq, (&bm, &bm));
        let mut tip = c;
        for t in 0..600 {
            let d = w.doc(u8::try_from(t % 200).unwrap());
            let e = w.ev(&bm, &[tip], None, d, 1);
            tip = w.ev(&seq, &[e], (tip != c).then_some(tip), checkpoint(), 1);
        }
        let o = w.ev(&seq, &[tip], Some(tip), close(), 1);
        for _ in 0..k {
            w.ev(&seq, &[o], Some(o), shred(ShredReason::RetentionReached), 10);
        }
        w.write(&a2, &[o], None, take_over(&seq, Some(o)), 11, false, true, |_| true);
        let n = u64::try_from(w.all().len()).unwrap();
        let fold = w.fold(w.all());
        assert_eq!(fold.sequencer, Some(a2.device_id));
        assert!(fold.link_visits <= 4 * 64 * n, "{} link visits for {n} events", fold.link_visits);
        costs.push((n, fold.link_visits));
    }
    let ((n1, v1), (n2, v2)) = (costs[0], costs[1]);
    assert!(v2 * n1 <= 2 * v1 * n2, "link visits grew faster than the events: {v1} for {n1}, {v2} for {n2}");
}

/// Invariant 9: a retention request that a confirmation could make final folds its own past
/// once, and `link_visits` shows that work: a storm of such requests is visible to the metric.
#[test]
fn i9_each_request_a_confirmation_could_make_final_is_folded_once_and_counted() {
    let k = 20u64;
    let mut w = Mini::new();
    let (seq, bm) = (w.dev(Role::Authority), w.dev(Role::BidManager));
    let c = w.create(&bm, &seq, (&bm, &bm));
    let mut tip = c;
    for t in 0..300 {
        let d = w.doc(u8::try_from(t % 200).unwrap());
        let e = w.ev(&bm, &[tip], None, d, 1);
        tip = w.ev(&seq, &[e], (tip != c).then_some(tip), checkpoint(), 1);
    }
    let o = w.ev(&seq, &[tip], Some(tip), close(), 1);
    let past = u64::try_from(w.all().len()).unwrap();
    let requests: Vec<EventId> =
        (0..k).map(|_| w.ev(&seq, &[o], Some(o), shred(ShredReason::RetentionReached), 10)).collect();
    let alone = w.fold(w.all());
    for r in &requests {
        w.ev(&bm, &[*r], None, confirm(*r), 2);
    }
    let fold = w.fold(w.all());
    assert!(fold.shredded.is_none(), "every confirmation is written before retention");
    assert!(
        fold.link_visits >= alone.link_visits + k * past,
        "{} link visits with {k} folds of a {past}-event past, {} without",
        fold.link_visits,
        alone.link_visits
    );
}

/// The deep variant: every invariant over many more histories. Run with `--ignored`.
#[test]
#[ignore = "slow: thousands of generated histories per invariant"]
fn deep_every_invariant_over_many_histories() {
    use proptest::test_runner::{Config, TestRunner};

    // A history a premise does not fit is not a failure here.
    let fits = |checked: Result<(), TestCaseError>| match checked {
        Err(TestCaseError::Reject(_)) => Ok(()),
        other => other,
    };
    let config = Config { cases: 2_000, failure_persistence: None, rng_seed: RngSeed::Fixed(42), ..Config::default() };
    let inputs = (steps(8..48), steps(1..5), any::<u64>(), prop::collection::vec(any::<u64>(), 4));
    TestRunner::new(config)
        .run(&inputs, |(history, burst, cut, bits)| {
            fits(i1_convergence(&history, cut))?;
            fits(i2_monotone_shred(&history, &bits))?;
            fits(i3_final_past(&history))?;
            fits(i4_no_self_serving_choice(&history, &burst))?;
            fits(i5_removal_keeps_the_past(&history))?;
            fits(i6_liveness(&history, cut))?;
            fits(i7_no_cascade(&history))?;
            fits(i8_one_name_one_content(&history))?;
            fits(i9_cost(&history))?;
            fits(i10_an_attested_take_over_wins(&history))?;
            fits(i11_a_take_over_cuts_everything_after_keep(&history))?;
            fits(one_verdict_each(&history))?;
            fits(a_flood_never_keeps_others_out_of_the_next_batch(&history, &burst))
        })
        .unwrap();
}

/// ADR-0048: the succession report's budget counts only the report's own walks. The sequencer's
/// chain forks at each of 150 steps, which costs the fold's own walk a pass over every event per
/// fork, more than half the bound; the team's member holds the branch the spine follows. The last
/// losing branch is a hand-over its own past accepts, and the report still checks and lists it.
#[test]
fn the_folds_own_work_never_eats_the_succession_reports_budget() {
    let mut w = Mini::new();
    let (seq, other, bm) = (w.dev(Role::Authority), w.dev(Role::Authority), w.dev(Role::BidManager));
    let c = w.create(&bm, &seq, (&bm, &bm));
    let mut tip = w.ev(&seq, &[c], None, checkpoint(), 1);
    let mut losing = tip;
    for k in 0..150 {
        let last = k == 149;
        let kept = w.ev(&seq, &[tip], Some(tip), checkpoint(), 2);
        let body = if last { hand_over(&other) } else { checkpoint() };
        losing = w.ev(&seq, &[tip], Some(tip), body, 2);
        w.ev(&bm, &[kept], None, checkpoint(), 2);
        tip = kept;
    }
    let fold = w.fold(w.all());
    let n = u64::try_from(w.all().len()).unwrap();
    assert!(fold.link_visits > 2 * 64 * n, "control: the fold's own work passes half the bound");
    assert!(fold.reports.succession_conflict.contains_key(&losing), "the losing hand-over is listed");
    assert!(fold.reports.succession_unchecked.is_empty());
}
