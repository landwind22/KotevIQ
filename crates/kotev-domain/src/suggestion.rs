//! Final Polish suggestions. They live on the Authority's PC only, until Approve.
//! No source, no insertion (rule C-09).

use serde::{Deserialize, Serialize};

use crate::error::DomainError;
use crate::ids::{KeyId, ReqId, SuggestionId};
use crate::org::Actor;
use crate::tender::{LeadInput, NonEmptyText, PageNo};
use crate::time::{PlainDate, UtcMillis};

/// Where the suggested text comes from. External material is always labelled (FR-60).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    OwnRecord,
    External,
}

/// One source behind a suggestion: the provenance panel shows it in one click.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuggestionSource {
    /// A local file ID, the ID of an offered passage or a Reference Library item ID. Never a path.
    pub source_ref: NonEmptyText,
    /// The name a person knows it by. Never a path.
    pub title: Option<NonEmptyText>,
    pub page: Option<PageNo>,
    pub doc_date: Option<PlainDate>,
    pub stale: bool,
    /// The text the suggestion was checked against. It is kept because the file may change later.
    pub passage: Option<NonEmptyText>,
    /// Who offered it from another PC. None for a file of the Authority's own.
    pub offered_by: Option<KeyId>,
}

/// A text that Final Polish put in a released bid, and why (C-10). The tender shares it, so it names no file of the
/// Authority's PC (C-19).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Insertion {
    pub req_id: ReqId,
    pub text: NonEmptyText,
    pub origin: Origin,
    /// Why the Authority took it. None for one accepted before the app asked (ADR-0075).
    pub reason: Option<NonEmptyText>,
    pub accepted_at: UtcMillis,
    /// What the lead had given when the Authority decided. None for a decision from before the app noted it.
    pub lead: Option<LeadInput>,
}

/// The four checks every suggestion must pass before it can be inserted (FR-34).
#[expect(clippy::struct_excessive_bools, reason = "four independent pass or fail results, one per check")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checks {
    pub freshness: bool,
    pub confidentiality: bool,
    pub consistency: bool,
    pub coverage: bool,
}

