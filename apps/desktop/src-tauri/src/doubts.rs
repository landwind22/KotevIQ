//! What somebody calls wrong in the AI's work, and what the Authority finds (FR-107, ADR-0076).
//!
//! The Bid Manager and the Authority alone can say that a requirement was read wrong, or that a released text is
//! wrong. Until the Authority settles it, the bid cannot be released.

use std::sync::PoisonError;

use kotev_domain::event::{DoubtRaised, DoubtSettled, EventBody};
use kotev_domain::ids::{DoubtId, ReqId, WorkpackId};
use kotev_domain::tender::{AiOutput, Binding, DoubtKind, DoubtOutcome, NonEmptyText};
use kotev_store::{StepKind, SuggestionDecision};

use crate::app::App;
use crate::error::{CommandError, ErrorCode};
use crate::views::AuthorityDeskView;

const NOT_ALLOWED: CommandError = CommandError::new(ErrorCode::NotAllowed);

/// What the Authority found, before the corrected requirement has an ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Finding {
    Stands,
    Corrected { quote: NonEmptyText, binding: Binding },
    Struck,
}

impl App {
    pub fn raise_doubt(
        &self,
        tender_id: WorkpackId,
        req_id: ReqId,
        about: AiOutput,
        kind: DoubtKind,
        note: NonEmptyText,
    ) -> Result<AuthorityDeskView, CommandError> {
        if !self.actor()?.runs_the_bid() {
            return Err(NOT_ALLOWED);
        }
        let doubt_id = self.ids.next().into();
        self.execute(tender_id, EventBody::DoubtRaised(DoubtRaised { doubt_id, req_id, about, kind, note }))?;
        self.authority_desk(tender_id)
    }

    pub fn settle_doubt(
        &self,
        tender_id: WorkpackId,
        doubt_id: DoubtId,
        finding: Finding,
        reason: &NonEmptyText,
    ) -> Result<AuthorityDeskView, CommandError> {
        if !self.actor()?.runs_the_bid() {
            return Err(NOT_ALLOWED);
        }
        let outcome = match finding {
            Finding::Stands => DoubtOutcome::Stands,
            Finding::Corrected { quote, binding } => {
                DoubtOutcome::Corrected { req_id: self.ids.next().into(), quote, binding }
            }
            Finding::Struck => DoubtOutcome::Struck,
        };
        let _turn = self.bid_text.lock().unwrap_or_else(PoisonError::into_inner);
        // The finding goes first, because only the team's history can refuse it. A release leaves out what was struck
        // even when the app stopped before the next step.
        let settled = DoubtSettled { doubt_id, outcome, reason: reason.clone() };
        self.execute(tender_id, EventBody::DoubtSettled(settled))?;
        self.leave_out_wrong_texts(tender_id, reason)?;
        self.authority_desk(tender_id)
    }

    /// Takes back each accepted text that was found wrong, however often it was accepted since the release that held it.
    /// Only the PC that accepted a text holds it.
    fn leave_out_wrong_texts(&self, tender_id: WorkpackId, reason: &NonEmptyText) -> Result<(), CommandError> {
        let (_, state) = self.tender(tender_id)?;
        for item in self.store.suggestions_for_tender(tender_id)? {
            if item.decision == SuggestionDecision::Accepted && state.found_wrong(item.req_id, &item.text) {
                self.record_step(&state, &item, StepKind::TakenBack, Some(reason.clone()))?;
            }
        }
        Ok(())
    }
}
