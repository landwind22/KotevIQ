//! Who owns each section of a tender (FR-03): chosen when the tender is opened, and changed later
//! when someone leaves or the work moves. A tender has one section a department, so a department
//! names a section here, and the window needs no section ID for a tender that does not exist yet.

use std::collections::{BTreeMap, BTreeSet};

use kotev_app::ports::WorkPackStore as _;
use kotev_domain::event::{EventBody, SectionReassigned, SectionSeed};
use kotev_domain::ids::{KeyId, SectionId, WorkpackId};
use kotev_domain::org::{Department, Role};
use kotev_domain::state::TenderState;
use kotev_domain::tender::{NonEmptyText, Requirement, Section, TenderStatus};
use kotev_domain::time::UtcMillis;
use serde::{Deserialize, Serialize};

use crate::app::App;
use crate::error::{CommandError, ErrorCode};

const NOT_FOUND: CommandError = CommandError::new(ErrorCode::NotFound);
const NOT_ALLOWED: CommandError = CommandError::new(ErrorCode::NotAllowed);
const INVALID: CommandError = CommandError::new(ErrorCode::Invalid);

/// The sections `key_id` owns, in the order of their departments. One key can own several.
pub(crate) fn owned_sections(state: &TenderState, key_id: KeyId) -> impl Iterator<Item = &Section> {
    let mut owned: Vec<_> = state.sections.values().filter(|s| s.owner_key_id == key_id).collect();
    owned.sort_by_key(|s| s.department);
    owned.into_iter()
}

/// The section `section_id`, if `key_id` owns it.
pub(crate) fn owned_section(
    state: &TenderState,
    key_id: KeyId,
    section_id: SectionId,
) -> Result<&Section, CommandError> {
    state.sections.get(&section_id).filter(|s| s.owner_key_id == key_id).ok_or(NOT_FOUND)
}

pub(crate) fn belongs_to(requirement: &Requirement, section_id: SectionId) -> bool {
    requirement.section_id == section_id || requirement.shared_with.contains(&section_id)
}

/// What a key that does not run the bid may read: the requirements of every section it owns, and
/// those shared with one (C-11). A key that owns none finds nothing.
pub(crate) fn visible_requirements(state: &TenderState, key_id: KeyId) -> Result<Vec<&Requirement>, CommandError> {
    let mine: Vec<SectionId> = owned_sections(state, key_id).map(|s| s.section_id).collect();
    if mine.is_empty() {
        return Err(NOT_FOUND);
    }
    Ok(state.requirements.values().filter(|r| mine.iter().any(|id| belongs_to(r, *id))).collect())
}

