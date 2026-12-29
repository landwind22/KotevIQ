//! The state of one tender, and the one function that applies an event to it.
//!
//! `TenderState::apply` holds every tender rule: a local command is checked by applying it to
//! a copy, and a synced event is applied or refused by the same code, in the order
//! [`crate::fold`] gives. An event is validated completely before anything is changed.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::error::DomainError;
use crate::event::{
    ApprovalReleased, BidRulesSet, CountingRuled, DeadlineChanged, DeadlineConfirmed, DocumentAdded, DoubtRaised,
    DoubtSettled, EventBody, GateRuled, ImportedForPolish, KeyEpochRotated, ManifestPublished, MilestoneSet,
    MissingItemOpened, MissingItemResolved, MissingItemWaived, OutcomeRecorded, RequirementOverridden,
    RequirementReassigned, RequirementsExtracted, ReviewDecided, SectionReassigned, SectionVersionPublished,
    ShredReason, TenderCreated, TenderShredRequested,
};
use crate::gates::MandatoryComponents;
use crate::ids::{
    DeviceId, DocId, DoubtId, KeyId, MilestoneId, MissingItemId, ReqId, SectionId, VersionId, WorkpackId,
};
use crate::org::{Actor, Role};
use crate::readiness::ReleaseRule;
use crate::suggestion::Insertion;
use crate::tender::{
    AiOutput, Approval, Binding, Confidence, ConfirmedDeadline, Counting, CountingRuling, DeadlineChange, DocKind,
    Doubt, DoubtOutcome, DoubtSettlement, GateRuling, HandChange, HandChangeKind, LeadClaim, LeadDraft, LeadInput,
    Milestone, MissingItem, MissingItemStatus, NonEmptyText, Outcome, Requirement, RequirementStatus, ReviewDecision,
    Section, SectionStatus, SectionVersion, Supersession, Tender, TenderDocument, TenderStatus,
};
use crate::time::{PlainDate, UtcMillis};

const BEFORE_SUBMISSION: &[TenderStatus] =
    &[TenderStatus::Draft, TenderStatus::Open, TenderStatus::WithAuthority, TenderStatus::Approved];
const BEFORE_RELEASE: &[TenderStatus] = &[TenderStatus::Draft, TenderStatus::Open, TenderStatus::WithAuthority];
const DEADLINE_CONFIRMED: &[TenderStatus] = &[TenderStatus::Open, TenderStatus::WithAuthority, TenderStatus::Approved];

/// The Authority has imported the combined draft and not yet approved it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoundInProgress {
    pub round: u32,
    pub imported_at: UtcMillis,
}

/// When the bid may be released, and what it cannot do without.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BidRules {
    pub release: ReleaseRule,
    pub components: MandatoryComponents,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BidRulesChange {
    pub rules: BidRules,
    pub changed_by: KeyId,
    pub changed_at: UtcMillis,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TenderState {
    pub tender: Option<Tender>,
    pub documents: BTreeMap<DocId, TenderDocument>,
    pub sections: BTreeMap<SectionId, Section>,
    pub requirements: BTreeMap<ReqId, Requirement>,
    pub missing_items: BTreeMap<MissingItemId, MissingItem>,
    pub milestones: BTreeMap<MilestoneId, Milestone>,
    pub deadline_changes: Vec<DeadlineChange>,
    pub approvals: Vec<Approval>,
    pub round_in_progress: Option<RoundInProgress>,
    /// The rules of this bid. Before the Authority sets any, the standard rule holds and the list is empty.
    pub rules: BidRules,
    /// Each change of the rules, the oldest first.
    pub rule_changes: Vec<BidRulesChange>,
    /// Each status, waiver, gate and move that somebody made by hand, the oldest first.
    pub hand_changes: Vec<HandChange>,
    /// What the leads claimed, the oldest first.
    pub lead_claims: Vec<LeadClaim>,
    pub doubts: BTreeMap<DoubtId, Doubt>,
    /// PCs a counted rotation or a take-over removed. The fold fills this in; `apply` never
    /// changes it.
    pub removed_devices: BTreeSet<DeviceId>,
}

/// Where the fold placed an event, which decides whether it may act for the Authority.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// Any event that is not on the spine. An Authority act here is refused.
    Ordinary,
    /// An event on the sequencer's spine.
    Spine,
    /// A hand-over or a take-over the spine accepted.
    Succession,
}

/// Who wrote an event, and where the fold placed it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Author {
    pub key_id: KeyId,
    pub device_id: DeviceId,
    pub role: Role,
    pub place: Place,
    /// The organisation's recovery key co-signed the event.
    pub attested: bool,
}

impl Author {
    pub const fn new(actor: &Actor, place: Place, attested: bool) -> Self {
        Self { key_id: actor.key_id, device_id: actor.device_id, role: actor.role, place, attested }
    }

    /// The sequencer acting on its spine: the only way an Authority act counts.
    fn is_authority(&self) -> bool {
        self.role == Role::Authority && self.place != Place::Ordinary
    }

    /// The Bid Manager and the Authority both run the tender set-up (FR-03).
    fn runs_the_bid(&self) -> bool {
        self.role == Role::BidManager || self.is_authority()
    }
}

impl TenderState {
    /// Whether `author` may write `body` now. Nothing changes.
    pub fn check(
        &self,
        workpack_id: WorkpackId,
        author: &Author,
        at: UtcMillis,
        body: &EventBody,
    ) -> Result<(), DomainError> {
        self.clone().apply(workpack_id, author, at, body)
    }

