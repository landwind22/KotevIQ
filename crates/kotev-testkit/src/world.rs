//! A small organisation and one tender, driven through the same `Fold::author` the app uses.
//!
//! `World` keeps the events each key holder writes, so a test reads as the steps of a bid.
//! It names events with [`FakeNames`] unless a test hands it the real names.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use kotev_app::ports::EventNames;
use kotev_domain::DomainError;
use kotev_domain::event::{
    ApprovalReleased, CutOff, DeadlineConfirmed, DocumentAdded, Draft, EventBody, EventPayload, ImportedForPolish,
    KeyEpochRotated, ManifestEntry, ManifestPublished, NewRequirement, PAYLOAD_SCHEMA_VERSION, RecordedEvent,
    RequirementsExtracted, SectionSeed, SectionVersionPublished, TenderCreated,
};
use kotev_domain::hlc::Hlc;
use kotev_domain::ids::{
    ApprovalId, DeviceId, DocId, EventId, KeyId, ReqId, Salt, SectionId, Uuid7, VersionId, WorkpackId,
};
use kotev_domain::org::{Actor, Department, Role, Roster, RosterEntry};
use kotev_domain::state::{Authoring, Fold, TenderState};
use kotev_domain::tender::{
    Confidence, DocKind, PageNo, ReadabilityReport, RequirementKind, RequirementStatus, Weight,
};
use kotev_domain::time::{Deadline, UtcMillis};

use crate::fakes::{FakeDigest, FakeNames, counted_salt};
use crate::fixtures::{id, sha, text, ts, tz, uuid7};

/// One requirement to extract, in the shortest form a test needs.
#[derive(Debug, Clone, Copy)]
pub struct ReqSpec {
    pub section: SectionId,
    pub mandatory: bool,
    pub pass_fail: bool,
    pub weight_thousandths: u32,
}

impl ReqSpec {
    pub const fn weighted(section: SectionId, weight_thousandths: u32) -> Self {
        Self { section, mandatory: true, pass_fail: false, weight_thousandths }
    }

    pub const fn pass_fail(section: SectionId) -> Self {
        Self { section, mandatory: true, pass_fail: true, weight_thousandths: 1_000 }
    }
}

/// The names a world gives its events.
#[derive(Clone)]
struct Names(Arc<dyn EventNames>);

impl fmt::Debug for Names {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Names")
    }
}

#[derive(Debug, Clone)]
pub struct World {
    /// The Work Pack of the first creation event this world records, and
    /// [`WorkpackId::ZERO`] before it has one.
    pub workpack_id: WorkpackId,
    pub roster: Roster,
    /// Every event written so far, in the order written.
    pub events: Vec<RecordedEvent>,
    /// The shared wall clock. Each write moves it on by one second.
    pub now: UtcMillis,
    pub authority: KeyId,
    pub bid_manager: KeyId,
    pub hse_lead: KeyId,
    pub finance_lead: KeyId,
    pub hse_section: SectionId,
    pub finance_section: SectionId,
    /// The PC each key is on now. A replaced PC stays on the roster.
    devices: BTreeMap<KeyId, DeviceId>,
    clocks: BTreeMap<DeviceId, Hlc>,
    next_id: u64,
    salts: u64,
    names: Names,
}

impl Default for World {
    fn default() -> Self {
        Self::new()
    }
}

impl World {
    /// An organisation with an Authority, a Bid Manager and two department leads, and no tender yet.
    pub fn new() -> Self {
        Self::with_names(Arc::new(FakeNames))
    }

    /// The same organisation, naming its events with `names`.
    pub fn with_names(names: Arc<dyn EventNames>) -> Self {
        let keys: [(u64, Role); 4] =
            [(1, Role::Authority), (2, Role::BidManager), (3, Role::DepartmentLead), (4, Role::DepartmentLead)];
        let devices: BTreeMap<KeyId, DeviceId> = keys.iter().map(|(n, _)| (id(*n), id(100 + n))).collect();
        let roster = Roster::new(keys.iter().map(|(n, role)| RosterEntry {
            key_id: id(*n),
            role: *role,
            device_id: id(100 + n),
            active: true,
        }));
        Self {
            workpack_id: WorkpackId::ZERO,
            roster,
            events: Vec::new(),
            now: ts("2027-01-10T09:00:00Z"),
            authority: id(1),
            bid_manager: id(2),
            hse_lead: id(3),
            finance_lead: id(4),
            hse_section: id(60),
            finance_section: id(61),
            devices,
            clocks: BTreeMap::new(),
            next_id: 1_000,
            salts: 0,
            names: Names(names),
        }
    }

    fn salt(&mut self) -> Salt {
        self.salts += 1;
        counted_salt(self.salts)
    }

    /// The name `draft` has. A creation event is named as the Work Pack it opens.
    pub fn name(&self, draft: Draft) -> RecordedEvent {
        if matches!(draft.payload.body, EventBody::TenderCreated(_)) {
            self.names.0.name_creation(draft)
        } else {
            self.names.0.name(draft)
        }
    }

