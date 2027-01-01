//! Final Polish asks the local model for one suggestion at a time, from the files that this PC indexed for the
//! Authority, and the Authority can take a decision back until the release (UC-08, FR-34, C-09, C-10, ADR-0070).

use std::collections::BTreeSet;
use std::sync::PoisonError;
use std::time::Duration;

use kotev_app::ports::{Embedder, LocalPolicy as _};
use kotev_domain::audit::AuditEntry;
use kotev_domain::ids::{KeyId, ReqId, SuggestionId, Uuid7, WorkpackId};
use kotev_domain::names::{Key, can_mean};
use kotev_domain::policy::DatedFact;
use kotev_domain::state::TenderState;
use kotev_domain::suggestion::Origin;
use kotev_domain::tender::{NonEmptyText, Requirement, Sha256Hex, TenderStatus};
use kotev_domain::time::UtcMillis;
use kotev_heritage::Ownership;
use kotev_polish::pipeline::MAX_CANDIDATES;
use kotev_polish::{Candidate, Finding, GapReason, PolishError, PolishRequest, Polished, polish};
use kotev_store::{IndexedChunk, Offer, StepKind, StoredSuggestion, SuggestionDecision, SuggestionStep};
use serde::Serialize;
use sha2::{Digest as _, Sha256};

use crate::analytics::{TelemetryEmbedder, TelemetryGenerator};
use crate::app::App;
use crate::error::{CommandError, ErrorCode};
use crate::offers::Withheld;
use crate::views::{FinalPolishView, clause_stands, polish_round};

const INVALID: CommandError = CommandError::new(ErrorCode::Invalid);
const NOT_ALLOWED: CommandError = CommandError::new(ErrorCode::NotAllowed);
const NOT_FOUND: CommandError = CommandError::new(ErrorCode::NotFound);
const REFUSED: CommandError = CommandError::new(ErrorCode::Refused);
const UNAVAILABLE: CommandError = CommandError::new(ErrorCode::Unavailable);

/// A laptop without a GPU was measured at 15 to 67 seconds for a usual request. The largest one takes about
/// five minutes at the slowest speed seen.
const DRAFT_TIMEOUT: Duration = Duration::from_mins(6);

/// What came of asking for a suggestion, and Final Polish as it is now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SuggestionDraftView {
    pub polish: FinalPolishView,
    pub outcome: DraftOutcome,
    /// The files that would have been used if they named the organisation. One of them may be an own file with a
    /// better proof, whatever came of the draft.
    pub left_out: BTreeSet<String>,
    /// The own files that would have been used if somebody had allowed it. They hold personal or confidential details,
    /// or another client's material.
    pub held_back: BTreeSet<String>,
    /// The offered passages, by the name of their file, that would have been used if the Bid Manager had allowed them.
    pub held_offers: BTreeSet<String>,
}

/// The files that a draft does without, by name.
#[derive(Debug, Default)]
struct WithoutFiles {
    of_others: BTreeSet<String>,
    held_back: BTreeSet<String>,
    held_offers: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum DraftOutcome {
    Suggested {
        suggestion_id: SuggestionId,
    },
    /// Nothing was kept. The findings say what a drafted text got wrong.
    Gap {
        reason: &'static str,
        findings: Vec<DraftFinding>,
    },
}

/// One thing that a discarded text got wrong, in the words it used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DraftFinding {
    pub kind: &'static str,
    pub words: Option<String>,
}

impl From<GapReason> for DraftOutcome {
    fn from(reason: GapReason) -> Self {
        let (reason, findings) = match reason {
            GapReason::NoProvenContent => ("no_matching_files", Vec::new()),
            GapReason::NoAnswerInSources => ("no_answer_in_files", Vec::new()),
            GapReason::ReplyRejected | GapReason::NoSourceCited | GapReason::CitedUnknownSource => {
                ("unusable_reply", Vec::new())
            }
            GapReason::FailedChecks(verdict) => {
                ("failed_checks", verdict.findings.into_iter().map(DraftFinding::from).collect())
            }
        };
        Self::Gap { reason, findings }
    }
}