/// One section and the key it is given to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "shell", derive(specta::Type))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SectionOwnerInput {
    #[cfg_attr(feature = "shell", specta(type = String))]
    pub department: Department,
    #[cfg_attr(feature = "shell", specta(type = String))]
    pub key_id: KeyId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SectionOwnerView {
    pub department: Department,
    pub key_id: KeyId,
    pub person: NonEmptyText,
    /// Whether this key still has a PC in use. A section whose owner has left needs another.
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OwnerChoiceView {
    pub key_id: KeyId,
    pub person: NonEmptyText,
    pub role: Role,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SectionOwnersView {
    /// False once the Authority holds the draft, for anyone else, and for everyone after submission.
    pub can_change: bool,
    pub owners: Vec<SectionOwnerView>,
    /// Everyone a section can be given to.
    pub people: Vec<OwnerChoiceView>,
}

impl App {
    /// The owners of a tender's sections, or the ones a new tender would start with, and the people
    /// to choose from. For those who run the bid.
    pub fn section_owners_view(&self, tender_id: Option<WorkpackId>) -> Result<SectionOwnersView, CommandError> {
        let actor = self.actor()?;
        if !actor.runs_the_bid() {
            return Err(NOT_ALLOWED);
        }
        let (can_change, owners): (bool, Vec<(Department, KeyId)>) = match tender_id {
            Some(tender_id) => {
                let (_, state) = self.tender(tender_id)?;
                let can_change = match state.tender.as_ref().ok_or(NOT_FOUND)?.status {
                    TenderStatus::Draft | TenderStatus::Open => true,
                    TenderStatus::WithAuthority | TenderStatus::Approved => actor.is_authority(),
                    _ => false,
                };
                (can_change, state.sections.values().map(|s| (s.department, s.owner_key_id)).collect())
            }
            None => (true, self.starting_owners(actor.key_id)?.into_iter().collect()),
        };
        let active = self.active_key_holders()?;
        let mut owners = owners
            .into_iter()
            .map(|(department, key_id)| {
                let role = self.role_of(key_id)?;
                Ok(SectionOwnerView {
                    department,
                    key_id,
                    person: self.display_person(key_id, role, Some(department))?,
                    active: active.contains_key(&key_id),
                })
            })
            .collect::<Result<Vec<_>, CommandError>>()?;
        owners.sort_by_key(|owner| owner.department);
        let people = active
            .into_iter()
            .map(|(key_id, role)| {
                Ok(OwnerChoiceView { key_id, person: self.display_person(key_id, role, None)?, role })
            })
            .collect::<Result<_, CommandError>>()?;
        Ok(SectionOwnersView { can_change, owners, people })
    }

    /// Gives sections of a tender to other key holders. A section already with the person named is
    /// left as it is, so sending the same choice twice changes nothing.
    pub fn set_section_owners_view(
        &self,
        tender_id: WorkpackId,
        owners: &[SectionOwnerInput],
    ) -> Result<SectionOwnersView, CommandError> {
        if !self.actor()?.runs_the_bid() {
            return Err(NOT_ALLOWED);
        }
        let chosen = self.checked_owners(owners)?;
        let (_, state) = self.tender(tender_id)?;
        let mut changes = Vec::new();
        for (department, to_key_id) in chosen {
            let section = state.sections.values().find(|s| s.department == department).ok_or(NOT_FOUND)?;
            if section.owner_key_id != to_key_id {
                changes.push(SectionReassigned { section_id: section.section_id, to_key_id });
            }
        }
        for change in changes {
            self.execute(tender_id, EventBody::SectionReassigned(change))?;
        }
        self.section_owners_view(Some(tender_id))
    }

    /// The sections of a new tender: the owners chosen, and [`Self::starting_owners`] for the rest.
    pub(crate) fn section_seeds(
        &self,
        creator: KeyId,
        owners: &[SectionOwnerInput],
    ) -> Result<Vec<SectionSeed>, CommandError> {
        let mut by_department = self.starting_owners(creator)?;
        by_department.extend(self.checked_owners(owners)?);
        Ok(by_department
            .into_iter()
            .map(|(department, owner_key_id)| SectionSeed {
                section_id: self.ids.next().into(),
                department,
                owner_key_id,
            })
            .collect())
    }

    /// Refuses a department named twice and a key without a PC in use, which could never open the
    /// section it is given.
    fn checked_owners(&self, owners: &[SectionOwnerInput]) -> Result<BTreeMap<Department, KeyId>, CommandError> {
        let active = self.active_key_holders()?;
        let mut chosen = BTreeMap::new();
        for owner in owners {
            if !active.contains_key(&owner.key_id) || chosen.insert(owner.department, owner.key_id).is_some() {
                return Err(INVALID);
            }
        }
        Ok(chosen)
    }

    /// Who owns each section until someone decides: whoever owned it in the newest tender, if they
    /// still take part, and otherwise the person who opens the tender. A lead is never guessed.
    fn starting_owners(&self, creator: KeyId) -> Result<BTreeMap<Department, KeyId>, CommandError> {
        let active = self.active_key_holders()?;
        let mut owners: BTreeMap<_, _> = Department::ALL.into_iter().map(|department| (department, creator)).collect();
        let mut newest: Option<(UtcMillis, TenderState)> = None;
        for workpack_id in self.workpacks()? {
            if self.store.shredded(workpack_id)?.is_some() {
                continue;
            }
            let state = self.service.view(workpack_id)?.state;
            let Some(created_at) =
                state.tender.as_ref().filter(|t| t.status != TenderStatus::Shredded).map(|t| t.created_at)
            else {
                continue;
            };
            if newest.as_ref().is_none_or(|(at, _)| created_at > *at) {
                newest = Some((created_at, state));
            }
        }
        if let Some((_, state)) = newest {
            let kept = state.sections.values().filter(|s| active.contains_key(&s.owner_key_id));
            owners.extend(kept.map(|s| (s.department, s.owner_key_id)));
        }
        Ok(owners)
    }

    /// Every key with a PC in use that has not been revoked, with its role.
    fn active_key_holders(&self) -> Result<BTreeMap<KeyId, Role>, CommandError> {
        let revoked: BTreeSet<KeyId> = self.revoked_keys()?.into_iter().collect();
        let directory = self.org.current()?;
        let active = directory.entries().iter().filter(|entry| directory.is_active(entry.device.device_id));
        Ok(active.map(|entry| (entry.key_id, entry.role)).filter(|(key_id, _)| !revoked.contains(key_id)).collect())
    }

    fn role_of(&self, key_id: KeyId) -> Result<Role, CommandError> {
        let directory = self.org.current()?;
        let held = directory.entries().iter().rev().find(|entry| entry.key_id == key_id);
        Ok(held.map_or(Role::DepartmentLead, |entry| entry.role))
    }
}