    /// Applies one event of the Work Pack `workpack_id`, or refuses it and leaves the state
    /// untouched.
    pub fn apply(
        &mut self,
        workpack_id: WorkpackId,
        author: &Author,
        at: UtcMillis,
        body: &EventBody,
    ) -> Result<(), DomainError> {
        if let EventBody::TenderCreated(e) = body {
            return self.create(workpack_id, at, e);
        }
        self.tender()?;
        match body {
            EventBody::TenderCreated(_) => Err(DomainError::WrongTenderState),
            EventBody::DocumentAdded(e) => self.add_document(at, e),
            EventBody::RequirementsExtracted(e) => self.extract_requirements(author, at, e),
            EventBody::RequirementReassigned(e) => self.reassign_requirement(author, at, e),
            EventBody::SectionReassigned(e) => self.reassign_section(author, e),
            EventBody::BidRulesSet(e) => self.set_rules(author, at, e),
            EventBody::GateRuled(e) => self.rule_on_gate(author, at, e),
            EventBody::CountingRuled(e) => self.rule_on_counting(author, at, e),
            EventBody::DoubtRaised(e) => self.raise_doubt(author, at, e),
            EventBody::DoubtSettled(e) => self.settle_doubt(author, at, e),
            EventBody::DeadlineConfirmed(e) => self.confirm_deadline(author, at, e),
            EventBody::DeadlineChanged(e) => self.change_deadline(author, at, e),
            EventBody::MilestoneSet(e) => self.set_milestone(author, e),
            EventBody::CriticalFlagSet(e) => {
                require_authority(author)?;
                self.require_status(BEFORE_SUBMISSION)?;
                self.tender_mut()?.critical = e.critical;
                Ok(())
            }
            EventBody::SectionVersionPublished(e) => self.publish_version(author, at, e),
            EventBody::ManifestPublished(e) => self.publish_manifest(author, e),
            EventBody::RequirementOverridden(e) => self.override_requirement(author, at, e),
            EventBody::MissingItemOpened(e) => self.open_missing_item(author, e),
            EventBody::MissingItemRequested(e) => self.request_missing_item(author, e.item_id),
            EventBody::MissingItemResolved(e) => self.resolve_missing_item(author, at, e),
            EventBody::MissingItemWaived(e) => self.waive_missing_item(author, at, e),
            EventBody::ImportedForPolish(e) => self.import_for_polish(author, at, *e),
            EventBody::ApprovalReleased(e) => self.release_approval(author, at, e),
            EventBody::ReviewDecided(e) => self.decide_review(author, *e),
            EventBody::TenderSubmitted(_) => {
                require_authority(author)?;
                self.require_status(&[TenderStatus::Approved])?;
                let tender = self.tender_mut()?;
                tender.status = TenderStatus::Submitted;
                tender.submitted_at = Some(at);
                Ok(())
            }
            EventBody::OutcomeRecorded(e) => self.record_outcome(author, at, *e),
            EventBody::KeyEpochRotated(e) => self.rotate_key_epoch(author, e),
            EventBody::HandOver(_) | EventBody::TakeOver(_) => {
                if author.place == Place::Succession {
                    Ok(())
                } else {
                    Err(DomainError::NotSequencer)
                }
            }
            EventBody::TenderShredRequested(e) => self.request_shred(author, at, *e),
            EventBody::ShredConfirmed(_) => self.require_status(&[TenderStatus::Closed]),
        }
    }

    /// The mandatory gates that are open today (FR-41).
    pub fn blocking_gaps(&self, today: PlainDate) -> BTreeSet<ReqId> {
        self.requirements.values().filter(|r| r.blocks_gate(today)).map(|r| r.req_id).collect()
    }

    /// The doubts that nobody has settled yet. A clause that no longer applies takes its doubts with it.
    pub fn open_doubts(&self) -> impl Iterator<Item = &Doubt> {
        self.doubts.values().filter(|doubt| {
            doubt.settled.is_none() && self.requirements.get(&doubt.req_id).is_some_and(Requirement::is_live)
        })
    }

    /// Today's date where the tender is: its confirmed zone, or UTC before confirmation.
    pub fn today(&self, at: UtcMillis) -> PlainDate {
        match self.tender.as_ref().and_then(|t| t.confirmed.as_ref()) {
            Some(confirmed) => at.date_in(&confirmed.deadline.tz),
            None => at.utc_date(),
        }
    }

    /// The one day on which everything still open is due, for every key holder: the client's submission deadline,
    /// where the tender is. There is none before the Authority confirms the deadline.
    pub fn due_date(&self) -> Option<PlainDate> {
        let confirmed = self.tender.as_ref()?.confirmed.as_ref()?;
        Some(confirmed.deadline.at.date_in(&confirmed.deadline.tz))
    }

    /// The items that somebody still has to find. An item goes with its clause: once an addendum withdraws or
    /// replaces the clause, or it does not apply to this bid, nobody has to look for it any more.
    pub fn open_items(&self) -> impl Iterator<Item = &MissingItem> {
        let is_asked = |item: &&MissingItem| self.requirements.get(&item.req_id).is_some_and(Requirement::is_asked);
        self.missing_items.values().filter(|item| item.status.is_open()).filter(is_asked)
    }

    fn tender(&self) -> Result<&Tender, DomainError> {
        self.tender.as_ref().ok_or(DomainError::NoTender)
    }

    fn tender_mut(&mut self) -> Result<&mut Tender, DomainError> {
        self.tender.as_mut().ok_or(DomainError::NoTender)
    }

    fn require_status(&self, allowed: &[TenderStatus]) -> Result<(), DomainError> {
        if allowed.contains(&self.tender()?.status) { Ok(()) } else { Err(DomainError::WrongTenderState) }
    }

    /// Refuses once the bid was submitted: from then on nothing changes what it answers.
    pub fn check_before_submission(&self) -> Result<(), DomainError> {
        self.require_status(BEFORE_SUBMISSION)
    }

    fn live_requirement(&self, req_id: ReqId) -> Result<&Requirement, DomainError> {
        let req = self.requirements.get(&req_id).ok_or(DomainError::UnknownReference)?;
        if req.is_live() { Ok(req) } else { Err(DomainError::Superseded) }
    }

    /// This requirement and every later wording of its clause, the oldest first.
    fn wordings_from(&self, req_id: ReqId) -> impl Iterator<Item = &Requirement> {
        std::iter::successors(self.requirements.get(&req_id), |req| match req.superseded {
            Some(crate::tender::Supersession::ReplacedBy(by)) => self.requirements.get(&by),
            _ => None,
        })
    }

    /// The requirement that stands for this one now, however often its clause was worded anew.
    pub fn successor_of(&self, req_id: ReqId) -> Result<ReqId, DomainError> {
        self.wordings_from(req_id).last().map(|req| req.req_id).ok_or(DomainError::UnknownReference)
    }

    /// The requirement as the Authority corrected it, or the same one when nobody did. None when it was struck. Words from
    /// an addendum are another matter: whoever goes on from the old ones has to read them first.
    fn corrected_reading(&self, mut req_id: ReqId) -> Result<Option<ReqId>, DomainError> {
        loop {
            let superseded = self.requirements.get(&req_id).ok_or(DomainError::UnknownReference)?.superseded;
            match superseded {
                Some(Supersession::ReplacedBy(by))
                    if self.requirements.get(&by).is_some_and(Requirement::is_corrected) =>
                {
                    req_id = by;
                }
                Some(Supersession::Struck) => return Ok(None),
                _ => return Ok(Some(req_id)),
            }
        }
    }

    /// A team key writes only into its own section (C-11).
    fn own_section(&self, section_id: SectionId, author: &Author) -> Result<&Section, DomainError> {
        let section = self.sections.get(&section_id).ok_or(DomainError::UnknownReference)?;
        if section.owner_key_id == author.key_id { Ok(section) } else { Err(DomainError::NotAllowed) }
    }

    fn may_manage_gap(&self, author: &Author, section_id: SectionId, item_owner: Option<KeyId>) -> bool {
        author.runs_the_bid()
            || item_owner == Some(author.key_id)
            || self.sections.get(&section_id).is_some_and(|s| s.owner_key_id == author.key_id)
    }

