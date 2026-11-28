//! The state of one tender, as a pure function of its set of events.
//!
//! Every PC folds the same events in the same order and reaches the same state, whatever
//! order they arrived in. One function, `TenderState::apply`, holds every rule: a local
//! command is checked by applying it to a copy, and a synced event is applied or rejected
//! by the same code. An event is validated completely before anything is changed.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::error::DomainError;
use crate::event::{
    ApprovalReleased, CutOff, DeadlineChanged, DeadlineConfirmed, DocumentAdded, Draft, EventBody, EventMeta,
    EventPayload, ImportedForPolish, KeyEpochRotated, ManifestPublished, MilestoneSet, MissingItemOpened,
    MissingItemResolved, MissingItemWaived, OutcomeRecorded, RecordedEvent, RequirementOverridden,
    RequirementReassigned, RequirementsExtracted, ReviewDecided, SectionVersionPublished, ShredReason, TenderCreated,
    TenderShredRequested,
};
use crate::hlc::Hlc;
use crate::ids::{DeviceId, DocId, EventId, KeyId, MilestoneId, MissingItemId, ReqId, Salt, SectionId, WorkpackId};
use crate::org::{Actor, Roster};
use crate::tender::{
    Approval, Confidence, ConfirmedDeadline, DeadlineChange, DocKind, Milestone, MissingItem, MissingItemStatus,
    Outcome, Requirement, RequirementStatus, ReviewDecision, Section, SectionStatus, SectionVersion, Tender,
    TenderDocument, TenderStatus,
};
use crate::time::{PlainDate, UtcMillis};

const BEFORE_SUBMISSION: &[TenderStatus] =
    &[TenderStatus::Draft, TenderStatus::Open, TenderStatus::WithAuthority, TenderStatus::Approved];
const DEADLINE_CONFIRMED: &[TenderStatus] = &[TenderStatus::Open, TenderStatus::WithAuthority, TenderStatus::Approved];

/// The Authority has imported the combined draft and not yet approved it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoundInProgress {
    pub round: u32,
    pub imported_at: UtcMillis,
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
    /// PCs a key rotation removed, each with the last sequence number accepted from it. The
    /// fold fills this in before it applies any event (see [`Fold::of`]). `apply` never
    /// changes it.
    pub removed_devices: BTreeMap<DeviceId, u64>,
}

impl TenderState {
    /// Whether `author` may write `body` now. Nothing changes.
    pub fn check(
        &self,
        workpack_id: WorkpackId,
        author: &Actor,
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
        author: &Actor,
        at: UtcMillis,
        body: &EventBody,
    ) -> Result<(), DomainError> {
        if let EventBody::TenderCreated(e) = body {
            return self.create(workpack_id, at, e);
        }
        if self.tender()?.status == TenderStatus::Shredded {
            return Err(DomainError::Shredded);
        }
        match body {
            EventBody::TenderCreated(_) => Err(DomainError::TenderExists),
            EventBody::DocumentAdded(e) => self.add_document(at, e),
            EventBody::RequirementsExtracted(e) => self.extract_requirements(author, at, e),
            EventBody::RequirementReassigned(e) => self.reassign_requirement(author, e),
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
            EventBody::ManifestPublished(e) => self.publish_manifest(author, at, e),
            EventBody::RequirementOverridden(e) => self.override_requirement(author, e),
            EventBody::MissingItemOpened(e) => self.open_missing_item(author, e),
            EventBody::MissingItemRequested(e) => self.request_missing_item(author, e.item_id),
            EventBody::MissingItemResolved(e) => self.resolve_missing_item(author, at, e),
            EventBody::MissingItemWaived(e) => self.waive_missing_item(author, e),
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
            EventBody::TenderShredRequested(e) => self.shred(author, at, *e),
        }
    }

