//! Hand-built event sets for the fold tests: any device writes any statement with any links,
//! as a modified client can, and the sequencer's `order` is the honest one when asked.
#![allow(dead_code, unreachable_pub, reason = "each test file uses part of this")]
#![allow(clippy::panic, clippy::needless_pass_by_value, reason = "test support: a panic is a failed test")]

use std::collections::{BTreeMap, BTreeSet};

use kotev_domain::event::{
    CriticalFlagSet, Draft, EventBody, HandOver, KeyEpochRotated, OutcomeRecorded, RULES_VERSION, RecordedEvent,
    RequirementsExtracted, SectionSeed, ShredConfirmed, ShredReason, TakeOver, TenderCreated, TenderShredRequested,
};
use kotev_domain::fold::{Fold, Standing};
use kotev_domain::ids::{DocId, EventId, ReqId, Salt, WorkpackId};
use kotev_domain::org::{Actor, Department, Role};
use kotev_domain::tender::{DocKind, Outcome, ReadabilityReport};
use kotev_domain::time::UtcMillis;
use kotev_testkit::fixtures::{id, sha, text, ts};
use kotev_testkit::{ReqSpec, World};

/// One time unit of the model is one day here, so retention reads in days.
pub const DAY: i64 = 86_400_000;
/// The model's retention, in days.
pub const RETENTION: u32 = 50;

#[derive(Debug, Clone)]
pub struct Mini {
    names: World,
    pub events: BTreeMap<EventId, RecordedEvent>,
    devices: u64,
    salts: u128,
    docs: BTreeMap<u8, DocId>,
}

impl Default for Mini {
    fn default() -> Self {
        Self::new()
    }
}

impl Mini {
    pub fn new() -> Self {
        Self { names: World::new(), events: BTreeMap::new(), devices: 0, salts: 0, docs: BTreeMap::new() }
    }

    pub fn workpack_id(&self) -> WorkpackId {
        self.names.workpack_id
    }

    /// A new device with its own key, in order, so device IDs sort as they are made.
    pub fn dev(&mut self, role: Role) -> Actor {
        self.devices += 1;
        Actor { key_id: id(3_000 + self.devices), device_id: id(2_000 + self.devices), role }
    }

    pub fn at(t: i64) -> UtcMillis {
        UtcMillis::new(ts("2027-01-10T09:00:00Z").get() + t * DAY).unwrap()
    }

    /// The creation event, written by `by`, naming `sequencer` and two sections owned by `owners`.
    pub fn create(&mut self, by: &Actor, sequencer: &Actor, owners: (&Actor, &Actor)) -> EventId {
        self.create_at(by, sequencer, owners, 0)
    }

    pub fn create_at(&mut self, by: &Actor, sequencer: &Actor, owners: (&Actor, &Actor), t: i64) -> EventId {
        let body = EventBody::TenderCreated(TenderCreated {
            org_id: id(71),
            title: text("Tender"),
            buyer: None,
            reference_no: None,
            jurisdiction: None,
            sequencer: sequencer.device_id,
            sections: vec![
                SectionSeed { section_id: id(60), department: Department::Hse, owner_key_id: owners.0.key_id },
                SectionSeed { section_id: id(61), department: Department::Finance, owner_key_id: owners.1.key_id },
            ],
        });
        let payload = self.payload(by, &[], None, body, t, Vec::new());
        let event =
            self.names.name(Draft { workpack_id: WorkpackId::ZERO, key_epoch: 1, device_id: by.device_id, payload });
        self.names.workpack_id = event.meta.workpack_id;
        self.keep(event)
    }

    /// An ordinary statement: no `order`.
    pub fn ev(&mut self, by: &Actor, after: &[EventId], own_prev: Option<EventId>, body: EventBody, t: i64) -> EventId {
        self.write(by, after, own_prev, body, t, false, false, |_| true)
    }

    /// A statement with the honest sequencer's `order` for the batch it would close.
    pub fn seq(
        &mut self,
        by: &Actor,
        after: &[EventId],
        own_prev: Option<EventId>,
        body: EventBody,
        t: i64,
    ) -> EventId {
        self.write(by, after, own_prev, body, t, true, false, |_| true)
    }

