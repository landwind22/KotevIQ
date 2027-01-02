//! Who changed the bid after the leads wrote their sections, why, on what source, and what the lead had said about
//! the clause by then (C-09, C-10, UC-08, UC-09, ADR-0075). The trace stays inside the team: no bid pack holds it.

use std::collections::{BTreeMap, BTreeSet};

use kotev_domain::ids::{DeviceId, KeyId, ReqId, VersionId, WorkpackId};
use kotev_domain::org::{Department, Role};
use kotev_domain::state::TenderState;
use kotev_domain::suggestion::{Insertion, Origin, SuggestionSource};
use kotev_domain::tender::{
    Approval, Binding, Counting, HandChangeKind, LeadDraft, LeadInput, NonEmptyText, PageNo, Requirement,
    RequirementStatus,
};
use kotev_domain::time::{PlainDate, UtcMillis};
use kotev_store::{StepKind, StoredSuggestion, SuggestionStep, TransferredDecision};
use serde::Serialize;

use crate::app::App;
use crate::error::{CommandError, ErrorCode};
use crate::lead_passage::DraftParts;
use crate::views::person;

const CORRUPT: CommandError = CommandError::new(ErrorCode::Corrupt);
const INVALID: CommandError = CommandError::new(ErrorCode::Invalid);
const REFUSED: CommandError = CommandError::new(ErrorCode::Refused);
const NOT_ALLOWED: CommandError = CommandError::new(ErrorCode::NotAllowed);
const NOT_FOUND: CommandError = CommandError::new(ErrorCode::NotFound);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChangeTraceView {
    pub tender_title: NonEmptyText,
    /// The newest first.
    pub changes: Vec<TracedChangeView>,
}