impl From<Finding> for DraftFinding {
    fn from(finding: Finding) -> Self {
        let (kind, words) = match finding {
            Finding::NotInSource { fact } => ("not_in_source", Some(fact)),
            Finding::ConflictsWithDraft { fact } => ("conflicts_with_draft", Some(fact)),
            Finding::NamesOtherClient { name } => ("names_other_client", Some(name)),
            Finding::PersonalData => ("personal_data", None),
            Finding::Stale { fact, kind: DatedFact::Prices } => ("old_price", Some(fact)),
            Finding::Stale { fact, kind: DatedFact::Headcount } => ("old_headcount", Some(fact)),
            Finding::Stale { fact, kind: DatedFact::Certificates } => ("old_certificate", Some(fact)),
            Finding::Stale { fact, kind: DatedFact::ProjectValues } => ("old_project_value", Some(fact)),
            Finding::Ended { until } => ("source_ended", Some(until)),
            Finding::NoSource => ("no_source", None),
        };
        Self { kind, words }
    }
}

/// Suggestions are asked for, decided on and taken back until the bid is released. A decision made later would
/// say that a text is in a bid pack that does not hold it.
pub(crate) fn require_before_release(state: &TenderState) -> Result<(), CommandError> {
    match state.tender.as_ref().ok_or(NOT_FOUND)?.status {
        TenderStatus::Draft | TenderStatus::Open | TenderStatus::WithAuthority => Ok(()),
        TenderStatus::Approved | TenderStatus::Submitted | TenderStatus::Closed | TenderStatus::Shredded => {
            Err(REFUSED)
        }
    }
}

/// Whether a requirement has a suggestion that is accepted or can be. Another one would put two texts in the bid. One
/// that was found wrong after a release is in no bid any more.
fn has_a_usable_one(state: &TenderState, stored: &[StoredSuggestion], req_id: ReqId) -> bool {
    let usable = stored.iter().filter(|s| s.req_id == req_id && !state.found_wrong(req_id, &s.text));
    usable.into_iter().any(|s| match s.decision {
        SuggestionDecision::Accepted => true,
        SuggestionDecision::Proposed => s.checks.all_passed() && !s.sources.is_empty(),
        SuggestionDecision::Rejected => false,
    })
}

fn anchor_of(requirement: &Requirement) -> Result<NonEmptyText, CommandError> {
    let place = match &requirement.clause_ref {
        Some(clause) => format!("Clause {clause}"),
        None => format!("Page {}", requirement.page.get()),
    };
    NonEmptyText::new(&place).map_err(|_| INVALID)
}