impl Checks {
    pub const fn all_passed(self) -> bool {
        self.freshness && self.confidentiality && self.consistency && self.coverage
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SuggestionState {
    Proposed,
    PassedChecks,
    FailedChecks,
    Accepted,
    Rejected,
    Released,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decided {
    pub accepted: bool,
    pub by: KeyId,
    pub at: UtcMillis,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Suggestion {
    pub suggestion_id: SuggestionId,
    pub req_id: ReqId,
    pub round: u32,
    pub text: NonEmptyText,
    /// Where in the draft the text would go.
    pub anchor: NonEmptyText,
    pub origin: Origin,
    pub sources: Vec<SuggestionSource>,
    checks: Option<Checks>,
    decided: Option<Decided>,
    released: bool,
}

impl Suggestion {
    pub fn propose(
        suggestion_id: SuggestionId,
        req_id: ReqId,
        round: u32,
        text: NonEmptyText,
        anchor: NonEmptyText,
        origin: Origin,
        sources: Vec<SuggestionSource>,
    ) -> Self {
        Self {
            suggestion_id,
            req_id,
            round,
            text,
            anchor,
            origin,
            sources,
            checks: None,
            decided: None,
            released: false,
        }
    }

    pub fn state(&self) -> SuggestionState {
        match (self.released, self.decided, self.checks) {
            (true, _, _) => SuggestionState::Released,
            (false, Some(d), _) if d.accepted => SuggestionState::Accepted,
            (false, Some(_), _) => SuggestionState::Rejected,
            (false, None, Some(c)) if c.all_passed() => SuggestionState::PassedChecks,
            (false, None, Some(_)) => SuggestionState::FailedChecks,
            (false, None, None) => SuggestionState::Proposed,
        }
    }

    pub fn checks(&self) -> Option<Checks> {
        self.checks
    }

    pub fn decided(&self) -> Option<Decided> {
        self.decided
    }

    /// Records the verifier's result. The model never decides this on its own.
    pub fn record_checks(&mut self, checks: Checks) -> Result<(), DomainError> {
        if self.state() != SuggestionState::Proposed {
            return Err(DomainError::WrongSuggestionState);
        }
        self.checks = Some(checks);
        Ok(())
    }

    /// Only the Authority accepts, and only a suggestion that passed every check and has a source.
    pub fn accept(&mut self, actor: &Actor, at: UtcMillis) -> Result<(), DomainError> {
        if !actor.is_authority() {
            return Err(DomainError::NotAllowed);
        }
        match self.state() {
            SuggestionState::PassedChecks if !self.sources.is_empty() => {
                self.decided = Some(Decided { accepted: true, by: actor.key_id, at });
                Ok(())
            }
            SuggestionState::PassedChecks | SuggestionState::FailedChecks | SuggestionState::Proposed => {
                Err(DomainError::SuggestionNotAcceptable)
            }
            _ => Err(DomainError::WrongSuggestionState),
        }
    }

    pub fn reject(&mut self, actor: &Actor, at: UtcMillis) -> Result<(), DomainError> {
        if !actor.is_authority() {
            return Err(DomainError::NotAllowed);
        }
        if self.decided.is_some() || self.released {
            return Err(DomainError::WrongSuggestionState);
        }
        self.decided = Some(Decided { accepted: false, by: actor.key_id, at });
        Ok(())
    }

    /// Marks an accepted suggestion as part of an approved release.
    pub fn release(&mut self) -> Result<(), DomainError> {
        if self.state() != SuggestionState::Accepted {
            return Err(DomainError::WrongSuggestionState);
        }
        self.released = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::Uuid7;
    use crate::org::Role;

    const PASSED: Checks = Checks { freshness: true, confidentiality: true, consistency: true, coverage: true };

    fn actor(role: Role) -> Actor {
        Actor { key_id: Uuid7::from_parts(1, &[1; 10]).into(), device_id: Uuid7::from_parts(2, &[2; 10]).into(), role }
    }

    fn at() -> UtcMillis {
        UtcMillis::new(1_000).unwrap()
    }

    fn suggestion(sources: usize) -> Suggestion {
        let source = SuggestionSource {
            source_ref: NonEmptyText::new("file:0193").unwrap(),
            page: Some(PageNo::MIN),
            doc_date: None,
            stale: false,
            title: None,
            passage: None,
            offered_by: None,
        };
        Suggestion::propose(
            Uuid7::from_parts(2, &[2; 10]).into(),
            Uuid7::from_parts(3, &[3; 10]).into(),
            1,
            NonEmptyText::new("We hold ISO 14001 certification, renewed in 2026.").unwrap(),
            NonEmptyText::new("section-4.2").unwrap(),
            Origin::OwnRecord,
            vec![source; sources],
        )
    }

    #[test]
    fn c_09_a_suggestion_with_no_source_is_never_accepted() {
        let mut s = suggestion(0);
        s.record_checks(PASSED).unwrap();
        assert_eq!(s.accept(&actor(Role::Authority), at()), Err(DomainError::SuggestionNotAcceptable));
        assert_eq!(s.state(), SuggestionState::PassedChecks);
    }

    #[test]
    fn c_09_a_suggestion_that_failed_a_check_is_never_accepted() {
        for failed in [
            Checks { freshness: false, ..PASSED },
            Checks { confidentiality: false, ..PASSED },
            Checks { consistency: false, ..PASSED },
            Checks { coverage: false, ..PASSED },
        ] {
            let mut s = suggestion(1);
            s.record_checks(failed).unwrap();
            assert_eq!(s.state(), SuggestionState::FailedChecks);
            assert_eq!(s.accept(&actor(Role::Authority), at()), Err(DomainError::SuggestionNotAcceptable));
        }
    }

    #[test]
    fn c_09_an_unchecked_suggestion_is_never_accepted() {
        let mut s = suggestion(1);
        assert_eq!(s.accept(&actor(Role::Authority), at()), Err(DomainError::SuggestionNotAcceptable));
    }

    #[test]
    fn c_10_only_the_authority_decides_a_suggestion() {
        let mut s = suggestion(1);
        s.record_checks(PASSED).unwrap();
        for role in [Role::BidManager, Role::DepartmentLead] {
            assert_eq!(s.accept(&actor(role), at()), Err(DomainError::NotAllowed));
            assert_eq!(s.reject(&actor(role), at()), Err(DomainError::NotAllowed));
        }
        assert_eq!(s.state(), SuggestionState::PassedChecks);
    }

    #[test]
    fn a_checked_and_sourced_suggestion_is_accepted_then_released() {
        let mut s = suggestion(1);
        s.record_checks(PASSED).unwrap();
        assert_eq!(s.checks(), Some(PASSED));
        s.accept(&actor(Role::Authority), at()).unwrap();
        assert_eq!(s.decided(), Some(Decided { accepted: true, by: actor(Role::Authority).key_id, at: at() }));
        assert_eq!(s.state(), SuggestionState::Accepted);
        s.release().unwrap();
        assert_eq!(s.state(), SuggestionState::Released);
    }

    #[test]
    fn a_decision_is_final() {
        let mut s = suggestion(1);
        s.record_checks(PASSED).unwrap();
        s.reject(&actor(Role::Authority), at()).unwrap();
        assert_eq!(s.decided(), Some(Decided { accepted: false, by: actor(Role::Authority).key_id, at: at() }));
        assert_eq!(s.accept(&actor(Role::Authority), at()), Err(DomainError::WrongSuggestionState));
        assert_eq!(s.reject(&actor(Role::Authority), at()), Err(DomainError::WrongSuggestionState));
        assert_eq!(s.release(), Err(DomainError::WrongSuggestionState));
        assert_eq!(s.record_checks(PASSED), Err(DomainError::WrongSuggestionState));
    }
}