    fn create(&mut self, workpack_id: WorkpackId, at: UtcMillis, e: &TenderCreated) -> Result<(), DomainError> {
        if self.tender.is_some() {
            return Err(DomainError::WrongTenderState);
        }
        let (mut departments, mut ids) = (BTreeSet::new(), BTreeSet::new());
        for seed in &e.sections {
            if !departments.insert(seed.department) {
                return Err(DomainError::DuplicateDepartment);
            }
            if !ids.insert(seed.section_id) {
                return Err(DomainError::DuplicateId);
            }
        }
        self.sections = e
            .sections
            .iter()
            .map(|seed| {
                let section = Section {
                    section_id: seed.section_id,
                    department: seed.department,
                    owner_key_id: seed.owner_key_id,
                    status: SectionStatus::NotStarted,
                    versions: Vec::new(),
                };
                (seed.section_id, section)
            })
            .collect();
        self.tender = Some(Tender {
            tender_id: workpack_id,
            org_id: e.org_id,
            title: e.title.clone(),
            buyer: e.buyer.clone(),
            reference_no: e.reference_no.clone(),
            jurisdiction: e.jurisdiction.clone(),
            status: TenderStatus::Draft,
            critical: false,
            confirmed: None,
            outcome: None,
            lost_because: None,
            submitted_at: None,
            closed_at: None,
            retention_until: None,
            shredded_at: None,
            key_epoch: 1,
            created_at: at,
        });
        Ok(())
    }

    fn add_document(&mut self, at: UtcMillis, e: &DocumentAdded) -> Result<(), DomainError> {
        self.require_status(BEFORE_SUBMISSION)?;
        if self.documents.contains_key(&e.doc_id) {
            return Err(DomainError::DuplicateId);
        }
        if self.documents.values().any(|d| d.sha256 == e.sha256) {
            return Err(DomainError::DuplicateDocument);
        }
        self.documents.insert(
            e.doc_id,
            TenderDocument {
                doc_id: e.doc_id,
                file_name: e.file_name.clone(),
                sha256: e.sha256.clone(),
                pages: e.pages,
                kind: e.kind,
                readability: e.readability,
                received_at: at,
            },
        );
        Ok(())
    }

    fn extract_requirements(
        &mut self,
        author: &Author,
        at: UtcMillis,
        e: &RequirementsExtracted,
    ) -> Result<(), DomainError> {
        self.require_status(BEFORE_SUBMISSION)?;
        let doc = self.documents.get(&e.doc_id).ok_or(DomainError::UnknownReference)?;
        // Any key holder may add requirements (FR-01). Taking one off the list changes what
        // every section answers, so only those who run the bid may, and only for an addendum.
        if !e.superseded.is_empty() {
            if !author.runs_the_bid() {
                return Err(DomainError::NotAllowed);
            }
            if !matches!(doc.kind, DocKind::Addendum { .. }) {
                return Err(DomainError::AddendumRequired);
            }
        }
        let mut new_ids = BTreeSet::new();
        for new in &e.requirements {
            if self.requirements.contains_key(&new.req_id) || !new_ids.insert(new.req_id) {
                return Err(DomainError::DuplicateId);
            }
            let sections_exist = self.sections.contains_key(&new.section_id)
                && new.shared_with.iter().all(|s| *s != new.section_id && self.sections.contains_key(s));
            if !sections_exist {
                return Err(DomainError::UnknownReference);
            }
            if doc.pages.is_some_and(|pages| new.page.get() > pages) {
                return Err(DomainError::PageOutOfRange);
            }
        }
        let mut retired = BTreeMap::new();
        for old in &e.superseded {
            // Only the Authority strikes a requirement, when it settles a doubt (FR-107).
            if old.by == Supersession::Struck {
                return Err(DomainError::NotAllowed);
            }
            if let Supersession::ReplacedBy(by) = old.by
                && !new_ids.contains(&by)
            {
                return Err(DomainError::UnknownReference);
            }
            // The Authority may correct or strike a clause while somebody reads its addendum on another PC. The rest of
            // the addendum must not be lost with it.
            let Some(req_id) = self.corrected_reading(old.req_id)? else { continue };
            self.live_requirement(req_id)?;
            if retired.insert(req_id, old.by).is_some() {
                return Err(DomainError::DuplicateId);
            }
        }

        let mut gates_by_hand = BTreeMap::new();
        let mut importance_by_hand: BTreeMap<ReqId, CountingRuling> = BTreeMap::new();
        for (req_id, by) in retired {
            if let Some(req) = self.requirements.get_mut(&req_id) {
                req.superseded = Some(by);
                let Supersession::ReplacedBy(by) = by else { continue };
                if let Some(ruling) = req.gate_for_new_words() {
                    gates_by_hand.entry(by).or_insert(ruling);
                }
                if let Some(ruling) = &req.counting_ruling {
                    let held = importance_by_hand.entry(by).or_insert_with(|| ruling.clone());
                    if ruling.outranks(held) {
                        *held = ruling.clone();
                    }
                }
            }
        }
        for new in &e.requirements {
            // The engine was unsure, so the Bid Manager confirms the department first (UC-01).
            let status = if new.confidence == Some(Confidence::Low) {
                RequirementStatus::Extracted
            } else {
                RequirementStatus::Assigned
            };
            let mut requirement = Requirement {
                req_id: new.req_id,
                doc_id: e.doc_id,
                section_id: new.section_id,
                shared_with: new.shared_with.clone(),
                clause_ref: new.clause_ref.clone(),
                page: new.page,
                quote: new.quote.clone(),
                kind: new.kind,
                mandatory: new.mandatory,
                pass_fail: new.pass_fail,
                read_before: Vec::new(),
                listed_as: self.rules.components.named_in(new.quote.as_str()).cloned(),
                gate_ruling: gates_by_hand.remove(&new.req_id),
                condition: new.condition.clone(),
                weight: new.weight,
                counting_ruling: None,
                confidence: new.confidence,
                status,
                override_reason: None,
                evidence: Vec::new(),
                superseded: None,
                extracted_at: at,
            };
            if let Some(ruling) = importance_by_hand.remove(&new.req_id) {
                requirement.keep_importance(ruling);
            }
            self.requirements.insert(new.req_id, requirement);
        }
        Ok(())
    }

