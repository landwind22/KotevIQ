//! The five commands the interface calls, as plain functions over the folded tender state.
//!
//! Each reply matches `apps/desktop/src/bindings/schema.ts` field for field; the committed
//! fixtures prove it from both sides. The interface never scores: readiness arrives as basis
//! points with the band and the thresholds beside it. No reply carries a path.

use std::collections::{BTreeMap, BTreeSet};

use kotev_app::ports::{LocalPolicy as _, ReadinessCalculator as _, WorkPackStore as _};
use kotev_crypto::directory::{DeviceStatus, DirectoryEntry};
use kotev_domain::ids::{DocId, KeyId, SectionId, WorkpackId};
use kotev_domain::org::{Department, KeyHolder, KeyStatus, Role};
use kotev_domain::readiness::{Band, BandThresholds, ScoreLine, TenderReadiness};
use kotev_domain::state::TenderState;
use kotev_domain::tender::{
    MissingItem, NonEmptyText, PageNo, Requirement, Section, Tender, TenderDocument, TenderStatus,
};
use kotev_domain::time::{TzName, UtcMillis};
use kotev_readiness::Rail;
use serde::Serialize;

use crate::app::{App, SyncReport};
use crate::error::{CommandError, ErrorCode};

/// Who is signed in on this PC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionView {
    pub key_id: KeyId,
    pub person: NonEmptyText,
    pub role: Role,
    pub department: Option<Department>,
    pub time_zone: TzName,
    pub current_tender_id: Option<WorkpackId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SyncStatusView {
    pub last_synced_at: Option<UtcMillis>,
    /// Whether the Work Pack folder can be reached now.
    pub online: bool,
    /// What the window's last pass of sync and reminders found, until its next pass; `None`
    /// before the first (ADR-0049).
    pub last_pass: Option<PassView>,
}

/// What one pass of the window found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct PassView {
    pub at: UtcMillis,
    /// [`SyncReport::raises_n_17`].
    pub n_17: bool,
    /// [`SyncReport::raises_n_19`].
    pub n_19: bool,
    /// How many [`SyncReport::succession_unchecked`] names.
    pub succession_unchecked: usize,
    pub failure: Option<CommandError>,
}

impl PassView {
    /// What a pass that started `at` found in its sync and its due check. The sync's failure is
    /// named first, then the first Work Pack whose pull failed.
    pub(crate) fn of<T>(
        at: UtcMillis,
        synced: &Result<SyncReport, CommandError>,
        delivered: &Result<T, CommandError>,
    ) -> Self {
        let found = synced.as_ref().ok();
        let pull_failed = found.and_then(|report| report.failed.values().next()).cloned().map(CommandError::from);
        Self {
            at,
            n_17: found.is_some_and(SyncReport::raises_n_17),
            n_19: found.is_some_and(SyncReport::raises_n_19),
            succession_unchecked: found.map_or(0, |report| report.succession_unchecked().len()),
            failure: synced.as_ref().err().copied().or(pull_failed).or(delivered.as_ref().err().copied()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SectionReadinessView {
    pub section_id: SectionId,
    pub basis_points: Option<u16>,
    pub band: Option<Band>,
    pub gate_open: u32,
    pub lines: Vec<ScoreLine>,
}

/// The Compliance Rail's result as the interface shows it. The raw tally can exceed what a
/// JavaScript number holds exactly, so it stays here and only basis points cross.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReadinessView {
    pub basis_points: Option<u16>,
    pub band: Option<Band>,
    pub blocked: bool,
    pub sections: Vec<SectionReadinessView>,
    pub computed_at: UtcMillis,
    pub thresholds: BandThresholds,
}

impl ReadinessView {
    fn of(readiness: &TenderReadiness, thresholds: BandThresholds) -> Self {
        Self {
            basis_points: readiness.tally.basis_points(),
            band: readiness.band,
            blocked: readiness.blocked,
            sections: readiness
                .sections
                .iter()
                .map(|s| SectionReadinessView {
                    section_id: s.section_id,
                    basis_points: s.tally.basis_points(),
                    band: s.band,
                    gate_open: s.gate_open,
                    lines: s.lines.clone(),
                })
                .collect(),
            computed_at: readiness.computed_at,
            thresholds,
        }
    }
}

/// The Authority's and the Bid Manager's view of a whole tender.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AuthorityDeskView {
    pub tender: Tender,
    pub readiness: ReadinessView,
    pub sections: Vec<Section>,
    pub requirements: Vec<Requirement>,
    pub missing_items: Vec<MissingItem>,
    pub key_holders: Vec<KeyHolder>,
}

/// Past bids and Reference Library items offered for a requirement. No source of material
/// is wired into the desktop yet, so the type has no value and the list is always empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Material {}

/// A department lead's own section and nothing else (C-11). Its readiness is the desk's for
/// this section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SectionWorkspaceView {
    pub tender: Tender,
    pub section: Section,
    pub readiness: SectionReadinessView,
    pub thresholds: BandThresholds,
    pub requirements: Vec<Requirement>,
    pub documents: Vec<TenderDocument>,
    pub material: Vec<Material>,
}

/// A page of a tender document the shell's viewer may open for this key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourcePage {
    pub workpack_id: WorkpackId,
    pub doc_id: DocId,
    pub page: PageNo,
}