/// One change, as it was made. A later one stands beside it and never replaces it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TracedChangeView {
    pub req_id: ReqId,
    pub clause_ref: Option<String>,
    pub page: PageNo,
    pub quote: NonEmptyText,
    /// The section that the clause stood in when the change was made.
    pub department: Department,
    pub what: TracedWhat,
    pub by_person: NonEmptyText,
    pub at: UtcMillis,
    /// None for a decision that needed none, or one from before the app asked.
    pub reason: Option<NonEmptyText>,
    pub lead: LeadInputView,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TracedWhat {
    TextDecided {
        /// `accepted`, `rejected`, `taken_back`, or `left_out` of a release after one that held it.
        decision: &'static str,
        text: NonEmptyText,
        origin: Origin,
        /// None when this PC did not make the decision. The sources stay on the one that did (C-19).
        sources: Option<Vec<TracedSourceView>>,
        /// The last release that holds the text, or for `left_out` the first that does not.
        released_in: Option<u32>,
    },
    StatusSet {
        from: RequirementStatus,
        to: RequirementStatus,
    },
    ItemWaived {
        brief: NonEmptyText,
        /// The lead had asked for the document by then.
        was_requested: bool,
    },
    GateSet {
        was_gate: bool,
        is_gate: bool,
    },
    CountingSet {
        from: Counting,
        to: Counting,
    },
    Moved {
        to: Department,
        /// The status that the move dropped.
        dropped: RequirementStatus,
    },
    /// The app had read the clause wrong. The corrected words are a requirement of their own.
    ReadingCorrected {
        to: NonEmptyText,
        was: Binding,
        binding: Binding,
    },
    /// The app had read something that the tender does not ask for.
    ReadingStruck,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TracedSourceView {
    /// None, like the passage, once somebody erased the index that this PC made of its files.
    pub title: Option<NonEmptyText>,
    pub page: Option<PageNo>,
    pub doc_date: Option<PlainDate>,
    pub passage: Option<NonEmptyText>,
    /// The Bid Manager who offered it. None for a file of the Authority's own PC.
    pub offered_by: Option<NonEmptyText>,
}

/// What the lead of the section had published about one requirement by the time somebody changed it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LeadInputView {
    /// Who answers for the section now.
    pub owner: NonEmptyText,
    /// The newest first. An older draft is left out only where this PC read in both that they say the same.
    pub drafts: Vec<LeadDraftView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LeadDraftView {
    pub seq: u32,
    pub by_person: NonEmptyText,
    pub published_at: UtcMillis,
    /// What the lead claimed for the requirement as long as this draft was the latest.
    pub status: Option<RequirementStatus>,
    pub passage: LeadPassage,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LeadPassage {
    /// The paragraph that is closest to the clause. A person judges whether it answers it.
    Closest {
        text: NonEmptyText,
    },
    /// No paragraph of the draft comes close to the clause.
    NoneClose,
    /// The draft is a file that could not be read as text on this PC.
    File,
    NotOnThisPc,
}

enum Read {
    Text(DraftParts),
    File,
    NotHere,
}

/// The published drafts of a tender, each read once.
struct Leads<'a> {
    app: &'a App,
    state: &'a TenderState,
    tender_id: WorkpackId,
    people: BTreeMap<KeyId, NonEmptyText>,
    drafts: BTreeMap<VersionId, Read>,
}

impl Leads<'_> {
    /// The name in the directory, or the role for a key that it no longer lists.
    fn person(&self, key_id: KeyId, role: Role, department: Option<Department>) -> Result<NonEmptyText, CommandError> {
        self.people.get(&key_id).cloned().map_or_else(|| person(role, department), Ok)
    }

    fn lead(&self, key_id: KeyId, department: Department) -> Result<NonEmptyText, CommandError> {
        self.person(key_id, Role::DepartmentLead, Some(department))
    }

    fn passage(&mut self, version_id: VersionId, req: &Requirement) -> Result<LeadPassage, CommandError> {
        if !self.drafts.contains_key(&version_id) {
            let read = match self.app.section_draft(self.tender_id, version_id)? {
                Some(bytes) => match self.app.extract_draft_text(self.tender_id, version_id, &bytes) {
                    Some(text) => Read::Text(DraftParts::of(&text)),
                    None => Read::File,
                },
                None => Read::NotHere,
            };
            self.drafts.insert(version_id, read);
        }
        Ok(match self.drafts.get(&version_id) {
            Some(Read::Text(parts)) => match parts.closest_to(req.clause_ref.as_deref(), req.quote.as_str()) {
                Some(text) => LeadPassage::Closest { text },
                None => LeadPassage::NoneClose,
            },
            Some(Read::File) => LeadPassage::File,
            Some(Read::NotHere) | None => LeadPassage::NotOnThisPc,
        })
    }

    /// The latest draft that `lead` names, and those before it.
    fn input(&mut self, req: &Requirement, lead: &LeadInput) -> Result<LeadInputView, CommandError> {
        let section = self.state.sections.get(&lead.section_id).ok_or(NOT_FOUND)?;
        let mut drafts: Vec<LeadDraftView> = Vec::new();
        let latest =
            lead.draft.and_then(|draft| section.versions.iter().position(|v| v.version_id == draft.version_id));
        for version in section.versions.iter().take(latest.map_or(0, |at| at + 1)).rev() {
            let status = match lead.draft {
                Some(draft) if draft.version_id == version.version_id => draft.status,
                _ => self.state.claimed_with(section, version.seq, req.req_id),
            };
            let passage = self.passage(version.version_id, req)?;
            // Two files that nobody read can say different things.
            let was_read = matches!(passage, LeadPassage::Closest { .. } | LeadPassage::NoneClose);
            if was_read && drafts.last().is_some_and(|newer| newer.status == status && newer.passage == passage) {
                continue;
            }
            drafts.push(LeadDraftView {
                seq: version.seq,
                by_person: self.lead(version.author_key_id, section.department)?,
                published_at: version.created_at,
                status,
                passage,
            });
        }
        Ok(LeadInputView { owner: self.lead(section.owner_key_id, section.department)?, drafts })
    }

    fn change(
        &mut self,
        req_id: ReqId,
        what: TracedWhat,
        made: &Made<'_>,
    ) -> Result<Option<TracedChangeView>, CommandError> {
        let Some(req) = self.state.requirements.get(&req_id) else { return Ok(None) };
        let lead = made.lead.unwrap_or_else(|| self.not_noted(req, made.at));
        let Some(section) = self.state.sections.get(&lead.section_id) else { return Ok(None) };
        Ok(Some(TracedChangeView {
            req_id,
            clause_ref: req.clause_ref.clone(),
            page: req.page,
            quote: req.quote.clone(),
            department: section.department,
            what,
            by_person: match made.by {
                Some(key_id) => self.person(key_id, Role::Authority, None)?,
                None => person(Role::Authority, None)?,
            },
            at: made.at,
            reason: made.reason.cloned(),
            lead: self.input(req, &lead)?,
        }))
    }

    /// For a decision from before the app wrote down what the lead had given: the drafts published by then, and what
    /// the lead claimed as long as the last of them was the latest.
    fn not_noted(&self, req: &Requirement, at: UtcMillis) -> LeadInput {
        let draft = self.state.sections.get(&req.section_id).and_then(|section| {
            let version = section.versions.iter().rfind(|version| version.created_at <= at)?;
            let status = self.state.claimed_with(section, version.seq, req.req_id);
            Some(LeadDraft { version_id: version.version_id, status })
        });
        LeadInput { section_id: req.section_id, draft }
    }
}