    fn reassign_requirement(
        &mut self,
        author: &Author,
        at: UtcMillis,
        e: &RequirementReassigned,
    ) -> Result<(), DomainError> {
        if !author.runs_the_bid() {
            return Err(DomainError::NotAllowed);
        }
        // A released bid takes no new draft, so the new owner could not answer it (UC-10).
        self.require_status(BEFORE_RELEASE)?;
        // The Authority may correct the clause at the same time, and the corrected one is the one to move.
        let req_id = self.corrected_reading(e.req_id)?.unwrap_or(e.req_id);
        let req = self.live_requirement(req_id)?;
        let (moves, by_authority, dropped) =
            (req.section_id != e.to_section_id, req.override_reason.is_some(), req.status);
        // A move drops the status, and nobody else may undo one that the Authority set (C-10).
        if by_authority && moves {
            require_authority(author)?;
        }
        let to_key_id = self.sections.get(&e.to_section_id).ok_or(DomainError::UnknownReference)?.owner_key_id;
        // Sorting the clauses before anyone wrote is no change to the bid.
        let has_draft = self.lead_input(req_id).is_some_and(|lead| lead.draft.is_some());
        if moves && (has_draft || by_authority) {
            self.note(author, at, req_id, HandChangeKind::Moved { to: e.to_section_id, dropped }, None);
        }
        if let Some(req) = self.requirements.get_mut(&req_id) {
            if req.section_id != e.to_section_id {
                let from = self.sections.get(&req.section_id).map(|section| section.owner_key_id);
                // An open gap follows the requirement: its owner no longer sees what it is about.
                for item in self.missing_items.values_mut() {
                    if item.req_id == req_id && item.status.is_open() && Some(item.owner_key_id) == from {
                        item.owner_key_id = to_key_id;
                    }
                }
                // The previous owner's claims and evidence do not follow the requirement.
                req.section_id = e.to_section_id;
                req.shared_with.remove(&e.to_section_id);
                req.evidence.clear();
                req.override_reason = None;
                req.status = RequirementStatus::Assigned;
            } else if req.status == RequirementStatus::Extracted {
                req.status = RequirementStatus::Assigned;
            }
        }
        Ok(())
    }

    /// Every live requirement is held against the new list at once, so the gates never depend on which came first, the
    /// list or the document.
    fn set_rules(&mut self, author: &Author, at: UtcMillis, e: &BidRulesSet) -> Result<(), DomainError> {
        require_authority(author)?;
        self.require_status(BEFORE_RELEASE)?;
        let rules = BidRules { release: e.release, components: e.components.clone() };
        for req in self.requirements.values_mut().filter(|req| req.is_live()) {
            let listed_as = req.named_by(&rules.components);
            req.change_gate(|req| req.listed_as = listed_as);
        }
        self.rules = rules.clone();
        self.rule_changes.push(BidRulesChange { rules, changed_by: author.key_id, changed_at: at });
        Ok(())
    }

    /// The Bid Manager may add a gate. Only the Authority takes one away, because that can lose the bid (C-10).
    fn rule_on_gate(&mut self, author: &Author, at: UtcMillis, e: &GateRuled) -> Result<(), DomainError> {
        if !author.runs_the_bid() {
            return Err(DomainError::NotAllowed);
        }
        // The Authority may release the bid while somebody adds a gate on another PC. The gate then shows as open on
        // the released bid, as one from a late addendum does, and it still stands when the bid is sent back.
        self.require_status(if e.is_gate { BEFORE_SUBMISSION } else { BEFORE_RELEASE })?;
        // An addendum may word the clause anew on another PC at the same time. The gate then goes on to the new words,
        // as it does when the ruling came first.
        let req_id = if e.is_gate { self.successor_of(e.req_id)? } else { e.req_id };
        self.live_requirement(req_id)?;
        // Nobody else may undo what the Authority decided (C-10), also when they had not heard of it and an addendum has
        // worded the clause anew since. A second ruling replaces the first one.
        let ruled_before = self.wordings_from(e.req_id).any(|req| req.gate_ruling.is_some());
        let is_eased =
            |req: &Requirement| req.counting_ruling.as_ref().is_some_and(CountingRuling::is_eased_by_authority);
        if !e.is_gate || ruled_before || self.requirements.get(&req_id).is_some_and(is_eased) {
            require_authority(author)?;
        }
        if let Some(req) = self.requirements.get_mut(&req_id) {
            let (was_gate, is_gate, reason) = (req.is_gate(), e.is_gate, e.reason.clone());
            let ruling = GateRuling { is_gate, reason, ruled_by: author.key_id, ruled_at: at };
            req.change_gate(|req| req.gate_ruling = Some(ruling));
            // The Authority can say once more that it is a gate, and the later word stands.
            if is_gate && author.is_authority() {
                req.ease_no_more();
            }
            self.note(author, at, req_id, HandChangeKind::GateSet { was_gate, is_gate }, Some(&e.reason));
        }
        Ok(())
    }

    /// The Bid Manager and the Authority say how much a requirement counts, whether it needs a document and whether it
    /// applies. On a mandatory gate the last two are for the Authority alone, because they can lose the bid, and nobody
    /// else lifts what the Authority said of the requirement (C-10).
    fn rule_on_counting(&mut self, author: &Author, at: UtcMillis, e: &CountingRuled) -> Result<(), DomainError> {
        if !author.runs_the_bid() {
            return Err(DomainError::NotAllowed);
        }
        self.require_status(BEFORE_RELEASE)?;
        // Somebody may word the clause anew on another PC at the same time. The importance then goes on to the new words.
        // Whether they apply, and ask for a document, somebody has to read.
        let req_id = self.successor_of(e.req_id)?;
        let req = self.live_requirement(req_id)?;
        let was = req.counting();
        // Somebody may have read the new words already, and what they said of the rest stands. The Authority does not
        // take over what a Bid Manager said, so after a late word of the Authority somebody has to read them again.
        let stands = |ruling: &CountingRuling| !ruling.importance_only && ruling.by_authority >= author.is_authority();
        let is_late = req_id != e.req_id;
        let importance_only = is_late && !req.counting_ruling.as_ref().is_some_and(stands);
        let counting = match (is_late, importance_only) {
            (false, _) => e.counting,
            (true, true) => req.as_read(e.counting.importance),
            (true, false) => Counting { importance: e.counting.importance, ..was },
        };
        let eases_a_gate =
            req.is_gate() && (was.applies && !counting.applies || was.needs_document && !counting.needs_document);
        let ruled_by_authority = req.counting_ruling.as_ref().is_some_and(|ruling| ruling.by_authority);
        if eases_a_gate || ruled_by_authority || req.override_reason.is_some() {
            require_authority(author)?;
        }
        if let Some(req) = self.requirements.get_mut(&req_id) {
            req.weight = counting.importance.weight();
            req.counting_ruling = Some(CountingRuling {
                counting,
                reason: e.reason.clone(),
                ruled_by: author.key_id,
                by_authority: author.is_authority(),
                importance_only,
                ruled_at: at,
            });
            let to = req.counting();
            self.note(author, at, req_id, HandChangeKind::CountingSet { from: was, to }, Some(&e.reason));
        }
        Ok(())
    }