const NOT_FOUND: CommandError = CommandError::new(ErrorCode::NotFound);
const NOT_ALLOWED: CommandError = CommandError::new(ErrorCode::NotAllowed);

impl App {
    /// The key holder signed in on this PC.
    pub fn session(&self) -> Result<SessionView, CommandError> {
        let actor = self.actor()?;
        let current = self.current_tender()?;
        let department = current.as_ref().and_then(|state| owned_department(state, actor.key_id));
        Ok(SessionView {
            key_id: actor.key_id,
            person: person(actor.role, department)?,
            role: actor.role,
            department,
            time_zone: self.time_zone.clone(),
            current_tender_id: current.and_then(|state| state.tender.map(|t| t.tender_id)),
        })
    }

    pub fn sync_status(&self) -> Result<SyncStatusView, CommandError> {
        Ok(SyncStatusView {
            last_synced_at: self.last_synced_at()?,
            online: self.workpack_folder_reachable(),
            last_pass: *self.lock_last_pass(),
        })
    }

    /// The whole tender, for the Authority and the Bid Manager only.
    pub fn authority_desk(&self, tender_id: WorkpackId) -> Result<AuthorityDeskView, CommandError> {
        if !self.actor()?.runs_the_bid() {
            return Err(NOT_ALLOWED);
        }
        let (_, state) = self.tender(tender_id)?;
        let tender = state.tender.clone().ok_or(NOT_FOUND)?;
        Ok(AuthorityDeskView {
            tender,
            readiness: self.readiness(&state)?,
            sections: state.sections.values().cloned().collect(),
            requirements: state.requirements.values().cloned().collect(),
            missing_items: state.missing_items.values().cloned().collect(),
            key_holders: self.key_holders(&state)?,
        })
    }

    /// The section the signed-in key owns, its requirements and the documents they cite. The
    /// section is chosen here from the key, never from the interface (C-11).
    pub fn my_section(&self, tender_id: WorkpackId) -> Result<SectionWorkspaceView, CommandError> {
        let key_id = self.actor()?.key_id;
        let (_, state) = self.tender(tender_id)?;
        let tender = state.tender.clone().ok_or(NOT_FOUND)?;
        let Workspace { section, requirements, documents } = workspace(&state, key_id)?;
        let ReadinessView { sections, thresholds, .. } = self.readiness(&state)?;
        let readiness = sections.into_iter().find(|s| s.section_id == section.section_id).ok_or(NOT_FOUND)?;
        Ok(SectionWorkspaceView {
            tender,
            section,
            readiness,
            thresholds,
            requirements,
            documents,
            material: Vec::new(),
        })
    }

    fn readiness(&self, state: &TenderState) -> Result<ReadinessView, CommandError> {
        let thresholds = self.store.org_policy()?.bands;
        Ok(ReadinessView::of(&Rail.compute(state, thresholds, self.clock.now()), thresholds))
    }

