//! The rules of one bid: when it may be released, and which components are mandatory gates (FR-41, FR-95,
//! ADR-0074). They travel as events of the tender, so every PC of the team counts by the same rules.

use kotev_app::ports::LocalPolicy as _;
use kotev_domain::event::{BidRulesSet, CountingRuled, EventBody, GateRuled};
use kotev_domain::gates::MandatoryComponents;
use kotev_domain::ids::{ReqId, WorkpackId};
use kotev_domain::policy::OrgPolicy;
use kotev_domain::readiness::ReleaseRule;
use kotev_domain::state::{BidRules, BidRulesChange, TenderState};
use kotev_domain::tender::{Counting, NonEmptyText, Requirement};
use serde::Serialize;

use crate::app::App;
use crate::error::{CommandError, ErrorCode};
use crate::views::AuthorityDeskView;

const NOT_ALLOWED: CommandError = CommandError::new(ErrorCode::NotAllowed);
const INVALID: CommandError = CommandError::new(ErrorCode::Invalid);

/// The rules as the interface shows them. The release rule itself stands beside the score.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BidRulesView {
    /// As the Authority entered them.
    pub components: MandatoryComponents,
    /// Those that no clause of the tender names. Someone has to find out whether the bid needs them.
    pub not_in_tender: Vec<NonEmptyText>,
    /// The oldest first.
    pub changes: Vec<BidRulesChange>,
    /// The rules that the Authority set last, on their own PC, as long as nobody has set any for this bid. The form
    /// starts with them. An empty one would replace the saved list by the few names that somebody types.
    pub from_last_bid: Option<BidRules>,
}

/// The components of the bid that no clause names.
pub(crate) fn not_in_tender(state: &TenderState) -> Vec<NonEmptyText> {
    let live = state.requirements.values().filter(|req| req.is_live());
    state.rules.components.named_in_none(live.flat_map(Requirement::wordings)).into_iter().cloned().collect()
}

impl BidRulesView {
    pub(crate) fn of(state: &TenderState, last: Option<BidRules>) -> Self {
        Self {
            not_in_tender: not_in_tender(state),
            components: state.rules.components.clone(),
            changes: state.rule_changes.clone(),
            from_last_bid: last,
        }
    }
}

impl App {
    /// Sets when this bid may be released and what it cannot do without. The next bid starts with the same rules.
    pub fn set_bid_rules(
        &self,
        tender_id: WorkpackId,
        release: ReleaseRule,
        components: Vec<String>,
    ) -> Result<AuthorityDeskView, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let components = MandatoryComponents::try_from(components).map_err(|_| INVALID)?;
        let rules = BidRules { release, components };
        // A PC that was restored from a backup holds old rules until it has read the Work Pack.
        self.actor_after_first_pull(tender_id)?;
        let (_, state) = self.tender(tender_id)?;
        if state.rule_changes.is_empty() || state.rules != rules {
            self.set_rules(tender_id, rules.clone())?;
        }
        self.store.set_org_policy(&OrgPolicy { bid_rules: rules, ..self.store.org_policy()? })?;
        self.authority_desk(tender_id)
    }

    /// Says by hand whether a requirement is a mandatory gate, whatever its words and the list say.
    pub fn rule_on_gate(
        &self,
        tender_id: WorkpackId,
        req_id: ReqId,
        is_gate: bool,
        reason: NonEmptyText,
    ) -> Result<AuthorityDeskView, CommandError> {
        let actor = self.actor()?;
        let may_rule = if is_gate { actor.runs_the_bid() } else { actor.is_authority() };
        if !may_rule {
            return Err(NOT_ALLOWED);
        }
        self.execute(tender_id, EventBody::GateRuled(GateRuled { req_id, is_gate, reason }))?;
        self.authority_desk(tender_id)
    }

    /// Says how much a requirement counts, whether it needs a document, and whether it is part of this bid (ADR-0082).
    pub fn rule_on_counting(
        &self,
        tender_id: WorkpackId,
        req_id: ReqId,
        counting: Counting,
        reason: NonEmptyText,
    ) -> Result<AuthorityDeskView, CommandError> {
        if !self.actor()?.runs_the_bid() {
            return Err(NOT_ALLOWED);
        }
        self.execute(tender_id, EventBody::CountingRuled(CountingRuled { req_id, counting, reason }))?;
        self.authority_desk(tender_id)
    }

    /// Gives a tender without rules of its own those that the Authority set last. A Bid Manager can open a tender
    /// and cannot set its rules, so this also runs before the Authority confirms the deadline. The caller has read the
    /// Work Pack, where the tender may have rules that this PC does not know yet.
    pub(crate) fn start_with_the_last_rules(&self, tender_id: WorkpackId) -> Result<(), CommandError> {
        let (_, state) = self.tender(tender_id)?;
        match self.rules_of_the_last_bid(&state)? {
            Some(last) => self.set_rules(tender_id, last),
            None => Ok(()),
        }
    }

    /// What the Authority set last, for a tender that has no rules of its own yet.
    pub(crate) fn rules_of_the_last_bid(&self, state: &TenderState) -> Result<Option<BidRules>, CommandError> {
        if !self.actor()?.is_authority() || !state.rule_changes.is_empty() {
            return Ok(None);
        }
        Ok(Some(self.store.org_policy()?.bid_rules).filter(|last| *last != BidRules::default()))
    }

    fn set_rules(&self, tender_id: WorkpackId, rules: BidRules) -> Result<(), CommandError> {
        let BidRules { release, components } = rules;
        self.execute(tender_id, EventBody::BidRulesSet(BidRulesSet { release, components }))?;
        Ok(())
    }
}