    /// An event exactly as a modified client signs it in this world's Work Pack: any number,
    /// clock value and parents, named correctly, because no PC opens one that is not.
    pub fn forge(&mut self, actor: Actor, seq: u64, hlc: Hlc, parents: Vec<EventId>, body: EventBody) -> RecordedEvent {
        let payload = EventPayload {
            v: PAYLOAD_SCHEMA_VERSION,
            salt: self.salt(),
            seq,
            hlc,
            author_key_id: actor.key_id,
            created_at: self.now,
            prev_event_ids: parents,
            body,
        };
        self.name(Draft { workpack_id: self.workpack_id, key_epoch: 1, device_id: actor.device_id, payload })
    }

    pub fn fresh_uuid(&mut self) -> Uuid7 {
        self.next_id += 1;
        uuid7(self.next_id)
    }

    pub fn fresh<T: From<Uuid7>>(&mut self) -> T {
        self.fresh_uuid().into()
    }

    pub fn fold(&self) -> Fold {
        Fold::of(&self.roster, &self.events)
    }

    pub fn state(&self) -> TenderState {
        self.fold().state
    }

    pub fn actor(&self, key: KeyId) -> Actor {
        self.roster.author(key, self.device(key)).expect("a key on the roster")
    }

    /// The PC `key` is on now.
    pub fn device(&self, key: KeyId) -> DeviceId {
        self.devices.get(&key).copied().expect("a key of this world")
    }

    /// Hands `key` to a successor's PC (UC-16) and returns the actor on the old PC, which
    /// stays on the roster as it stays in the signed directory.
    pub fn replace_device(&mut self, key: KeyId, successor: DeviceId) -> Actor {
        let old = self.actor(key);
        let entry = RosterEntry { key_id: key, role: old.role, device_id: successor, active: true };
        let kept =
            self.roster.entries().map(|e| RosterEntry { active: e.active && e.device_id != old.device_id, ..*e });
        self.roster = Roster::new(kept.chain([entry]));
        self.devices.insert(key, successor);
        old
    }

    /// Builds the next event for `key` without recording it, as its PC would while offline.
    pub fn draft(&mut self, key: KeyId, body: EventBody) -> Result<RecordedEvent, DomainError> {
        self.draft_as(self.actor(key), body)
    }

    /// Builds the next event for an actor on a named PC, which may be one that was replaced.
    pub fn draft_as(&mut self, actor: Actor, body: EventBody) -> Result<RecordedEvent, DomainError> {
        let creation = matches!(body, EventBody::TenderCreated(_));
        let ctx = Authoring {
            workpack_id: if creation { WorkpackId::ZERO } else { self.workpack_id },
            actor: &actor,
            now: self.now,
            local_clock: self.clocks.get(&actor.device_id).copied().unwrap_or_default(),
            salt: self.salt(),
        };
        let event = self.name(self.fold().author(&ctx, body)?);
        self.clocks.insert(actor.device_id, event.payload.hlc);
        self.now = UtcMillis::new(self.now.get() + 1_000).expect("a timestamp in range");
        Ok(event)
    }

    /// `key` writes an event, or the domain refuses it.
    pub fn try_write(&mut self, key: KeyId, body: EventBody) -> Result<EventId, DomainError> {
        self.try_write_as(self.actor(key), body)
    }

    /// An actor on a named PC writes an event, or the domain refuses it.
    pub fn try_write_as(&mut self, actor: Actor, body: EventBody) -> Result<EventId, DomainError> {
        let event = self.draft_as(actor, body)?;
        let event_id = event.meta.event_id;
        if self.workpack_id == WorkpackId::ZERO && matches!(event.payload.body, EventBody::TenderCreated(_)) {
            self.workpack_id = event.meta.workpack_id;
        }
        self.events.push(event);
        Ok(event_id)
    }

    /// `key` writes an event that the test expects to be allowed.
    pub fn write(&mut self, key: KeyId, body: EventBody) -> EventId {
        self.try_write(key, body).expect("the domain allows this event")
    }

    /// A rotation to `new_epoch` that removes these PCs, each cut off at the last event of
    /// it this world has settled, as the Authority's PC does.
    pub fn rotation(&self, new_epoch: u32, removed: impl IntoIterator<Item = DeviceId>) -> KeyEpochRotated {
        let seqs = self.fold().seqs;
        let cut_off = |device_id| CutOff { device_id, last_seq: seqs.get(&device_id).copied().unwrap_or(0) };
        KeyEpochRotated { new_epoch, cut_offs: removed.into_iter().map(cut_off).collect() }
    }

    pub fn create_tender(&mut self) -> &mut Self {
        let body = EventBody::TenderCreated(TenderCreated {
            org_id: id(71),
            title: text("Gas Pipeline EPC, Lot 2"),
            buyer: Some("National Energy Authority".into()),
            reference_no: Some("NEA/2027/014".into()),
            jurisdiction: Some("NG".into()),
            sections: vec![
                SectionSeed { section_id: self.hse_section, department: Department::Hse, owner_key_id: self.hse_lead },
                SectionSeed {
                    section_id: self.finance_section,
                    department: Department::Finance,
                    owner_key_id: self.finance_lead,
                },
            ],
        });
        self.write(self.bid_manager, body);
        self
    }

