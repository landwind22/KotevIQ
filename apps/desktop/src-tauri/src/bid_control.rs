//! How the open work of a bid is steered: a requirement moves to the right section, the Authority sets an
//! internal milestone, and a missing item is asked for or waived (FR-03, FR-15, N-03, ADR-0069).

use std::collections::BTreeSet;

use kotev_domain::event::{EventBody, MilestoneSet, MissingItemRequested, MissingItemWaived, RequirementReassigned};
use kotev_domain::ids::{MilestoneId, MissingItemId, ReqId, SectionId, WorkpackId};
use kotev_domain::tender::{Channel, MissingItem, NonEmptyText};
use kotev_domain::time::UtcMillis;

use crate::app::App;
use crate::error::{CommandError, ErrorCode};
use crate::views::{AuthorityDeskView, ReadinessDetailView};

const NOT_FOUND: CommandError = CommandError::new(ErrorCode::NotFound);
const NOT_ALLOWED: CommandError = CommandError::new(ErrorCode::NotAllowed);
const REFUSED: CommandError = CommandError::new(ErrorCode::Refused);

impl App {
    /// Moves a requirement to another section. What the first owner claimed and attached does not follow.
    pub fn move_requirement(
        &self,
        tender_id: WorkpackId,
        req_id: ReqId,
        to_section_id: SectionId,
    ) -> Result<AuthorityDeskView, CommandError> {
        if !self.actor()?.runs_the_bid() {
            return Err(NOT_ALLOWED);
        }
        let (_, state) = self.tender(tender_id)?;
        let requirement = state.requirements.get(&req_id).ok_or(NOT_FOUND)?;
        if requirement.section_id != to_section_id {
            self.execute(tender_id, EventBody::RequirementReassigned(RequirementReassigned { req_id, to_section_id }))?;
        }
        self.authority_desk(tender_id)
    }

    /// Adds a milestone, or changes the one that is named. The app reminds the Authority one day before it
    /// and when it is due, and the calendar file carries it.
    pub fn set_milestone(
        &self,
        tender_id: WorkpackId,
        milestone_id: Option<MilestoneId>,
        name: NonEmptyText,
        due_at: UtcMillis,
    ) -> Result<ReadinessDetailView, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let (_, state) = self.tender(tender_id)?;
        let channels = match milestone_id {
            Some(changed) => state.milestones.get(&changed).ok_or(NOT_FOUND)?.channels.clone(),
            None => BTreeSet::from([Channel::InApp, Channel::Ics]),
        };
        if due_at <= self.clock.now() {
            return Err(REFUSED);
        }
        let milestone_id = milestone_id.unwrap_or_else(|| self.ids.next().into());
        self.execute(tender_id, EventBody::MilestoneSet(MilestoneSet { milestone_id, name, due_at, channels }))?;
        self.readiness_detail(tender_id)
    }

    /// Notes that somebody has asked for the missing item, so that nobody asks twice.
    pub fn request_missing_item(
        &self,
        tender_id: WorkpackId,
        item_id: MissingItemId,
    ) -> Result<MissingItem, CommandError> {
        let actor = self.actor()?;
        let (_, state) = self.tender(tender_id)?;
        let item = state.missing_items.get(&item_id).ok_or(NOT_FOUND)?;
        if !actor.runs_the_bid() {
            self.answerable(&state, actor.key_id, item.req_id)?;
        }
        self.execute(tender_id, EventBody::MissingItemRequested(MissingItemRequested { item_id }))?;
        self.missing_item(tender_id, item_id)
    }

    /// The Authority decides that the bid goes without this item. The requirement keeps its score.
    pub fn waive_missing_item(
        &self,
        tender_id: WorkpackId,
        item_id: MissingItemId,
        reason: NonEmptyText,
    ) -> Result<MissingItem, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        self.execute(tender_id, EventBody::MissingItemWaived(MissingItemWaived { item_id, reason }))?;
        self.missing_item(tender_id, item_id)
    }

    fn missing_item(&self, tender_id: WorkpackId, item_id: MissingItemId) -> Result<MissingItem, CommandError> {
        let (_, mut state) = self.tender(tender_id)?;
        state.missing_items.remove(&item_id).ok_or(NOT_FOUND)
    }
}