    /// Checks that this key may open a page of a tender document. The shell's viewer opens it;
    /// the interface never sees the file.
    pub fn open_source(&self, doc_id: DocId, page: PageNo) -> Result<SourcePage, CommandError> {
        let actor = self.actor()?;
        for workpack_id in self.workpacks()? {
            let state = self.service.view(workpack_id)?.state;
            let Some(document) = state.documents.get(&doc_id) else { continue };
            if live(&state).is_none() {
                return Err(CommandError::new(ErrorCode::Shredded));
            }
            let visible =
                actor.runs_the_bid() || workspace(&state, actor.key_id)?.documents.iter().any(|d| d.doc_id == doc_id);
            if !visible {
                return Err(NOT_ALLOWED);
            }
            if document.pages.is_some_and(|pages| page.get() > pages) {
                return Err(CommandError::new(ErrorCode::Invalid));
            }
            return Ok(SourcePage { workpack_id, doc_id, page });
        }
        Err(NOT_FOUND)
    }

    /// The tender with this ID among the Work Packs this PC holds; its ID is its Work Pack's.
    /// Of a shredded tender the store keeps only a tombstone, which is how the interface can
    /// say what happened to it.
    fn tender(&self, tender_id: WorkpackId) -> Result<(WorkpackId, TenderState), CommandError> {
        if !self.workpacks()?.contains(&tender_id) {
            return Err(NOT_FOUND);
        }
        if self.store.shredded(tender_id)?.is_some() {
            return Err(CommandError::new(ErrorCode::Shredded));
        }
        let state = self.service.view(tender_id)?.state;
        if state.tender.is_none() {
            return Err(NOT_FOUND);
        }
        live(&state).ok_or(CommandError::new(ErrorCode::Shredded))?;
        Ok((tender_id, state))
    }

    /// The newest tender on this PC that is not shredded.
    fn current_tender(&self) -> Result<Option<TenderState>, CommandError> {
        let mut newest: Option<(UtcMillis, TenderState)> = None;
        for workpack_id in self.workpacks()? {
            let state = self.service.view(workpack_id)?.state;
            let Some(created_at) = live(&state).map(|t| t.created_at) else { continue };
            if newest.as_ref().is_none_or(|(at, _)| created_at > *at) {
                newest = Some((created_at, state));
            }
        }
        Ok(newest.map(|(_, state)| state))
    }

    /// Every key of the directory in force, with its active PC if it has one.
    fn key_holders(&self, state: &TenderState) -> Result<Vec<KeyHolder>, CommandError> {
        let directory = self.org.current()?;
        let mut by_key: BTreeMap<KeyId, &DirectoryEntry> = BTreeMap::new();
        for entry in directory.entries() {
            let held = by_key.entry(entry.key_id).or_insert(entry);
            if entry.status == DeviceStatus::Active {
                *held = entry;
            }
        }
        by_key
            .into_values()
            .map(|entry| {
                let department = owned_department(state, entry.key_id);
                Ok(KeyHolder {
                    key_id: entry.key_id,
                    person: person(entry.role, department)?.as_str().to_owned(),
                    role: entry.role,
                    department,
                    // The directory says only whether a PC takes part now, and an inactive one
                    // can be listed again, so "suspended" is as far as it can be read.
                    status: if entry.status == DeviceStatus::Active { KeyStatus::Active } else { KeyStatus::Suspended },
                    device_id: Some(entry.device.device_id),
                    activated_at: None,
                    revoked_at: None,
                })
            })
            .collect()
    }
}

fn live(state: &TenderState) -> Option<&Tender> {
    state.tender.as_ref().filter(|t| t.status != TenderStatus::Shredded)
}

fn owned_department(state: &TenderState, key_id: KeyId) -> Option<Department> {
    state.sections.values().find(|s| s.owner_key_id == key_id).map(|s| s.department)
}

/// shortcut: the signed device directory carries no names, so a key holder is shown by role and
/// department; show the organisation's own reference once the key ring is synced.
fn person(role: Role, department: Option<Department>) -> Result<NonEmptyText, CommandError> {
    let label = match (role, department) {
        (Role::Authority, _) => "Authority",
        (Role::BidManager, _) => "Bid Manager",
        (Role::DepartmentLead, Some(Department::QaQc)) => "QA and QC lead",
        (Role::DepartmentLead, Some(Department::Hse)) => "HSE lead",
        (Role::DepartmentLead, Some(Department::Finance)) => "Finance lead",
        (Role::DepartmentLead, Some(Department::CoreTechnical)) => "Core technical lead",
        (Role::DepartmentLead, Some(Department::LegalHrNationalContent)) => "Legal, HR and national content lead",
        (Role::DepartmentLead, None) => "Department lead",
    };
    NonEmptyText::new(label).map_err(|_| CommandError::new(ErrorCode::Invalid))
}