    pub fn add_document(&mut self, kind: DocKind, pages: u32) -> DocId {
        let doc_id: DocId = self.fresh();
        let n = u8::try_from(self.events.len() % 250).unwrap_or(0);
        let body = EventBody::DocumentAdded(DocumentAdded {
            doc_id,
            file_name: text("ITT Volume 1.pdf"),
            sha256: sha(n),
            pages: Some(pages),
            kind,
            readability: ReadabilityReport::default(),
        });
        self.write(self.bid_manager, body);
        doc_id
    }

    pub fn new_requirement(&mut self, spec: ReqSpec) -> NewRequirement {
        NewRequirement {
            req_id: self.fresh(),
            section_id: spec.section,
            shared_with: BTreeSet::new(),
            clause_ref: Some("4.2.1".into()),
            page: PageNo::MIN,
            quote: text("The bidder shall provide a valid certificate."),
            kind: RequirementKind::Requirement,
            mandatory: spec.mandatory,
            pass_fail: spec.pass_fail,
            condition: None,
            weight: Weight::from_thousandths(spec.weight_thousandths).expect("a positive weight"),
            confidence: Some(Confidence::High),
        }
    }

    pub fn extract(&mut self, doc_id: DocId, specs: &[ReqSpec]) -> Vec<ReqId> {
        let requirements: Vec<NewRequirement> = specs.iter().map(|spec| self.new_requirement(*spec)).collect();
        let ids = requirements.iter().map(|r| r.req_id).collect();
        let body =
            EventBody::RequirementsExtracted(RequirementsExtracted { doc_id, requirements, superseded: Vec::new() });
        self.write(self.bid_manager, body);
        ids
    }

    /// The deadline every scenario uses: 10 March 2027, 16:00 in Lagos.
    pub fn deadline() -> Deadline {
        Deadline { at: ts("2027-03-10T15:00:00Z"), tz: tz("Africa/Lagos") }
    }

    pub fn confirm_deadline(&mut self) -> &mut Self {
        let body = EventBody::DeadlineConfirmed(DeadlineConfirmed {
            deadline: Self::deadline(),
            submission_method: text("electronicSubmission"),
        });
        self.write(self.authority, body);
        self
    }

    /// A tender that is open, with one document and the given requirements.
    pub fn open_tender(specs: impl FnOnce(&Self) -> Vec<ReqSpec>) -> (Self, Vec<ReqId>) {
        let mut world = Self::new();
        world.create_tender();
        let doc_id = world.add_document(DocKind::Main, 120);
        let specs = specs(&world);
        let reqs = world.extract(doc_id, &specs);
        world.confirm_deadline();
        (world, reqs)
    }

    pub fn version_body(&mut self, section: SectionId) -> SectionVersionPublished {
        let last = self.state().sections.get(&section).and_then(|s| s.versions.last().cloned());
        // A version is named by its sealed bytes, and this world seals none.
        let version_id = VersionId::from_bytes(FakeDigest::bytes(&self.fresh_uuid().get().into_bytes()));
        SectionVersionPublished {
            version_id,
            section_id: section,
            seq: last.as_ref().map_or(1, |v| v.seq + 1),
            parent_version_id: last.map(|v| v.version_id),
        }
    }

    pub fn publish(&mut self, owner: KeyId, section: SectionId) -> VersionId {
        let body = self.version_body(section);
        let version_id = body.version_id;
        self.write(owner, EventBody::SectionVersionPublished(body));
        version_id
    }

    /// Publishes a new version of `section` with a manifest that sets these statuses.
    pub fn answer(
        &mut self,
        owner: KeyId,
        section: SectionId,
        entries: Vec<ManifestEntry>,
    ) -> Result<VersionId, DomainError> {
        let version_id = self.publish(owner, section);
        self.try_write(owner, EventBody::ManifestPublished(ManifestPublished { version_id, entries }))?;
        Ok(version_id)
    }

    pub fn entry(
        req_id: ReqId,
        status: RequirementStatus,
        evidence: Vec<kotev_domain::tender::EvidenceRef>,
    ) -> ManifestEntry {
        ManifestEntry { req_id, status, evidence }
    }

    pub fn import_for_polish(&mut self) -> &mut Self {
        let round = u32::try_from(self.state().approvals.len()).unwrap_or(0) + 1;
        self.write(self.authority, EventBody::ImportedForPolish(ImportedForPolish { round }));
        self
    }

    pub fn approval_body(&mut self, acknowledged_gaps: BTreeSet<ReqId>) -> ApprovalReleased {
        let round = self.state().round_in_progress.map_or(1, |r| r.round);
        ApprovalReleased {
            approval_id: self.fresh::<ApprovalId>(),
            round,
            change_count: 3,
            acknowledged_gaps,
            outputs: Vec::new(),
        }
    }
}