    /// A spine-shaped statement with exactly this `order`, valid or not.
    pub fn seq_with(
        &mut self,
        by: &Actor,
        after: &[EventId],
        own_prev: Option<EventId>,
        body: EventBody,
        t: i64,
        order: Vec<EventId>,
    ) -> EventId {
        let payload = self.payload(by, after, own_prev, body, t, order);
        let event = self.names.sign(by.device_id, payload);
        self.keep(event)
    }

    /// Any statement, its salt ground until its name meets `cond`, as an attacker can grind.
    #[allow(clippy::too_many_arguments, reason = "every part of a statement is the test's to choose")]
    pub fn write(
        &mut self,
        by: &Actor,
        after: &[EventId],
        own_prev: Option<EventId>,
        body: EventBody,
        t: i64,
        auto_order: bool,
        attested: bool,
        cond: impl Fn(EventId) -> bool,
    ) -> EventId {
        let links: BTreeSet<EventId> = after.iter().copied().chain(own_prev).collect();
        let order = if auto_order { self.honest_order(&links) } else { Vec::new() };
        for _ in 0..200_000 {
            let payload = self.payload(by, after, own_prev, body.clone(), t, order.clone());
            let mut event = self.names.sign(by.device_id, payload);
            if cond(event.meta.event_id) {
                event.attestation = attested.then(kotev_testkit::fixtures::attestation);
                return self.keep(event);
            }
        }
        panic!("no salt met the condition");
    }

    fn payload(
        &mut self,
        by: &Actor,
        after: &[EventId],
        own_prev: Option<EventId>,
        body: EventBody,
        t: i64,
        order: Vec<EventId>,
    ) -> kotev_domain::event::EventPayload {
        self.salts += 1;
        kotev_domain::event::EventPayload {
            rules: RULES_VERSION,
            salt: Salt::from_bytes(self.salts.to_be_bytes()),
            author_key_id: by.key_id,
            office: by.role,
            own_prev,
            after: after.iter().copied().chain(own_prev).collect(),
            written_at: Self::at(t),
            order,
            key_commitment: None,
            body,
        }
    }

    fn keep(&mut self, event: RecordedEvent) -> EventId {
        let event_id = event.meta.event_id;
        self.events.insert(event_id, event);
        event_id
    }

    /// What `by`'s honest software writes after holding exactly `view`: the domain's own draft.
    pub fn draft(
        &mut self,
        by: &Actor,
        view: &BTreeSet<EventId>,
        body: EventBody,
        t: i64,
    ) -> Result<EventId, kotev_domain::DomainError> {
        self.salts += 1;
        let fold = self.fold(view.iter().copied());
        let draft =
            fold.draft(self.workpack_id(), by, Self::at(t), Salt::from_bytes(self.salts.to_be_bytes()), body)?;
        let event = self.names.name(draft);
        Ok(self.keep(event))
    }

    /// What `by`'s software writes after holding `view` when it leaves `order` out.
    pub fn draft_without_order(
        &mut self,
        by: &Actor,
        view: &BTreeSet<EventId>,
        body: EventBody,
        t: i64,
    ) -> Option<EventId> {
        self.salts += 1;
        let fold = self.fold(view.iter().copied());
        let mut draft =
            fold.draft(self.workpack_id(), by, Self::at(t), Salt::from_bytes(self.salts.to_be_bytes()), body).ok()?;
        draft.payload.order.clear();
        let event = self.names.name(draft);
        Some(self.keep(event))
    }

    /// What an honest sequencer lists: the provisional order of the fold of the new event's
    /// past, cut to that past.
    pub fn honest_order(&self, links: &BTreeSet<EventId>) -> Vec<EventId> {
        let past = self.closure(links.iter().copied());
        let fold = self.fold(past.iter().copied());
        fold.judged.iter().filter(|j| j.standing == Standing::Provisional).map(|j| j.event_id).collect()
    }

    /// These events and everything they name, in turn.
    pub fn closure(&self, from: impl IntoIterator<Item = EventId>) -> BTreeSet<EventId> {
        let mut seen = BTreeSet::new();
        let mut open: Vec<EventId> = from.into_iter().collect();
        while let Some(event_id) = open.pop() {
            if seen.insert(event_id)
                && let Some(event) = self.events.get(&event_id)
            {
                open.extend(&event.payload.after);
            }
        }
        seen
    }