    /// The Bid Manager and the Authority alone say that the AI got something wrong (FR-107).
    fn raise_doubt(&mut self, author: &Author, at: UtcMillis, e: &DoubtRaised) -> Result<(), DomainError> {
        if !author.runs_the_bid() {
            return Err(DomainError::NotAllowed);
        }
        self.require_status(BEFORE_SUBMISSION)?;
        // Another doubt may have corrected the clause in the meantime, and nobody has answered this one yet.
        let req_id = match e.about {
            AiOutput::Reading => self.corrected_reading(e.req_id)?.unwrap_or(e.req_id),
            AiOutput::InsertedText { .. } => e.req_id,
        };
        self.live_requirement(req_id)?;
        if let AiOutput::InsertedText { accepted_at } = e.about {
            let text = self.released_text(req_id, accepted_at).ok_or(DomainError::UnknownReference)?;
            if self.found_wrong(req_id, text) {
                return Err(DomainError::DoubtSettled);
            }
        }
        if self.doubts.contains_key(&e.doubt_id) {
            return Err(DomainError::DuplicateId);
        }
        self.doubts.insert(
            e.doubt_id,
            Doubt {
                doubt_id: e.doubt_id,
                req_id,
                about: e.about,
                kind: e.kind,
                note: e.note.clone(),
                raised_by: author.key_id,
                raised_at: at,
                settled: None,
            },
        );
        Ok(())
    }

    /// The Authority settles a doubt, because a struck requirement can lose the bid (C-10). Whoever raised it can
    /// also take it back.
    fn settle_doubt(&mut self, author: &Author, at: UtcMillis, e: &DoubtSettled) -> Result<(), DomainError> {
        let doubt = self.doubts.get(&e.doubt_id).ok_or(DomainError::UnknownReference)?;
        let (req_id, about) = (doubt.req_id, doubt.about);
        if doubt.settled.is_some() {
            return Err(DomainError::DoubtSettled);
        }
        if e.outcome != DoubtOutcome::Stands || doubt.raised_by != author.key_id || !author.runs_the_bid() {
            require_authority(author)?;
        }
        self.require_status(BEFORE_SUBMISSION)?;
        match (about, &e.outcome) {
            (_, DoubtOutcome::Stands) => {}
            (AiOutput::Reading, outcome) => {
                let (by, what) = self.new_reading(at, req_id, outcome)?;
                self.open_again(self.requirements.get(&req_id).map(|req| req.section_id))?;
                if let Some(req) = self.requirements.get_mut(&req_id) {
                    req.superseded = Some(by);
                }
                self.note(author, at, req_id, what, Some(&e.reason));
                if let Supersession::ReplacedBy(new_id) = by {
                    self.move_other_doubts(e.doubt_id, req_id, new_id);
                }
            }
            (AiOutput::InsertedText { accepted_at }, DoubtOutcome::Struck) => {
                // A release that no longer holds the text stays as it is.
                if self.released_text(req_id, accepted_at).is_some() {
                    self.open_again(None)?;
                }
            }
            // A text is not corrected in place: the next round goes through Final Polish like any other.
            (AiOutput::InsertedText { .. }, DoubtOutcome::Corrected { .. }) => {
                return Err(DomainError::StatusNotAllowed);
            }
        }
        if let Some(doubt) = self.doubts.get_mut(&e.doubt_id) {
            doubt.settled = Some(DoubtSettlement {
                outcome: e.outcome.clone(),
                reason: e.reason.clone(),
                settled_by: author.key_id,
                settled_at: at,
            });
        }
        Ok(())
    }

    /// The other open doubts about how a clause was read go on to its corrected words. One finding does not answer them.
    /// The one that is answered stays with the words that were wrong.
    fn move_other_doubts(&mut self, answered: DoubtId, from: ReqId, to: ReqId) {
        let is_about_it = |doubt: &Doubt| doubt.req_id == from && doubt.about == AiOutput::Reading;
        for doubt in self.doubts.values_mut() {
            if doubt.doubt_id != answered && doubt.settled.is_none() && is_about_it(doubt) {
                doubt.req_id = to;
            }
        }
    }

    /// Whether the Authority struck these words after a release. They stay out of the bid for this clause, however often
    /// somebody accepts them again.
    pub fn found_wrong(&self, req_id: ReqId, text: &NonEmptyText) -> bool {
        let clause = self.successor_of(req_id);
        let struck = self.doubts.values().filter(|doubt| {
            doubt.settled.as_ref().is_some_and(|settled| settled.outcome == DoubtOutcome::Struck)
                && self.successor_of(doubt.req_id) == clause
        });
        struck.filter_map(|doubt| self.text_of(doubt)).any(|wrong| wrong == text)
    }

    /// The text that a doubt is about, from the release that held it.
    fn text_of(&self, doubt: &Doubt) -> Option<&NonEmptyText> {
        let AiOutput::InsertedText { accepted_at } = doubt.about else { return None };
        let made = self.approvals.iter().flat_map(|approval| &approval.insertions);
        made.into_iter()
            .find(|made| made.req_id == doubt.req_id && made.accepted_at == accepted_at)
            .map(|made| &made.text)
    }

    /// The text that the last release holds from this decision.
    fn released_text(&self, req_id: ReqId, accepted_at: UtcMillis) -> Option<&NonEmptyText> {
        let made = self.approvals.last()?.insertions.iter();
        made.into_iter().find(|made| made.req_id == req_id && made.accepted_at == accepted_at).map(|made| &made.text)
    }

    /// What becomes of a requirement that was read wrong. Corrected words are a new requirement, as after an
    /// addendum: the lead answered the old ones.
    fn new_reading(
        &mut self,
        at: UtcMillis,
        req_id: ReqId,
        outcome: &DoubtOutcome,
    ) -> Result<(Supersession, HandChangeKind), DomainError> {
        let old = self.live_requirement(req_id)?;
        let DoubtOutcome::Corrected { req_id: new_id, quote, binding } = outcome else {
            return Ok((Supersession::Struck, HandChangeKind::ReadingStruck));
        };
        if self.requirements.contains_key(new_id) {
            return Err(DomainError::DuplicateId);
        }
        let was = old.read_as();
        let mut corrected = Requirement {
            req_id: *new_id,
            quote: quote.clone(),
            mandatory: *binding != Binding::Optional,
            pass_fail: *binding == Binding::Gate,
            read_before: old.read_before.iter().chain([&old.quote]).cloned().collect(),
            gate_ruling: old.gate_for_new_words(),
            counting_ruling: None,
            // Somebody read this one.
            confidence: Some(Confidence::High),
            status: RequirementStatus::Assigned,
            override_reason: None,
            evidence: Vec::new(),
            extracted_at: at,
            ..old.clone()
        };
        corrected.listed_as = corrected.named_by(&self.rules.components);
        if let Some(ruling) = old.counting_ruling.clone() {
            corrected.keep_importance(ruling);
        }
        self.requirements.insert(*new_id, corrected);
        Ok((
            Supersession::ReplacedBy(*new_id),
            HandChangeKind::ReadingCorrected { to: quote.clone(), was, binding: *binding },
        ))
    }