impl App {
    /// Asks the local model for one suggestion. It runs for a minute or more on a PC without a GPU.
    pub fn draft_suggestion(&self, tender_id: WorkpackId, req_id: ReqId) -> Result<SuggestionDraftView, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let (model, model_pid) = self.generator_client(DRAFT_TIMEOUT).ok_or(UNAVAILABLE)?;
        let (state, requirement) = self.wants_a_suggestion(tender_id, req_id)?;
        let elsewhere = self.known_tenders(tender_id, &state)?;
        let (candidates, without) = self.proofs(tender_id, &state, &requirement, &elsewhere)?;
        let request = PolishRequest {
            req_id,
            round: polish_round(&state),
            requirement: requirement.quote.as_str(),
            anchor: &anchor_of(&requirement)?,
            candidates: &candidates,
            draft: &self.draft_texts(tender_id, &state)?.texts.join("\n"),
            other_clients: &elsewhere.other_clients,
            policy: &self.store.org_policy()?,
            today: state.today(self.clock.now()),
        };
        let measured = TelemetryGenerator::new(&model, self, model_pid);
        let outcome = match polish(&request, &measured, self.ids.as_ref()) {
            // Minutes have passed. The index may be wiped by now or an offer withdrawn, and a suggestion keeps passages.
            Ok(Polished::Suggested(_)) if !self.still_there(tender_id, &candidates)? => {
                GapReason::NoProvenContent.into()
            }
            Ok(Polished::Suggested(suggestion)) => {
                let _turn = self.bid_text.lock().unwrap_or_else(PoisonError::into_inner);
                // The bid may be released by now, or the same press came twice.
                self.wants_a_suggestion(tender_id, req_id)?;
                self.save_suggestion(tender_id, &suggestion)?;
                DraftOutcome::Suggested { suggestion_id: suggestion.suggestion_id }
            }
            Ok(Polished::Gap(gap)) if gap.reason == GapReason::NoProvenContent && !without.held_back.is_empty() => {
                DraftOutcome::Gap { reason: "only_held_files", findings: Vec::new() }
            }
            Ok(Polished::Gap(gap)) if gap.reason == GapReason::NoProvenContent && !without.held_offers.is_empty() => {
                DraftOutcome::Gap { reason: "only_held_offers", findings: Vec::new() }
            }
            Ok(Polished::Gap(gap)) if gap.reason == GapReason::NoProvenContent && !without.of_others.is_empty() => {
                DraftOutcome::Gap { reason: "only_files_of_others", findings: Vec::new() }
            }
            Ok(Polished::Gap(gap)) => gap.reason.into(),
            // Whatever the model server answered, its refusal is no refusal of this PC, such as the lock.
            Err(PolishError::Generator(_)) => return Err(UNAVAILABLE),
            Err(PolishError::Domain(_)) => return Err(INVALID),
        };
        let WithoutFiles { of_others: left_out, held_back, held_offers } = without;
        Ok(SuggestionDraftView { polish: self.final_polish(tender_id)?, outcome, left_out, held_back, held_offers })
    }

    /// Takes back what the Authority decided on a suggestion, which then waits for a decision again.
    pub fn take_back_suggestion(
        &self,
        tender_id: WorkpackId,
        suggestion_id: SuggestionId,
    ) -> Result<FinalPolishView, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let turn = self.bid_text.lock().unwrap_or_else(PoisonError::into_inner);
        let (_, state) = self.tender(tender_id)?;
        require_before_release(&state)?;
        let stored = self.store.suggestions_for_tender(tender_id)?;
        let item = stored.iter().find(|s| s.suggestion_id == suggestion_id).ok_or(NOT_FOUND)?;
        if !clause_stands(&state, item.req_id) {
            return Err(REFUSED);
        }
        // A rejected text may have been replaced since, and the bid takes one text for a requirement.
        if item.decision == SuggestionDecision::Rejected && has_a_usable_one(&state, &stored, item.req_id) {
            return Err(REFUSED);
        }
        self.record_step(&state, item, StepKind::TakenBack, None)?;
        drop(turn);
        self.final_polish(tender_id)
    }

    /// The time of a new decision on a clause. A release names the acceptance that it holds by clause and time, so two
    /// decisions on one clause never share one, whatever the clock of this PC says. Another PC of the Authority may have
    /// made the last one, and only its release tells.
    fn time_of_step(&self, state: &TenderState, req_id: ReqId) -> Result<UtcMillis, CommandError> {
        let tender_id = state.tender.as_ref().ok_or(NOT_FOUND)?.tender_id;
        let (stored, steps) = self.store.suggestion_record(tender_id)?;
        let released = state.approvals.iter().flat_map(|a| &a.insertions).filter(|i| i.req_id == req_id);
        let on_clause: BTreeSet<_> =
            stored.iter().filter(|item| item.req_id == req_id).map(|item| item.suggestion_id).collect();
        let here = steps.iter().filter(|step| on_clause.contains(&step.suggestion_id)).map(|step| step.at);
        let last = here.chain(released.map(|insertion| insertion.accepted_at)).max();
        let now = self.clock.now();
        Ok(last.map_or(Ok(now), |last| UtcMillis::new(last.get() + 1).map(|next| next.max(now)))?)
    }

    /// Records a decision with who made it, why, and the draft that the lead of the section had published by then.
    pub(crate) fn record_step(
        &self,
        state: &TenderState,
        item: &StoredSuggestion,
        kind: StepKind,
        reason: Option<NonEmptyText>,
    ) -> Result<(), CommandError> {
        let made = SuggestionStep {
            suggestion_id: item.suggestion_id,
            kind,
            at: self.time_of_step(state, item.req_id)?,
            by: Some(self.actor()?.key_id),
            reason,
            lead: state.lead_input(item.req_id),
        };
        let event_type = match kind {
            StepKind::Accepted => "SuggestionAccepted",
            StepKind::Rejected => "SuggestionRejected",
            StepKind::TakenBack => "SuggestionDecisionTakenBack",
        };
        let said = serde_json::to_vec(&serde_json::json!({
            "text": item.text,
            "reason": made.reason,
            "lead": made.lead,
        }))
        .map_err(|_| INVALID)?;
        let change = self.entry_over(event_type, &item.suggestion_id.to_string(), &said)?;
        if self.store.decide_suggestion(&made, change)? { Ok(()) } else { Err(REFUSED) }
    }

    /// The audit entry of a change that the person at this PC makes to `object_id`.
    pub(crate) fn change_entry(&self, event_type: &str, object_id: &str) -> Result<AuditEntry, CommandError> {
        self.entry_over(event_type, object_id, object_id.as_bytes())
    }

    /// The same, with the hash of what the change says, so that the audit log shows a later edit of it.
    pub(crate) fn entry_over(
        &self,
        event_type: &str,
        object_id: &str,
        said: &[u8],
    ) -> Result<AuditEntry, CommandError> {
        Ok(AuditEntry {
            ts: self.clock.now(),
            actor_key_id: self.actor()?.key_id,
            event_type: NonEmptyText::new(event_type).map_err(|_| INVALID)?,
            object_id: Some(object_id.to_owned()),
            payload_hash: Sha256Hex::parse(&hex::encode(Sha256::digest(said))).map_err(|_| INVALID)?,
        })
    }

    fn wants_a_suggestion(
        &self,
        tender_id: WorkpackId,
        req_id: ReqId,
    ) -> Result<(TenderState, Requirement), CommandError> {
        let (_, state) = self.tender(tender_id)?;
        require_before_release(&state)?;
        let requirement = state.requirements.get(&req_id).filter(|r| r.is_asked()).cloned().ok_or(NOT_FOUND)?;
        if has_a_usable_one(&state, &self.store.suggestions_for_tender(tender_id)?, req_id) {
            return Err(REFUSED);
        }
        Ok((state, requirement))
    }

    pub(crate) fn known_tenders(
        &self,
        tender_id: WorkpackId,
        state: &TenderState,
    ) -> Result<KnownTenders, CommandError> {
        let buyer = state.tender.as_ref().and_then(|t| t.buyer.as_deref());
        let is_other = |name: &String| buyer.is_none_or(|ours| !can_mean(name, ours));
        let clients: Vec<String> = self.store.organisation_names()?.map_or_default(|signed| signed.clients).into();
        let other_clients = clients.into_iter().filter(is_other).collect();
        let mut known = KnownTenders { documents: document_hashes(state), other_clients };
        for other in self.workpacks()?.into_iter().filter(|id| *id != tender_id) {
            // One tender that cannot be read stops the work on no other.
            let Ok(view) = self.service.view(other) else { continue };
            known.documents.extend(document_hashes(&view.state));
            let name = view.state.tender.and_then(|t| t.buyer).filter(|name| !name.trim().is_empty());
            // Kept beside a name with other letters or another apostrophe, because a text is searched for each.
            let is_new = |name: &String| !known.other_clients.iter().any(|had| Key::of(had) == Key::of(name));
            let name = name.filter(|name| is_other(name) && is_new(name));
            known.other_clients.extend(name);
        }
        Ok(known)
    }

    /// The best passages of the organisation's own files on this PC, and the names of the files that would have
    /// given one but do not name the organisation (FR-106) or wait for somebody to allow them (FR-16). A tender says
    /// what a bidder must hold, which proves nothing about this one, so the documents of every tender that this PC
    /// knows are left out too.
    fn own_passages(
        &self,
        query: &str,
        tenders: &KnownTenders,
    ) -> Result<(Vec<IndexedChunk>, WithoutFiles), CommandError> {
        let embedder = self.embedder_client();
        let measured = embedder.as_ref().map(|(client, pid)| TelemetryEmbedder::new(client, self, *pid));
        let by_meaning =
            measured.as_ref().and_then(|client| self.find_passages(Some(client as &dyn Embedder), query, tenders).ok());
        let mut passages = match by_meaning {
            Some(passages) => passages,
            None => self.find_passages(None, query, tenders)?,
        };
        let found = std::mem::take(&mut passages.found);
        let (mut own, mut without) = (Vec::new(), WithoutFiles::default());
        for (_, chunk) in found.into_iter().filter(|(_, chunk)| !tenders.documents.contains(&chunk.sha256)) {
            if own.len() == MAX_CANDIDATES {
                break;
            }
            if passages.may_use(&chunk) {
                own.push(chunk);
            } else if passages.whose.may_prove(chunk.file_id) {
                without.held_back.insert(chunk.file_name);
            } else if passages.whose.of(chunk.file_id) == Ownership::NotOurs {
                without.of_others.insert(chunk.file_name);
            }
        }
        Ok((own, without))
    }

    /// What a text for this requirement may rest on, and the names of the files that it does without. The passages that
    /// a Bid Manager offers for it come first: a person chose them.
    fn proofs(
        &self,
        tender_id: WorkpackId,
        state: &TenderState,
        requirement: &Requirement,
        tenders: &KnownTenders,
    ) -> Result<(Vec<Candidate>, WithoutFiles), CommandError> {
        let whose = self.whose_offers(tender_id, state)?;
        let (offered, no_proof): (Vec<_>, Vec<_>) = self
            .offered_for(tender_id, state, requirement.req_id)?
            .into_iter()
            .partition(|(_, offer)| whose.may_prove(offer.offer_id));
        let withheld = self.withheld(offered.iter().map(|(_, offer)| offer), &tenders.other_clients)?;
        let (mut own, mut without) = self.own_passages(requirement.quote.as_str(), tenders)?;
        for (_, offer) in &offered {
            let names = match withheld.get(&offer.offer_id) {
                None => continue,
                Some(Withheld::HeldHere) => &mut without.held_back,
                Some(Withheld::NamesClient) => &mut without.held_offers,
            };
            names.insert(offer.title.as_str().to_owned());
        }
        without.of_others.extend(no_proof.into_iter().map(|(_, offer)| offer.title.as_str().to_owned()));
        let is_among = |had: &[Candidate], text: &str| had.iter().any(|one| one.text.trim() == text.trim());
        let mut candidates = Vec::new();
        for (by, offer) in offered.into_iter().filter(|(_, offer)| !withheld.contains_key(&offer.offer_id)) {
            // Two people may offer the same passage.
            if !is_among(&candidates, offer.passage.as_str()) {
                candidates.push(offered_candidate(by, offer)?);
            }
        }
        // This PC may hold the same document. When it holds another one that fits, that one keeps a place: offered
        // passages that do not answer the requirement must not shut it out.
        own.retain(|passage| !is_among(&candidates, &passage.text));
        candidates.truncate(MAX_CANDIDATES - usize::from(!own.is_empty()));
        for passage in own {
            if !is_among(&candidates, &passage.text) {
                candidates.push(candidate(&passage)?);
            }
        }
        candidates.truncate(MAX_CANDIDATES);
        Ok((candidates, without))
    }

    /// Whether every file that these come from is in the index as it was, and every offered passage still offered. A
    /// file that was read again unchanged has new passages and its old ID.
    fn still_there(&self, tender_id: WorkpackId, candidates: &[Candidate]) -> Result<bool, CommandError> {
        let offered: BTreeSet<_> = self.offered(tender_id)?.into_iter().map(|(_, offer)| offer.offer_id).collect();
        let sources: BTreeSet<Uuid7> = candidates.iter().filter_map(|c| c.source_ref.as_str().parse().ok()).collect();
        let files = sources.difference(&offered).copied().collect();
        Ok(self.store.files_where(&files, |_| true)?.len() == files.len())
    }
}