struct Made<'a> {
    by: Option<KeyId>,
    at: UtcMillis,
    reason: Option<&'a NonEmptyText>,
    lead: Option<LeadInput>,
}

/// The texts that a release holds and the one after it does not, between the two releases. A text stays also where an
/// addendum worded its clause anew.
pub(crate) fn left_out(state: &TenderState) -> impl Iterator<Item = (&Approval, &Insertion, &Approval)> {
    let pairs = state.approvals.iter().zip(state.approvals.iter().skip(1));
    pairs.filter(|(_, after)| after.lists_insertions()).flat_map(|(before, after)| {
        let clause = |made: &Insertion| state.successor_of(made.req_id);
        let stays = move |made: &Insertion| {
            after.insertions.iter().any(|kept| kept.text == made.text && clause(kept) == clause(made))
        };
        before.insertions.iter().filter(move |made| !stays(made)).map(move |made| (before, made, after))
    })
}

fn released_in(state: &TenderState, req_id: ReqId, accepted_at: UtcMillis) -> Option<u32> {
    let holds = |insertion: &Insertion| insertion.req_id == req_id && insertion.accepted_at == accepted_at;
    state.approvals.iter().rfind(|approval| approval.insertions.iter().any(holds)).map(|approval| approval.round)
}

/// Text from outside has no file, and its label says where it is from. The window says "External" itself.
fn outside_source(label: &NonEmptyText) -> NonEmptyText {
    let rest = label.as_str().strip_prefix("External · ").and_then(|rest| NonEmptyText::new(rest).ok());
    rest.unwrap_or_else(|| label.clone())
}

fn decision_name(kind: StepKind) -> &'static str {
    match kind {
        StepKind::Accepted => "accepted",
        StepKind::Rejected => "rejected",
        StepKind::TakenBack => "taken_back",
    }
}

fn decided_text(leads: &Leads<'_>, item: &StoredSuggestion, step: &SuggestionStep) -> Result<TracedWhat, CommandError> {
    let who = |key_id: Option<KeyId>| key_id.map(|key| leads.person(key, Role::BidManager, None)).transpose();
    let source_of = |source: &SuggestionSource| -> Result<TracedSourceView, CommandError> {
        Ok(TracedSourceView {
            title: source.title.clone().or_else(|| {
                let is_outside = item.origin == Origin::External;
                is_outside.then(|| outside_source(&source.source_ref))
            }),
            page: source.page,
            doc_date: source.doc_date,
            passage: source.passage.clone(),
            offered_by: who(source.offered_by)?,
        })
    };
    Ok(TracedWhat::TextDecided {
        decision: decision_name(step.kind),
        text: item.text.clone(),
        origin: item.origin,
        sources: Some(item.sources.iter().map(source_of).collect::<Result<_, _>>()?),
        released_in: (step.kind == StepKind::Accepted)
            .then(|| released_in(leads.state, item.req_id, step.at))
            .flatten(),
    })
}

fn transferred_text(state: &TenderState, entry: &TransferredDecision) -> TracedWhat {
    TracedWhat::TextDecided {
        decision: decision_name(entry.kind),
        text: entry.text.clone(),
        origin: entry.origin,
        sources: None,
        released_in: (entry.kind == StepKind::Accepted).then(|| released_in(state, entry.req_id, entry.at)).flatten(),
    }
}

/// What a release tells a PC that did not make the decision.
fn shared_text(made: &Insertion, decision: &'static str, released_in: Option<u32>) -> TracedWhat {
    TracedWhat::TextDecided { decision, text: made.text.clone(), origin: made.origin, sources: None, released_in }
}

impl App {
    fn leads<'a>(&'a self, tender_id: WorkpackId, state: &'a TenderState) -> Result<Leads<'a>, CommandError> {
        let people = self
            .key_holders(state)?
            .into_iter()
            .filter_map(|holder| Some((holder.key_id, NonEmptyText::new(&holder.person).ok()?)))
            .collect();
        Ok(Leads { app: self, state, tender_id, people, drafts: BTreeMap::new() })
    }