    /// A released bid that holds something wrong needs another round, as after a review that sends it back (UC-10).
    fn open_again(&mut self, section_id: Option<SectionId>) -> Result<(), DomainError> {
        if self.require_status(&[TenderStatus::WithAuthority, TenderStatus::Approved]).is_err() {
            return Ok(());
        }
        self.round_in_progress = None;
        self.tender_mut()?.status = TenderStatus::Open;
        if let Some(section) = section_id.and_then(|section_id| self.sections.get_mut(&section_id))
            && matches!(section.status, SectionStatus::WithAuthority | SectionStatus::Reviewed)
        {
            section.status = SectionStatus::Published;
        }
        Ok(())
    }

    /// The section keeps its status, versions, answers and evidence: they are the organisation's, and
    /// the new owner goes on from them. The open items the previous owner was to find in this section
    /// go too, so that no reminder reaches someone who no longer owns the work.
    ///
    /// From the import on, only the Authority moves a section. Each owner's review accepts a release
    /// or sends it back, and a Bid Manager who could take a section over then would review it alone.
    fn reassign_section(&mut self, author: &Author, e: &SectionReassigned) -> Result<(), DomainError> {
        self.require_status(BEFORE_SUBMISSION)?;
        if self.require_status(&[TenderStatus::WithAuthority, TenderStatus::Approved]).is_ok() {
            require_authority(author)?;
        } else if !author.runs_the_bid() {
            return Err(DomainError::NotAllowed);
        }
        let section = self.sections.get_mut(&e.section_id).ok_or(DomainError::UnknownReference)?;
        let from = std::mem::replace(&mut section.owner_key_id, e.to_key_id);
        let requirements = &self.requirements;
        let in_section = |req_id| requirements.get(req_id).is_some_and(|r| r.section_id == e.section_id);
        for item in self.missing_items.values_mut() {
            if item.owner_key_id == from && item.status.is_open() && in_section(&item.req_id) {
                item.owner_key_id = e.to_key_id;
            }
        }
        Ok(())
    }

    fn confirm_deadline(&mut self, author: &Author, at: UtcMillis, e: &DeadlineConfirmed) -> Result<(), DomainError> {
        require_authority(author)?;
        let tender = self.tender_mut()?;
        if tender.confirmed.is_some() {
            return Err(DomainError::DeadlineAlreadyConfirmed);
        }
        if tender.status != TenderStatus::Draft {
            return Err(DomainError::WrongTenderState);
        }
        tender.confirmed = Some(ConfirmedDeadline {
            deadline: e.deadline.clone(),
            submission_method: e.submission_method.clone(),
            confirmed_by: author.key_id,
            confirmed_at: at,
        });
        tender.status = TenderStatus::Open;
        Ok(())
    }

    fn change_deadline(&mut self, author: &Author, at: UtcMillis, e: &DeadlineChanged) -> Result<(), DomainError> {
        require_authority(author)?;
        self.require_status(DEADLINE_CONFIRMED)?;
        let old = self.tender()?.confirmed.as_ref().ok_or(DomainError::DeadlineNotConfirmed)?.deadline.clone();
        if e.deadline == old {
            return Err(DomainError::DeadlineUnchanged);
        }
        if self.deadline_changes.iter().any(|c| c.change_id == e.change_id) {
            return Err(DomainError::DuplicateId);
        }
        if let Some(doc_id) = e.source_doc_id {
            let is_addendum = self.documents.get(&doc_id).is_some_and(|d| matches!(d.kind, DocKind::Addendum { .. }));
            if !is_addendum {
                return Err(DomainError::UnknownReference);
            }
        }
        self.deadline_changes.push(DeadlineChange {
            change_id: e.change_id,
            old,
            new: e.deadline.clone(),
            source_doc_id: e.source_doc_id,
            changed_by: author.key_id,
            changed_at: at,
        });
        if let Some(confirmed) = self.tender_mut()?.confirmed.as_mut() {
            confirmed.deadline = e.deadline.clone();
        }
        Ok(())
    }

    fn set_milestone(&mut self, author: &Author, e: &MilestoneSet) -> Result<(), DomainError> {
        require_authority(author)?;
        let confirmed = self.tender()?.confirmed.as_ref().ok_or(DomainError::DeadlineNotConfirmed)?;
        if e.due_at >= confirmed.deadline.at {
            return Err(DomainError::MilestoneAfterDeadline);
        }
        self.require_status(DEADLINE_CONFIRMED)?;
        self.milestones.insert(
            e.milestone_id,
            Milestone {
                milestone_id: e.milestone_id,
                name: e.name.clone(),
                due_at: e.due_at,
                channels: e.channels.clone(),
            },
        );
        Ok(())
    }

    fn publish_version(
        &mut self,
        author: &Author,
        at: UtcMillis,
        e: &SectionVersionPublished,
    ) -> Result<(), DomainError> {
        self.require_status(&[TenderStatus::Open])?;
        let section = self.own_section(e.section_id, author)?;
        let known = self.sections.values().flat_map(|s| &s.versions).any(|v| v.version_id == e.version_id);
        if known {
            return Err(DomainError::DuplicateId);
        }
        let last = section.versions.last();
        let next_seq = last.map_or(1, |v| v.seq.saturating_add(1));
        if e.seq != next_seq || e.parent_version_id != last.map(|v| v.version_id) {
            return Err(DomainError::VersionOutOfOrder);
        }
        if let Some(section) = self.sections.get_mut(&e.section_id) {
            section.versions.push(SectionVersion {
                version_id: e.version_id,
                seq: e.seq,
                author_key_id: author.key_id,
                parent_version_id: e.parent_version_id,
                created_at: at,
            });
            section.status = SectionStatus::Published;
        }
        Ok(())
    }

    fn publish_manifest(&mut self, author: &Author, e: &ManifestPublished) -> Result<(), DomainError> {
        self.require_status(&[TenderStatus::Open])?;
        let section = self
            .sections
            .values()
            .find(|s| s.versions.iter().any(|v| v.version_id == e.version_id))
            .ok_or(DomainError::UnknownReference)?;
        if section.owner_key_id != author.key_id {
            return Err(DomainError::NotAllowed);
        }
        if section.versions.last().is_none_or(|v| v.version_id != e.version_id) {
            return Err(DomainError::VersionOutOfOrder);
        }
        let mut covered = BTreeSet::new();
        for entry in &e.entries {
            if !covered.insert(entry.req_id) {
                return Err(DomainError::DuplicateId);
            }
            let req = self.live_requirement(entry.req_id)?;
            if req.section_id != section.section_id {
                return Err(DomainError::NotAllowed);
            }
            // "Met" without a document in date is a true answer. It counts half, and it closes no gate (ADR-0082).
            if matches!(entry.status, RequirementStatus::Extracted | RequirementStatus::Assigned) {
                return Err(DomainError::StatusNotAllowed);
            }
        }
        for entry in &e.entries {
            let claim = LeadClaim { req_id: entry.req_id, version_id: e.version_id, status: entry.status };
            // The app sends the whole manifest at each click, and most of it says what it said before.
            if self.lead_claims.iter().rfind(|c| c.req_id == claim.req_id) != Some(&claim) {
                self.lead_claims.push(claim);
            }
            if let Some(req) = self.requirements.get_mut(&entry.req_id) {
                req.evidence.clone_from(&entry.evidence);
                // The Authority's decision wins over the owner's claim.
                if req.override_reason.is_none() {
                    req.status = entry.status;
                }
            }
        }
        Ok(())
    }