struct Workspace {
    section: Section,
    requirements: Vec<Requirement>,
    documents: Vec<TenderDocument>,
}

fn workspace(state: &TenderState, key_id: KeyId) -> Result<Workspace, CommandError> {
    let section = state.sections.values().find(|s| s.owner_key_id == key_id).ok_or(NOT_FOUND)?.clone();
    let mine = |r: &&Requirement| r.section_id == section.section_id || r.shared_with.contains(&section.section_id);
    let requirements: Vec<Requirement> = state.requirements.values().filter(mine).cloned().collect();
    let cited: BTreeSet<DocId> = requirements.iter().map(|r| r.doc_id).collect();
    let documents =
        cited.iter().filter_map(|id| state.documents.get(id)).map(display_only).collect::<Result<_, _>>()?;
    Ok(Workspace { section, requirements, documents })
}

/// A document as the interface may see it: its name without any folder. A peer's event is
/// untrusted, and the domain does not refuse a name with a path in it.
fn display_only(document: &TenderDocument) -> Result<TenderDocument, CommandError> {
    let file_name = document
        .file_name
        .as_str()
        .rsplit(['/', '\\'])
        .find_map(|part| NonEmptyText::new(part).ok())
        .ok_or(CommandError::new(ErrorCode::Corrupt))?;
    Ok(TenderDocument { file_name, ..document.clone() })
}

#[cfg(test)]
mod tests {
    use kotev_domain::fold::Reports;
    use kotev_domain::ids::EventId;
    use kotev_domain::tender::{DocKind, ReadabilityReport};
    use kotev_sync::PullReport;
    use kotev_testkit::fixtures::{id, sha, text, ts};

    use super::*;

    #[test]
    fn adr_0049_a_pass_keeps_both_alerts_what_was_left_unchecked_and_the_syncs_failure_first() {
        let at = ts("2027-02-02T09:00:00Z");
        let unchecked = (1..=2).map(|n| EventId::from_bytes([n; 32])).collect();
        let pulled = PullReport {
            reports: Reports { succession_unchecked: unchecked, ..Reports::default() },
            ..PullReport::default()
        };
        let eleven_minutes_ahead = Some(11 * 60_000);
        let report = SyncReport {
            pulled: BTreeMap::from([(WorkpackId::from_bytes([1; 32]), pulled)]),
            clock_offset_ms: eleven_minutes_ahead,
            ..SyncReport::default()
        };
        let pass = PassView::of(at, &Ok(report), &Ok(()));
        assert_eq!((pass.at, pass.n_17, pass.n_19, pass.succession_unchecked, pass.failure), (at, true, true, 2, None));
        assert!(!PassView::of(at, &Ok(SyncReport::default()), &Ok(())).n_17);

        let (sync_failed, due_check_failed) =
            (CommandError::new(ErrorCode::NotEnrolled), CommandError::new(ErrorCode::Unavailable));
        assert_eq!(PassView::of(at, &Err(sync_failed), &Err::<(), _>(due_check_failed)).failure, Some(sync_failed));
        let quiet = Ok(SyncReport::default());
        assert_eq!(PassView::of(at, &quiet, &Err::<(), _>(due_check_failed)).failure, Some(due_check_failed));
    }

    fn named(name: &str) -> TenderDocument {
        TenderDocument {
            doc_id: id(1),
            file_name: text(name),
            sha256: sha(1),
            pages: Some(2),
            kind: DocKind::Main,
            readability: ReadabilityReport::default(),
            received_at: ts("2027-02-01T09:00:00Z"),
        }
    }

    #[test]
    fn c_19_a_document_reaches_the_interface_without_its_folder() {
        for name in ["C:\\Users\\bm\\Bids\\ITT.pdf", "/home/bm/bids/ITT.pdf", "Bids/ITT.pdf/", "ITT.pdf"] {
            assert_eq!(display_only(&named(name)).unwrap().file_name, text("ITT.pdf"), "{name}");
        }
        assert_eq!(display_only(&named("/ \\ /")).unwrap_err().code, ErrorCode::Corrupt);
    }
}