    /// Every text that this PC knows a decision on, and every status, waiver, gate and move that somebody made by
    /// hand.
    pub fn change_trace(&self, tender_id: WorkpackId) -> Result<ChangeTraceView, CommandError> {
        if !self.actor()?.runs_the_bid() {
            return Err(NOT_ALLOWED);
        }
        if self.actor()?.is_authority() {
            let _ = self.collect_decision_trails(Some(tender_id), None);
        }
        let (_, state) = self.tender(tender_id)?;
        let tender_title = state.tender.as_ref().ok_or(NOT_FOUND)?.title.clone();
        let mut leads = self.leads(tender_id, &state)?;
        let mut changes = Vec::new();
        for made in &state.hand_changes {
            let what = match &made.what {
                HandChangeKind::StatusSet { from, to } => TracedWhat::StatusSet { from: *from, to: *to },
                HandChangeKind::ItemWaived { brief, was_requested } => {
                    TracedWhat::ItemWaived { brief: brief.clone(), was_requested: *was_requested }
                }
                HandChangeKind::GateSet { was_gate, is_gate } => {
                    TracedWhat::GateSet { was_gate: *was_gate, is_gate: *is_gate }
                }
                HandChangeKind::CountingSet { from, to } => TracedWhat::CountingSet { from: *from, to: *to },
                HandChangeKind::Moved { to, dropped } => {
                    let to = state.sections.get(to).ok_or(NOT_FOUND)?.department;
                    TracedWhat::Moved { to, dropped: *dropped }
                }
                HandChangeKind::ReadingCorrected { to, was, binding } => {
                    TracedWhat::ReadingCorrected { to: to.clone(), was: *was, binding: *binding }
                }
                HandChangeKind::ReadingStruck => TracedWhat::ReadingStruck,
            };
            let (by, lead) = (Some(made.changed_by), Some(made.lead));
            let made_then = Made { by, at: made.changed_at, reason: made.reason.as_ref(), lead };
            changes.extend(leads.change(made.req_id, what, &made_then)?);
        }
        let (stored, steps) = self.store.suggestion_record(tender_id)?;
        let me = self.device_id();
        let mut accepted_here: BTreeMap<(ReqId, UtcMillis), (DeviceId, _)> = BTreeMap::new();
        let mut taken_back = BTreeSet::new();
        for step in &steps {
            let Some(item) = stored.iter().find(|item| item.suggestion_id == step.suggestion_id) else { continue };
            match step.kind {
                StepKind::Accepted => {
                    accepted_here.insert((item.req_id, step.at), (me, item.suggestion_id));
                    taken_back.remove(&(me, item.suggestion_id));
                }
                StepKind::TakenBack => drop(taken_back.insert((me, item.suggestion_id))),
                StepKind::Rejected => {}
            }
            let made = Made { by: step.by, at: step.at, reason: step.reason.as_ref(), lead: step.lead };
            let what = decided_text(&leads, item, step)?;
            changes.extend(leads.change(item.req_id, what, &made)?);
        }
        for entry in self.store.transferred_decisions(tender_id)? {
            if entry.from_device_id == me {
                continue;
            }
            match entry.kind {
                StepKind::Accepted => {
                    accepted_here.insert((entry.req_id, entry.at), (entry.from_device_id, entry.suggestion_id));
                    taken_back.remove(&(entry.from_device_id, entry.suggestion_id));
                }
                StepKind::TakenBack => drop(taken_back.insert((entry.from_device_id, entry.suggestion_id))),
                StepKind::Rejected => {}
            }
            let made = Made { by: entry.by, at: entry.at, reason: entry.reason.as_ref(), lead: entry.lead };
            let what = transferred_text(&state, &entry);
            changes.extend(leads.change(entry.req_id, what, &made)?);
        }
        // Another PC made these decisions. It shared them with the release.
        let mut seen = BTreeSet::new();
        for (by, insertion) in state.approvals.iter().flat_map(|a| a.insertions.iter().map(move |m| (a.approved_by, m)))
        {
            let (req_id, at) = (insertion.req_id, insertion.accepted_at);
            if accepted_here.contains_key(&(req_id, at)) || !seen.insert((req_id, at)) {
                continue;
            }
            let what = shared_text(insertion, "accepted", released_in(&state, req_id, at));
            let made = Made { by: Some(by), at, reason: insertion.reason.as_ref(), lead: insertion.lead };
            changes.extend(leads.change(req_id, what, &made)?);
        }
        for (_, insertion, after) in left_out(&state) {
            let here = accepted_here.get(&(insertion.req_id, insertion.accepted_at));
            if here.is_some_and(|key| taken_back.contains(key)) {
                continue;
            }
            let what = shared_text(insertion, "left_out", Some(after.round));
            let made = Made { by: Some(after.approved_by), at: after.approved_at, reason: None, lead: insertion.lead };
            changes.extend(leads.change(insertion.req_id, what, &made)?);
        }
        // The newest first, also among those of one instant.
        changes.sort_by_key(|change| change.at);
        changes.reverse();
        Ok(ChangeTraceView { tender_title, changes })
    }