    fn override_requirement(
        &mut self,
        author: &Author,
        at: UtcMillis,
        e: &RequirementOverridden,
    ) -> Result<(), DomainError> {
        require_authority(author)?;
        self.require_status(BEFORE_SUBMISSION)?;
        self.live_requirement(e.req_id)?;
        if matches!(
            e.status,
            RequirementStatus::Extracted | RequirementStatus::Assigned | RequirementStatus::InProgress
        ) {
            return Err(DomainError::StatusNotAllowed);
        }
        if let Some(req) = self.requirements.get_mut(&e.req_id) {
            let from = std::mem::replace(&mut req.status, e.status);
            req.override_reason = Some(e.reason.clone());
            self.note(author, at, e.req_id, HandChangeKind::StatusSet { from, to: e.status }, Some(&e.reason));
        }
        Ok(())
    }

    fn open_missing_item(&mut self, author: &Author, e: &MissingItemOpened) -> Result<(), DomainError> {
        self.require_status(BEFORE_SUBMISSION)?;
        let req = self.live_requirement(e.req_id)?;
        if !self.may_manage_gap(author, req.section_id, None) {
            return Err(DomainError::NotAllowed);
        }
        if self.missing_items.contains_key(&e.item_id) {
            return Err(DomainError::DuplicateId);
        }
        if self.missing_items.values().any(|i| i.req_id == e.req_id && i.status.is_open()) {
            return Err(DomainError::MissingItemAlreadyOpen);
        }
        self.missing_items.insert(
            e.item_id,
            MissingItem {
                item_id: e.item_id,
                req_id: e.req_id,
                brief: e.brief.clone(),
                required_format: e.required_format.clone(),
                standard_ref: e.standard_ref.clone(),
                source_hint: e.source_hint.clone(),
                owner_key_id: e.owner_key_id,
                status: MissingItemStatus::Open,
            },
        );
        Ok(())
    }

    fn open_item_managed_by(&self, author: &Author, item_id: MissingItemId) -> Result<&MissingItem, DomainError> {
        let item = self.missing_items.get(&item_id).ok_or(DomainError::UnknownReference)?;
        if !item.status.is_open() {
            return Err(DomainError::MissingItemClosed);
        }
        let section_id = self.requirements.get(&item.req_id).ok_or(DomainError::UnknownReference)?.section_id;
        if self.may_manage_gap(author, section_id, Some(item.owner_key_id)) {
            Ok(item)
        } else {
            Err(DomainError::NotAllowed)
        }
    }

    fn request_missing_item(&mut self, author: &Author, item_id: MissingItemId) -> Result<(), DomainError> {
        if self.open_item_managed_by(author, item_id)?.status != MissingItemStatus::Open {
            return Err(DomainError::MissingItemClosed);
        }
        if let Some(item) = self.missing_items.get_mut(&item_id) {
            item.status = MissingItemStatus::Requested;
        }
        Ok(())
    }

    fn resolve_missing_item(
        &mut self,
        author: &Author,
        at: UtcMillis,
        e: &MissingItemResolved,
    ) -> Result<(), DomainError> {
        let req_id = self.open_item_managed_by(author, e.item_id)?.req_id;
        if let Some(item) = self.missing_items.get_mut(&e.item_id) {
            item.status = MissingItemStatus::Resolved { resolved_at: at, evidence: e.evidence.clone() };
        }
        if let Some(req) = self.requirements.get_mut(&req_id)
            && req.is_live()
            && req.evidence.iter().all(|ev| ev.evidence_id != e.evidence.evidence_id)
        {
            req.evidence.push(e.evidence.clone());
        }
        Ok(())
    }

    fn waive_missing_item(&mut self, author: &Author, at: UtcMillis, e: &MissingItemWaived) -> Result<(), DomainError> {
        require_authority(author)?;
        self.open_item_managed_by(author, e.item_id)?;
        if let Some(item) = self.missing_items.get_mut(&e.item_id) {
            let was_requested = item.status == MissingItemStatus::Requested;
            item.status = MissingItemStatus::Waived { reason: e.reason.clone(), waived_by: author.key_id };
            let (req_id, brief) = (item.req_id, item.brief.clone());
            self.note(author, at, req_id, HandChangeKind::ItemWaived { brief, was_requested }, Some(&e.reason));
        }
        Ok(())
    }

    fn note(
        &mut self,
        author: &Author,
        at: UtcMillis,
        req_id: ReqId,
        what: HandChangeKind,
        reason: Option<&NonEmptyText>,
    ) {
        let Some(lead) = self.lead_input(req_id) else { return };
        let (reason, changed_by) = (reason.cloned(), author.key_id);
        self.hand_changes.push(HandChange { req_id, what, reason, lead, changed_by, changed_at: at });
    }

    /// The section of a requirement, its latest draft, and what the lead claims for the requirement now.
    pub fn lead_input(&self, req_id: ReqId) -> Option<LeadInput> {
        let section = self.sections.get(&self.requirements.get(&req_id)?.section_id)?;
        let draft = section.versions.last().map(|version| LeadDraft {
            version_id: version.version_id,
            status: self.claimed_with(section, version.seq, req_id),
        });
        Some(LeadInput { section_id: section.section_id, draft })
    }

    /// What the lead of `section` claimed for a requirement as long as draft `seq` was the latest. A draft that says
    /// nothing about it leaves the claim as it was.
    pub fn claimed_with(&self, section: &Section, seq: u32, req_id: ReqId) -> Option<RequirementStatus> {
        self.claimed_of(section, seq, req_id, |_| true)
    }

    /// As [`Self::claimed_with`], from the entries of `lead_claims` that `held` names by their place.
    fn claimed_of(
        &self,
        section: &Section,
        seq: u32,
        req_id: ReqId,
        held: impl Fn(usize) -> bool,
    ) -> Option<RequirementStatus> {
        let by_then = |(place, claim): &(usize, &LeadClaim)| {
            claim.req_id == req_id
                && held(*place)
                && section.versions.iter().any(|v| v.version_id == claim.version_id && v.seq <= seq)
        };
        self.lead_claims.iter().enumerate().rfind(by_then).map(|(_, claim)| claim.status)
    }