fn offered_candidate(by: KeyId, offer: Offer) -> Result<Candidate, CommandError> {
    Ok(Candidate {
        source_ref: NonEmptyText::new(&offer.offer_id.to_string()).map_err(|_| INVALID)?,
        title: offer.title,
        text: offer.passage.as_str().to_owned(),
        page: offer.page,
        doc_date: offer.doc_date,
        origin: Origin::OwnRecord,
        offered_by: Some(by),
    })
}

fn candidate(passage: &IndexedChunk) -> Result<Candidate, CommandError> {
    Ok(Candidate {
        source_ref: NonEmptyText::new(&passage.file_id.to_string()).map_err(|_| INVALID)?,
        title: NonEmptyText::new(&passage.file_name).map_err(|_| INVALID)?,
        text: passage.text.clone(),
        page: passage.page,
        doc_date: passage.doc_date,
        origin: Origin::OwnRecord,
        offered_by: None,
    })
}

/// What the tenders on this PC and the names that the Authority entered say about other clients.
#[derive(Default)]
pub(crate) struct KnownTenders {
    pub documents: BTreeSet<Sha256Hex>,
    /// The names that no text for this tender may say, and that hold a passage back. A client that never had a tender on
    /// this PC and that the Authority did not enter is not among them.
    pub other_clients: Vec<String>,
}

fn document_hashes(state: &TenderState) -> BTreeSet<Sha256Hex> {
    state.documents.values().map(|doc| doc.sha256.clone()).collect()
}