    pub fn fold(&self, set: impl IntoIterator<Item = EventId>) -> Fold {
        let events: Vec<&RecordedEvent> = set.into_iter().filter_map(|n| self.events.get(&n)).collect();
        Fold::of(events)
    }

    pub fn all(&self) -> Vec<EventId> {
        self.events.keys().copied().collect()
    }

    pub fn event(&self, event_id: EventId) -> &RecordedEvent {
        &self.events[&event_id]
    }

    pub fn set_attested(&mut self, event_id: EventId) {
        if let Some(event) = self.events.get_mut(&event_id) {
            event.attestation = Some(kotev_testkit::fixtures::attestation());
        }
    }

    /// Reads the requirements of the document `doc` adds: refused while that document is not in.
    pub fn read(doc: &EventBody) -> EventBody {
        let EventBody::DocumentAdded(added) = doc else { panic!("not a document") };
        EventBody::RequirementsExtracted(kotev_domain::event::RequirementsExtracted {
            doc_id: added.doc_id,
            requirements: Vec::new(),
            superseded: Vec::new(),
        })
    }

    /// Adds a document with fingerprint `k`; two with one fingerprint conflict.
    pub fn clause(&mut self, doc_id: DocId) -> (ReqId, EventBody) {
        let requirement = self.names.new_requirement(ReqSpec::weighted(id(60), 1_000));
        let (req_id, requirements) = (requirement.req_id, vec![requirement]);
        let extracted = RequirementsExtracted { doc_id, requirements, superseded: Vec::new() };
        (req_id, EventBody::RequirementsExtracted(extracted))
    }

    pub fn doc(&mut self, k: u8) -> EventBody {
        let doc_id: DocId = self.names.fresh();
        self.docs.entry(k).or_insert(doc_id);
        EventBody::DocumentAdded(kotev_domain::event::DocumentAdded {
            doc_id,
            file_name: text("Annex.pdf"),
            sha256: sha(k),
            pages: Some(4),
            kind: DocKind::Annex,
            readability: ReadabilityReport::default(),
        })
    }
}

/// An Authority act with no other effect: it counts only on the spine.
pub fn checkpoint() -> EventBody {
    EventBody::CriticalFlagSet(CriticalFlagSet { critical: true })
}

pub fn outcome() -> EventBody {
    EventBody::OutcomeRecorded(OutcomeRecorded {
        because: None,
        outcome: Outcome::Withdrawn,
        retention_days: RETENTION,
    })
}

pub fn rotate(epoch: u32, removed: &[&Actor]) -> EventBody {
    EventBody::KeyEpochRotated(KeyEpochRotated {
        new_epoch: epoch,
        removed: removed.iter().map(|a| a.device_id).collect(),
    })
}

pub fn hand_over(to: &Actor) -> EventBody {
    EventBody::HandOver(HandOver { to: to.device_id })
}

pub fn take_over(from: &Actor, keep: Option<EventId>) -> EventBody {
    take_over_removing(from, keep, &[])
}

/// A take-over that also removes `removed` with the same cut.
pub fn take_over_removing(from: &Actor, keep: Option<EventId>, removed: &[&Actor]) -> EventBody {
    EventBody::TakeOver(TakeOver { from: from.device_id, keep, removed: removed.iter().map(|a| a.device_id).collect() })
}

pub fn shred(reason: ShredReason) -> EventBody {
    EventBody::TenderShredRequested(TenderShredRequested { reason })
}

pub fn confirm(request: EventId) -> EventBody {
    EventBody::ShredConfirmed(ShredConfirmed { request })
}

/// The verdict of one event in a fold: `A` applied, `R:<error>` refused, `X` removed, `W` waiting.
pub fn verdict(fold: &Fold, event_id: EventId) -> String {
    if fold.waiting.contains(&event_id) {
        return "W".into();
    }
    if fold.removed.contains(&event_id) {
        return "X".into();
    }
    match fold.verdict(event_id).map(|j| &j.verdict) {
        Some(Ok(())) => "A".into(),
        Some(Err(e)) => format!("R:{e:?}"),
        None => "?".into(),
    }
}

pub fn is_final(fold: &Fold, event_id: EventId) -> bool {
    fold.verdict(event_id).is_some_and(|j| matches!(j.standing, Standing::Final { .. }))
}