    /// Takes the drafts and the claims that their author did not hold out of the changes by hand from place `noted` on.
    pub(crate) fn keep_what_was_held(
        &mut self,
        noted: usize,
        draft_held: impl Fn(VersionId) -> bool,
        claim_held: impl Fn(usize) -> bool,
    ) {
        for place in noted..self.hand_changes.len() {
            let HandChange { req_id, lead, .. } = &self.hand_changes[place];
            let latest = self.sections.get(&lead.section_id).and_then(|section| {
                let version = section.versions.iter().rfind(|v| draft_held(v.version_id))?;
                let status = self.claimed_of(section, version.seq, *req_id, &claim_held);
                Some(LeadDraft { version_id: version.version_id, status })
            });
            self.hand_changes[place].lead.draft = latest;
        }
    }

    fn next_round(&self) -> u32 {
        u32::try_from(self.approvals.len()).unwrap_or(u32::MAX).saturating_add(1)
    }

    fn import_for_polish(&mut self, author: &Author, at: UtcMillis, e: ImportedForPolish) -> Result<(), DomainError> {
        require_authority(author)?;
        self.require_status(&[TenderStatus::Open])?;
        if e.round != self.next_round() {
            return Err(DomainError::WrongRound);
        }
        self.round_in_progress = Some(RoundInProgress { round: e.round, imported_at: at });
        self.tender_mut()?.status = TenderStatus::WithAuthority;
        for section in self.sections.values_mut().filter(|s| !s.versions.is_empty()) {
            section.status = SectionStatus::WithAuthority;
        }
        Ok(())
    }

    fn release_approval(&mut self, author: &Author, at: UtcMillis, e: &ApprovalReleased) -> Result<(), DomainError> {
        require_authority(author)?;
        self.require_status(&[TenderStatus::WithAuthority])?;
        let round = self.round_in_progress.filter(|r| r.round == e.round).ok_or(DomainError::WrongRound)?;
        if self.approvals.iter().any(|a| a.approval_id == e.approval_id) {
            return Err(DomainError::DuplicateId);
        }
        // Approve is allowed with a blocking gap only when the Authority names it (UC-09).
        if !self.blocking_gaps(self.today(at)).is_subset(&e.acknowledged_gaps) {
            return Err(DomainError::GapsNotAcknowledged);
        }
        // A doubt that came while the bid pack was built. One that comes later stands beside the release.
        if self.open_doubts().next().is_some() {
            return Err(DomainError::OpenDoubt);
        }
        let stands_in = |made: &Insertion| Some((made.req_id, self.requirements.get(&made.req_id)?.section_id));
        let inserted_in =
            e.insertions.iter().map(stands_in).collect::<Option<_>>().ok_or(DomainError::UnknownReference)?;
        self.approvals.push(Approval {
            approval_id: e.approval_id,
            round: e.round,
            approved_by: author.key_id,
            imported_at: round.imported_at,
            approved_at: at,
            change_count: e.change_count,
            acknowledged_gaps: e.acknowledged_gaps.clone(),
            outputs: e.outputs.clone(),
            insertions: e.insertions.clone(),
            inserted_in,
            reviews: BTreeMap::new(),
        });
        self.round_in_progress = None;
        self.tender_mut()?.status = TenderStatus::Approved;
        Ok(())
    }

    fn decide_review(&mut self, author: &Author, e: ReviewDecided) -> Result<(), DomainError> {
        self.require_status(&[TenderStatus::Approved])?;
        self.own_section(e.section_id, author)?;
        if self.approvals.last().is_none_or(|a| a.approval_id != e.approval_id) {
            return Err(DomainError::UnknownReference);
        }
        if let Some(approval) = self.approvals.last_mut() {
            approval.reviews.insert(e.section_id, e.decision);
        }
        let accepted = e.decision == ReviewDecision::Accepted;
        if let Some(section) = self.sections.get_mut(&e.section_id) {
            section.status = if accepted { SectionStatus::Reviewed } else { SectionStatus::Published };
        }
        if !accepted {
            // The owner sent the release back, so a new round starts (UC-10).
            self.tender_mut()?.status = TenderStatus::Open;
        }
        Ok(())
    }

    fn record_outcome(&mut self, author: &Author, at: UtcMillis, e: OutcomeRecorded) -> Result<(), DomainError> {
        require_authority(author)?;
        let status = self.tender()?.status;
        let allowed = (status == TenderStatus::Submitted && e.outcome != Outcome::NoBid)
            || (BEFORE_SUBMISSION.contains(&status) && matches!(e.outcome, Outcome::Withdrawn | Outcome::NoBid));
        if !allowed {
            return Err(DomainError::WrongTenderState);
        }
        // Withdrawing while the Authority holds the draft abandons that round.
        self.round_in_progress = None;
        let tender = self.tender_mut()?;
        tender.status = TenderStatus::Closed;
        tender.outcome = Some(e.outcome);
        tender.lost_because = e.because.filter(|_| e.outcome != Outcome::Won);
        tender.closed_at = Some(at);
        tender.retention_until = Some(at.plus_days(e.retention_days));
        Ok(())
    }

    fn rotate_key_epoch(&mut self, author: &Author, e: &KeyEpochRotated) -> Result<(), DomainError> {
        require_authority(author)?;
        if e.new_epoch <= self.tender()?.key_epoch {
            return Err(DomainError::WrongKeyEpoch);
        }
        self.tender_mut()?.key_epoch = e.new_epoch;
        Ok(())
    }

    /// A valid request changes no state: whether the set shreds is the fold's to say.
    fn request_shred(&self, author: &Author, at: UtcMillis, e: TenderShredRequested) -> Result<(), DomainError> {
        match e.reason {
            ShredReason::RetentionReached => require_authority(author)?,
            ShredReason::ClientRequested if author.role != Role::Authority => return Err(DomainError::NotAllowed),
            ShredReason::ClientRequested if !author.attested => return Err(DomainError::NotAttested),
            ShredReason::ClientRequested => {}
        }
        // Closed means the outcome is recorded, so the Success Log entry exists (C-15).
        self.require_status(&[TenderStatus::Closed])?;
        let retention_until = self.tender()?.retention_until;
        if e.reason == ShredReason::RetentionReached && retention_until.is_none_or(|until| at < until) {
            return Err(DomainError::RetentionNotReached);
        }
        Ok(())
    }
}

/// Only the Authority confirms deadlines, sets milestones, approves, waives and rotates (C-10),
/// and only as the sequencer on its spine: the same act from any other device is refused.
fn require_authority(author: &Author) -> Result<(), DomainError> {
    match author.role {
        Role::Authority if author.is_authority() => Ok(()),
        Role::Authority => Err(DomainError::NotSequencer),
        _ => Err(DomainError::NotAllowed),
    }
}