    /// Requirements that block the tender today: live, pass/fail and not fully met (FR-41).
    pub fn blocking_gaps(&self, today: PlainDate) -> BTreeSet<ReqId> {
        self.requirements.values().filter(|r| r.blocks_gate(today)).map(|r| r.req_id).collect()
    }

    /// Today's date where the tender is: its confirmed zone, or UTC before confirmation.
    pub fn today(&self, at: UtcMillis) -> PlainDate {
        match self.tender.as_ref().and_then(|t| t.confirmed.as_ref()) {
            Some(confirmed) => at.date_in(&confirmed.deadline.tz),
            None => at.utc_date(),
        }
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

    fn live_requirement(&self, req_id: ReqId) -> Result<&Requirement, DomainError> {
        let req = self.requirements.get(&req_id).ok_or(DomainError::UnknownReference)?;
        if req.is_live() { Ok(req) } else { Err(DomainError::Superseded) }
    }

    /// A team key writes only into its own section (C-11).
    fn own_section(&self, section_id: SectionId, author: &Actor) -> Result<&Section, DomainError> {
        let section = self.sections.get(&section_id).ok_or(DomainError::UnknownReference)?;
        if section.owner_key_id == author.key_id { Ok(section) } else { Err(DomainError::NotAllowed) }
    }

    fn may_manage_gap(&self, author: &Actor, section_id: SectionId, item_owner: Option<KeyId>) -> bool {
        author.runs_the_bid()
            || item_owner == Some(author.key_id)
            || self.sections.get(&section_id).is_some_and(|s| s.owner_key_id == author.key_id)
    }

    fn create(&mut self, workpack_id: WorkpackId, at: UtcMillis, e: &TenderCreated) -> Result<(), DomainError> {
        if self.tender.is_some() {
            return Err(DomainError::TenderExists);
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
        author: &Actor,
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
        let mut retired = BTreeSet::new();
        for old in &e.superseded {
            self.live_requirement(old.req_id)?;
            if !retired.insert(old.req_id) {
                return Err(DomainError::DuplicateId);
            }
            if let crate::tender::Supersession::ReplacedBy(by) = old.by
                && !new_ids.contains(&by)
            {
                return Err(DomainError::UnknownReference);
            }
        }

        for old in &e.superseded {
            if let Some(req) = self.requirements.get_mut(&old.req_id) {
                req.superseded = Some(old.by);
            }
        }
        for new in &e.requirements {
            // The engine was unsure, so the Bid Manager confirms the department first (UC-01).
            let status = if new.confidence == Some(Confidence::Low) {
                RequirementStatus::Extracted
            } else {
                RequirementStatus::Assigned
            };
            self.requirements.insert(
                new.req_id,
                Requirement {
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
                    condition: new.condition.clone(),
                    weight: new.weight,
                    confidence: new.confidence,
                    status,
                    override_reason: None,
                    evidence: Vec::new(),
                    superseded: None,
                    extracted_at: at,
                },
            );
        }
        Ok(())
    }

    fn reassign_requirement(&mut self, author: &Actor, e: &RequirementReassigned) -> Result<(), DomainError> {
        if !author.runs_the_bid() {
            return Err(DomainError::NotAllowed);
        }
        self.require_status(BEFORE_SUBMISSION)?;
        self.live_requirement(e.req_id)?;
        if !self.sections.contains_key(&e.to_section_id) {
            return Err(DomainError::UnknownReference);
        }
        if let Some(req) = self.requirements.get_mut(&e.req_id) {
            if req.section_id != e.to_section_id {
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

    fn confirm_deadline(&mut self, author: &Actor, at: UtcMillis, e: &DeadlineConfirmed) -> Result<(), DomainError> {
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

    fn change_deadline(&mut self, author: &Actor, at: UtcMillis, e: &DeadlineChanged) -> Result<(), DomainError> {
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

    fn set_milestone(&mut self, author: &Actor, e: &MilestoneSet) -> Result<(), DomainError> {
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
        author: &Actor,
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

    fn publish_manifest(&mut self, author: &Actor, at: UtcMillis, e: &ManifestPublished) -> Result<(), DomainError> {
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
        let today = self.today(at);
        let mut covered = BTreeSet::new();
        for entry in &e.entries {
            if !covered.insert(entry.req_id) {
                return Err(DomainError::DuplicateId);
            }
            let req = self.live_requirement(entry.req_id)?;
            if req.section_id != section.section_id {
                return Err(DomainError::NotAllowed);
            }
            match entry.status {
                RequirementStatus::Extracted | RequirementStatus::Assigned => {
                    return Err(DomainError::StatusNotAllowed);
                }
                RequirementStatus::Met
                    if req.override_reason.is_none() && entry.evidence.iter().all(|ev| ev.is_expired(today)) =>
                {
                    return Err(DomainError::MetWithoutEvidence);
                }
                _ => {}
            }
        }
        for entry in &e.entries {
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

    fn override_requirement(&mut self, author: &Actor, e: &RequirementOverridden) -> Result<(), DomainError> {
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
            req.status = e.status;
            req.override_reason = Some(e.reason.clone());
        }
        Ok(())
    }

    fn open_missing_item(&mut self, author: &Actor, e: &MissingItemOpened) -> Result<(), DomainError> {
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
                due_date: e.due_date,
                status: MissingItemStatus::Open,
            },
        );
        Ok(())
    }

    fn open_item_managed_by(&self, author: &Actor, item_id: MissingItemId) -> Result<&MissingItem, DomainError> {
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

    fn request_missing_item(&mut self, author: &Actor, item_id: MissingItemId) -> Result<(), DomainError> {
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
        author: &Actor,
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

    fn waive_missing_item(&mut self, author: &Actor, e: &MissingItemWaived) -> Result<(), DomainError> {
        require_authority(author)?;
        self.open_item_managed_by(author, e.item_id)?;
        if let Some(item) = self.missing_items.get_mut(&e.item_id) {
            item.status = MissingItemStatus::Waived { reason: e.reason.clone(), waived_by: author.key_id };
        }
        Ok(())
    }

    fn next_round(&self) -> u32 {
        u32::try_from(self.approvals.len()).unwrap_or(u32::MAX).saturating_add(1)
    }

    fn import_for_polish(&mut self, author: &Actor, at: UtcMillis, e: ImportedForPolish) -> Result<(), DomainError> {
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

    fn release_approval(&mut self, author: &Actor, at: UtcMillis, e: &ApprovalReleased) -> Result<(), DomainError> {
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
        self.approvals.push(Approval {
            approval_id: e.approval_id,
            round: e.round,
            approved_by: author.key_id,
            imported_at: round.imported_at,
            approved_at: at,
            change_count: e.change_count,
            acknowledged_gaps: e.acknowledged_gaps.clone(),
            outputs: e.outputs.clone(),
            reviews: BTreeMap::new(),
        });
        self.round_in_progress = None;
        self.tender_mut()?.status = TenderStatus::Approved;
        Ok(())
    }

    fn decide_review(&mut self, author: &Actor, e: ReviewDecided) -> Result<(), DomainError> {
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

    fn record_outcome(&mut self, author: &Actor, at: UtcMillis, e: OutcomeRecorded) -> Result<(), DomainError> {
        require_authority(author)?;
        let status = self.tender()?.status;
        // Before submission the only outcome is to withdraw, which is how a client closes early (FR-88).
        let allowed = status == TenderStatus::Submitted
            || (BEFORE_SUBMISSION.contains(&status) && e.outcome == Outcome::Withdrawn);
        if !allowed {
            return Err(DomainError::WrongTenderState);
        }
        // Withdrawing while the Authority holds the draft abandons that round.
        self.round_in_progress = None;
        let tender = self.tender_mut()?;
        tender.status = TenderStatus::Closed;
        tender.outcome = Some(e.outcome);
        tender.closed_at = Some(at);
        tender.retention_until = Some(at.plus_days(e.retention_days));
        Ok(())
    }

    fn rotate_key_epoch(&mut self, author: &Actor, e: &KeyEpochRotated) -> Result<(), DomainError> {
        require_authority(author)?;
        if e.new_epoch != self.tender()?.key_epoch.saturating_add(1) {
            return Err(DomainError::WrongKeyEpoch);
        }
        // The Authority's own PC is replaced with the recovery kit, never by its own rotation (UC-13).
        if e.cut_offs.iter().any(|cut| cut.device_id == author.device_id) {
            return Err(DomainError::NotAllowed);
        }
        self.tender_mut()?.key_epoch = e.new_epoch;
        Ok(())
    }

    fn shred(&mut self, author: &Actor, at: UtcMillis, e: TenderShredRequested) -> Result<(), DomainError> {
        require_authority(author)?;
        // Closed means the outcome is recorded, so the Success Log entry exists (C-15).
        self.require_status(&[TenderStatus::Closed])?;
        let retention_until = self.tender()?.retention_until;
        if e.reason == ShredReason::RetentionReached && retention_until.is_none_or(|until| at < until) {
            return Err(DomainError::RetentionNotReached);
        }
        let tender = self.tender_mut()?;
        tender.status = TenderStatus::Shredded;
        tender.shredded_at = Some(at);
        Ok(())
    }
}

/// Only the Authority key confirms deadlines, sets milestones, approves, waives and rotates (C-10).
fn require_authority(author: &Actor) -> Result<(), DomainError> {
    if author.is_authority() { Ok(()) } else { Err(DomainError::NotAllowed) }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejection {
    pub event_id: EventId,
    pub reason: DomainError,
}

/// The result of folding a Work Pack's events.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fold {
    pub state: TenderState,
    pub applied: Vec<EventId>,
    /// Events every PC refuses for the same reason, kept so the user can be told (N-17).
    pub rejected: Vec<Rejection>,
    /// Events that wait for a parent, or for an earlier event of their own PC, that this PC
    /// has not received yet.
    pub pending: Vec<EventId>,
    /// The newest clock value among the applied events, so the next local event sorts after
    /// everything its author has seen. A refused or pending event does not move it.
    pub clock: Hlc,
    /// Applied events that no other applied event names as a parent.
    pub heads: BTreeSet<EventId>,
    /// The last sequence number settled for each PC. Its next event carries the number after.
    pub seqs: BTreeMap<DeviceId, u64>,
}

/// Who is writing the next local event, and when. The actor names the PC.
#[derive(Debug, Clone, Copy)]
pub struct Authoring<'a> {
    /// [`WorkpackId::ZERO`] for a creation event, which is named before its Work Pack exists.
    pub workpack_id: WorkpackId,
    pub actor: &'a Actor,
    pub now: UtcMillis,
    /// The last clock value this device wrote.
    pub local_clock: Hlc,
    /// Fresh random bytes for the payload.
    pub salt: Salt,
}

impl Fold {
    /// Folds a set of events into state. The result does not depend on the order given,
    /// and a duplicate event changes nothing.
    ///
    /// Events are taken in the order of their clock value, then device, then event ID. Four
    /// rules decide what each one does, and none of them trusts a clock value:
    ///
    /// 1. **Removal.** `cut_offs`, below in this module, reads every rotation first. From a removed PC, only the
    ///    events its removal had seen apply: those numbered up to the cut-off that the
    ///    rotation names, directly or through its parents, as events it was written after.
    ///    Every other event of that PC is refused. So a removed PC can write nothing new, and
    ///    can replace nothing it wrote, wherever a clock value would sort the event.
    /// 2. **Sequence.** A PC's events apply in the order of `EventMeta::seq`, from 1. The
    ///    next number is settled. A higher one waits as pending until the numbers before it
    ///    are settled earlier in the order. A lower or repeated one is refused, so of two
    ///    events with one device and number only one can apply: the one another PC has built
    ///    on (`displaced`, below), and failing that the first in the order.
    /// 3. **Parents.** An event waits as pending until every parent it names is settled.
    /// 4. **The tender rules.** A settled event is applied by [`TenderState::apply`] or
    ///    refused by it.
    ///
    /// A refused event counts as settled, so events that name it are not held up. It does not
    /// move the fold's clock and is not a head, so no later event has to sort after it or
    /// name it. A pending event does neither as well.
    pub fn of<'a>(roster: &Roster, events: impl IntoIterator<Item = &'a RecordedEvent>) -> Self {
        let mut ordered: Vec<&RecordedEvent> = events.into_iter().collect();
        ordered.sort_by_key(|e| (e.payload.hlc, e.meta.device_id, e.meta.event_id));
        let mut known = BTreeSet::new();
        ordered.retain(|e| known.insert(e.meta.event_id));

        let mut fold = Self::default();
        let removals = cut_offs(roster, &ordered);
        let displaced = displaced(&ordered, &removals);
        fold.state.removed_devices =
            removals.iter().map(|(device_id, removal)| (*device_id, removal.last_seq)).collect();
        let mut settled = BTreeSet::new();
        let mut device_clock: BTreeMap<DeviceId, Hlc> = BTreeMap::new();

        for event in ordered {
            let EventMeta { event_id, device_id, .. } = event.meta;
            let EventPayload { seq, hlc, .. } = event.payload;
            let last_seq = fold.seqs.get(&device_id).copied().unwrap_or(0);
            let refusal = if removals.get(&device_id).is_some_and(|removal| !removal.admits(event)) {
                Some(DomainError::NotAllowed)
            } else if seq <= last_seq || displaced.contains(&event_id) {
                Some(DomainError::SequenceReused)
            } else {
                None
            };
            if let Some(reason) = refusal {
                settled.insert(event_id);
                fold.rejected.push(Rejection { event_id, reason });
                continue;
            }
            let next_in_sequence = last_seq.checked_add(1) == Some(seq);
            if !next_in_sequence || !event.payload.prev_event_ids.iter().all(|parent| settled.contains(parent)) {
                fold.pending.push(event_id);
                continue;
            }
            settled.insert(event_id);
            fold.seqs.insert(device_id, seq);

            let in_order = device_clock.insert(device_id, hlc).is_none_or(|last| hlc > last);
            let verdict = if in_order {
                roster.author(event.payload.author_key_id, device_id).ok_or(DomainError::UnknownAuthor).and_then(
                    |actor| {
                        fold.state.apply(event.meta.workpack_id, &actor, event.payload.created_at, &event.payload.body)
                    },
                )
            } else {
                Err(DomainError::ClockNotIncreasing)
            };
            match verdict {
                Ok(()) => {
                    fold.applied.push(event_id);
                    fold.clock = fold.clock.max(hlc);
                    for parent in &event.payload.prev_event_ids {
                        fold.heads.remove(parent);
                    }
                    fold.heads.insert(event_id);
                }
                Err(reason) => fold.rejected.push(Rejection { event_id, reason }),
            }
        }
        fold
    }

    /// Writes the next local event, or refuses it by the same rules that judge synced events.
    /// The event has no name yet: the `EventNames` port gives it one from its content.
    pub fn author(&self, ctx: &Authoring<'_>, body: EventBody) -> Result<Draft, DomainError> {
        let device_id = ctx.actor.device_id;
        let seq = self.seqs.get(&device_id).copied().unwrap_or(0).checked_add(1).ok_or(DomainError::SequenceReused)?;
        if self.state.removed_devices.get(&device_id).is_some_and(|cut_off| seq > *cut_off) {
            return Err(DomainError::NotAllowed);
        }
        self.state.check(ctx.workpack_id, ctx.actor, ctx.now, &body)?;
        Ok(Draft {
            workpack_id: ctx.workpack_id,
            key_epoch: self.state.tender.as_ref().map_or(1, |t| t.key_epoch),
            device_id,
            payload: EventPayload {
                v: body.schema_version(),
                salt: ctx.salt,
                seq,
                hlc: ctx.local_clock.merge(self.clock, ctx.now)?,
                author_key_id: ctx.actor.key_id,
                created_at: ctx.now,
                prev_event_ids: self.heads.iter().copied().collect(),
                body,
            },
        })
    }
}

/// What a removal leaves standing of a removed PC's events.
#[derive(Debug, Default)]
struct Removal {
    /// The last sequence number accepted from the PC.
    last_seq: u64,
    /// Every event the rotations that removed the PC were written after.
    seen: BTreeSet<EventId>,
}

impl Removal {
    fn admits(&self, event: &RecordedEvent) -> bool {
        event.payload.seq <= self.last_seq && self.seen.contains(&event.meta.event_id)
    }
}

/// What stands of each removed PC's events: the one place that says whose removal counts.
///
/// A removal is a [`CutOff`] in a `KeyEpochRotated` event. It is read here, before any event
/// is applied, because a removed PC can give a new event any clock value, including one
/// that sorts before the rotation that removes it. Only a rotation whose author the roster
/// lists with the Authority role is read at all. The cut-offs are then settled outward from
/// the PC the Authority key is on now:
///
/// 1. Every cut-off the active Authority's PC declared counts, without condition.
/// 2. A PC that held the Authority key earlier and was itself cut off in a step before
///    this one: its rotations count when its own removal admits them, and no others. So
///    what a lost Authority PC rotated while it was the Authority still stands in a replay,
///    and what a thief rotates with it afterwards does not.
/// 3. A cut-off, once settled, is not changed by a PC settled in a later step. Within one
///    step the lowest number declared for a PC wins. The active Authority's PC is never cut
///    off, and no PC cuts itself off.
/// 4. An earlier Authority PC that no step has cut off still counts in full. This is the
///    time between losing the Authority's PC and the successor's first rotation: until
///    that rotation is folded, the lost PC writes and rotates as the Authority.
///
/// A sequence number alone would not pin what the removed PC wrote: it could sign a number
/// again, with an earlier clock value, and the copy would apply in place of the original.
/// So each removal also carries the events its rotation was written after, which are the
/// rotation's parents and theirs in turn. Those are signed by the Authority's PC inside the
/// rotation, and they are exactly the removed PC's events that had applied on that PC.
///
/// The result depends only on the roster and the set of events, never on the order they
/// arrived in, and not on whether a rotation went on to move the key epoch.
fn cut_offs(roster: &Roster, events: &[&RecordedEvent]) -> BTreeMap<DeviceId, Removal> {
    let by_id: BTreeMap<EventId, &RecordedEvent> = events.iter().map(|e| (e.meta.event_id, *e)).collect();
    let mut declared: BTreeMap<DeviceId, Vec<(&RecordedEvent, &[CutOff])>> = BTreeMap::new();
    for event in events {
        if let EventBody::KeyEpochRotated(rotation) = &event.payload.body
            && roster.author(event.payload.author_key_id, event.meta.device_id).is_some_and(|a| a.is_authority())
        {
            declared.entry(event.meta.device_id).or_default().push((event, &rotation.cut_offs));
        }
    }
    let active = roster.active_authority();
    let mut unheard: BTreeSet<DeviceId> = declared.keys().copied().collect();
    let mut settled: BTreeMap<DeviceId, Removal> = BTreeMap::new();
    let mut step: Vec<DeviceId> = active.into_iter().collect();
    loop {
        if step.is_empty() {
            step = std::mem::take(&mut unheard).into_iter().collect();
            if step.is_empty() {
                return settled;
            }
        }
        let mut found: BTreeMap<DeviceId, Removal> = BTreeMap::new();
        for declarer in &step {
            unheard.remove(declarer);
            let own = settled.get(declarer);
            let counted = declared
                .get(declarer)
                .into_iter()
                .flatten()
                .filter(|(rotation, _)| own.is_none_or(|removal| removal.admits(rotation)));
            for (rotation, cuts) in counted {
                let seen = ancestors(rotation, &by_id);
                for cut in *cuts {
                    let open = Some(cut.device_id) != active
                        && cut.device_id != *declarer
                        && !settled.contains_key(&cut.device_id);
                    if open {
                        let removal =
                            found.entry(cut.device_id).or_insert(Removal { last_seq: u64::MAX, seen: BTreeSet::new() });
                        removal.last_seq = removal.last_seq.min(cut.last_seq);
                        removal.seen.extend(&seen);
                    }
                }
            }
        }
        step = found.keys().filter(|device_id| unheard.contains(device_id)).copied().collect();
        settled.extend(found);
    }
}

/// Every event `event` was written after: its parents, and theirs in turn.
fn ancestors(event: &RecordedEvent, by_id: &BTreeMap<EventId, &RecordedEvent>) -> BTreeSet<EventId> {
    let mut seen = BTreeSet::new();
    let mut open = event.payload.prev_event_ids.clone();
    while let Some(event_id) = open.pop() {
        if seen.insert(event_id)
            && let Some(parent) = by_id.get(&event_id)
        {
            open.extend(&parent.payload.prev_event_ids);
        }
    }
    seen
}

/// The events that lose their sequence number to another event of the same PC.
///
/// A PC's modified client can sign one number twice and give the second event an earlier
/// clock value, to put it in the place of the first. Where exactly one of the events with a
/// number has been built on by another PC, that one keeps the number and the others are
/// refused wherever they sort. "Built on" means that an event signed by a different PC,
/// and one its own removal admits, names it as a parent directly or through its parents.
/// Its author cannot make that true after the fact, so what the team has seen and worked on
/// top of cannot be exchanged underneath it.
///
/// Where none or several have been built on, nothing is settled here and the first in the
/// fold's order takes the number. That leaves two cases open: an event no other PC has
/// built on yet, and two key holders who sign for each other.
fn displaced(events: &[&RecordedEvent], removals: &BTreeMap<DeviceId, Removal>) -> BTreeSet<EventId> {
    let mut numbered: BTreeMap<(DeviceId, u64), Vec<&RecordedEvent>> = BTreeMap::new();
    for event in events {
        numbered.entry((event.meta.device_id, event.payload.seq)).or_default().push(event);
    }
    numbered.retain(|_, sharing| sharing.len() > 1);
    if numbered.is_empty() {
        return BTreeSet::new();
    }
    let mut children: BTreeMap<EventId, Vec<&RecordedEvent>> = BTreeMap::new();
    for event in events {
        for parent in &event.payload.prev_event_ids {
            children.entry(*parent).or_default().push(event);
        }
    }
    let counts = |event: &RecordedEvent| removals.get(&event.meta.device_id).is_none_or(|r| r.admits(event));
    let built_on = |event: &RecordedEvent| {
        let (mut seen, mut open) = (BTreeSet::new(), vec![event.meta.event_id]);
        while let Some(event_id) = open.pop() {
            for child in children.get(&event_id).into_iter().flatten() {
                if child.meta.device_id != event.meta.device_id && counts(child) {
                    return true;
                }
                if seen.insert(child.meta.event_id) {
                    open.push(child.meta.event_id);
                }
            }
        }
        false
    };
    let mut displaced = BTreeSet::new();
    for sharing in numbered.values() {
        let kept: Vec<EventId> = sharing.iter().filter(|e| built_on(e)).map(|e| e.meta.event_id).collect();
        if let [kept] = kept[..] {
            displaced.extend(sharing.iter().map(|e| e.meta.event_id).filter(|event_id| *event_id != kept));
        }
    }
    displaced
}