    /// What the lead of each section has published by now about these requirements, so that the Authority reads it
    /// before a decision and not only after it.
    pub(crate) fn lead_inputs(
        &self,
        tender_id: WorkpackId,
        state: &TenderState,
        wanted: impl Iterator<Item = ReqId>,
    ) -> Result<BTreeMap<ReqId, LeadInputView>, CommandError> {
        let mut leads = self.leads(tender_id, state)?;
        let mut inputs = BTreeMap::new();
        for req_id in wanted {
            if let Some(req) = state.requirements.get(&req_id)
                && let Some(lead) = state.lead_input(req_id)
                && !inputs.contains_key(&req_id)
            {
                inputs.insert(req_id, leads.input(req, &lead)?);
            }
        }
        Ok(inputs)
    }

    /// The accepted texts as the release shares them with the team: with the reason, without the source (C-19).
    pub(crate) fn insertions(
        &self,
        tender_id: WorkpackId,
        accepted: &[StoredSuggestion],
    ) -> Result<Vec<Insertion>, CommandError> {
        let steps = self.store.suggestion_steps(tender_id)?;
        let last = |item: &StoredSuggestion| steps.iter().rfind(|step| step.suggestion_id == item.suggestion_id);
        let insertions = accepted.iter().map(|item| {
            let step = last(item).filter(|step| step.kind == StepKind::Accepted).ok_or(CORRUPT)?;
            Ok(Insertion {
                req_id: item.req_id,
                text: item.text.clone(),
                origin: item.origin,
                reason: step.reason.clone(),
                accepted_at: step.at,
                lead: step.lead,
            })
        });
        insertions.collect()
    }
}

/// The most that the insertions of one release may say. The rest of its event fits beside them.
const MAX_INSERTED_BYTES: usize = 5 * 1024 * 1024;
const _: () = assert!(MAX_INSERTED_BYTES + 512 * 1024 < kotev_app::service::MAX_PAYLOAD_BYTES);

/// Whether a release can carry these texts. Asked before the round begins, because no lead can write from then on.
pub(crate) fn can_carry(insertions: &[Insertion]) -> Result<(), CommandError> {
    // An older build accepted a text without asking why. The Authority accepts it again and says so.
    if insertions.iter().any(|made| made.reason.is_none()) {
        return Err(REFUSED);
    }
    let said = serde_json::to_vec(insertions).map_err(|_| INVALID)?;
    if said.len() > MAX_INSERTED_BYTES { Err(INVALID) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use kotev_testkit::fixtures::{id, text, ts};

    use super::*;

    #[test]
    fn uc_10_a_release_carries_no_text_without_a_reason_and_no_more_than_one_event_can_hold() {
        let made = |reason: Option<&str>| Insertion {
            req_id: id(1),
            text: text("We hold ISO 45001."),
            origin: Origin::OwnRecord,
            reason: reason.map(text),
            accepted_at: ts("2027-02-01T09:00:00Z"),
            lead: None,
        };
        let explained = made(Some("The draft names no certificate"));
        assert_eq!(can_carry(std::slice::from_ref(&explained)), Ok(()));
        assert_eq!(can_carry(&[explained.clone(), made(None)]), Err(REFUSED));
        let long = made(Some(&"x".repeat(MAX_INSERTED_BYTES / 2)));
        assert_eq!(can_carry(std::slice::from_ref(&long)), Ok(()));
        assert_eq!(can_carry(&[explained, long.clone(), long]), Err(INVALID));
    }
}
