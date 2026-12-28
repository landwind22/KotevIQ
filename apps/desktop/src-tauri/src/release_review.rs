//! What the owners of the sections say about a release (UC-10, N-11, ADR-0068).
//!
//! Each owner accepts the release for their own section, or sends it back. One section sent back opens
//! the tender again, and the bid pack of that round no longer counts.

use std::collections::BTreeSet;

use kotev_domain::event::{EventBody, ReviewDecided};
use kotev_domain::ids::{ApprovalId, KeyId, SectionId, WorkpackId};
use kotev_domain::org::Department;
use kotev_domain::state::TenderState;
use kotev_domain::suggestion::{Insertion, Origin};
use kotev_domain::tender::{NonEmptyText, ReviewDecision, TenderStatus};
use kotev_domain::time::UtcMillis;
use serde::Serialize;

use crate::app::App;
use crate::change_trace::left_out;
use crate::error::CommandError;
use crate::owners::{owned_section, owned_sections};
use crate::views::SectionWorkspaceView;

/// The latest release, as the owner of one section sees it. It says nothing about the answers of the
/// other owners (C-11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OwnReleaseView {
    pub approval_id: ApprovalId,
    pub round: u32,
    pub released_at: UtcMillis,
    /// Insertions that Final Polish made in the whole bid.
    pub change_count: u32,
    /// Those that answer a clause of this section. None when the release says only how many there are in the bid.
    pub insertions: Option<Vec<OwnInsertionView>>,
    /// Those that the release before it held and this one does not.
    pub left_out: Vec<OwnInsertionView>,
    pub review: Option<ReviewDecision>,
}

/// A text that the Authority put in the released bid, as the lead of the section reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OwnInsertionView {
    pub clause_ref: Option<String>,
    pub quote: NonEmptyText,
    pub text: NonEmptyText,
    pub origin: Origin,
    pub reason: Option<NonEmptyText>,
    pub decided_with: DecidedWith,
}

/// What the lead had given when the Authority decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DecidedWith {
    /// The latest draft of this section at that moment.
    Draft {
        seq: u32,
    },
    NoDraft,
    /// The clause stood in another section then, and its drafts are not this lead's to read (C-11).
    OtherSection,
    /// The decision is from before the app wrote it down.
    NotNoted,
}

/// The latest release and every owner's answer, for the Authority and the Bid Manager.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReleaseReviewsView {
    pub round: u32,
    pub released_at: UtcMillis,
    pub sections: Vec<SectionReviewView>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SectionReviewView {
    pub section_id: SectionId,
    pub department: Department,
    pub review: Option<ReviewDecision>,
    /// The owner has published another draft since this release.
    pub new_draft: bool,
}

pub(crate) fn own_release(state: &TenderState, section_id: SectionId) -> Option<OwnReleaseView> {
    state.approvals.last().map(|approval| OwnReleaseView {
        approval_id: approval.approval_id,
        round: approval.round,
        released_at: approval.approved_at,
        change_count: approval.change_count,
        insertions: approval.lists_insertions().then(|| {
            approval.insertions_of(section_id).filter_map(|made| own_insertion(state, section_id, made)).collect()
        }),
        left_out: left_out(state)
            .filter(|(before, made, after)| {
                after.approval_id == approval.approval_id && before.inserted_in.get(&made.req_id) == Some(&section_id)
            })
            .filter_map(|(_, made, _)| own_insertion(state, section_id, made))
            .collect(),
        review: approval.reviews.get(&section_id).copied(),
    })
}

fn own_insertion(state: &TenderState, section_id: SectionId, made: &Insertion) -> Option<OwnInsertionView> {
    let req = state.requirements.get(&made.req_id)?;
    let versions = &state.sections.get(&section_id)?.versions;
    Some(OwnInsertionView {
        clause_ref: req.clause_ref.clone(),
        quote: req.quote.clone(),
        text: made.text.clone(),
        origin: made.origin,
        reason: made.reason.clone(),
        decided_with: match made.lead {
            None => DecidedWith::NotNoted,
            Some(lead) if lead.section_id != section_id => DecidedWith::OtherSection,
            Some(lead) => lead
                .draft
                .and_then(|draft| versions.iter().find(|version| version.version_id == draft.version_id))
                .map_or(DecidedWith::NoDraft, |version| DecidedWith::Draft { seq: version.seq }),
        },
    })
}

pub(crate) fn release_reviews(state: &TenderState) -> Option<ReleaseReviewsView> {
    let approval = state.approvals.last()?;
    let mut sections: Vec<SectionReviewView> = state
        .sections
        .values()
        .map(|section| SectionReviewView {
            section_id: section.section_id,
            department: section.department,
            review: approval.reviews.get(&section.section_id).copied(),
            new_draft: section.versions.last().is_some_and(|version| version.created_at > approval.approved_at),
        })
        .collect();
    sections.sort_by_key(|section| section.department);
    Some(ReleaseReviewsView { round: approval.round, released_at: approval.approved_at, sections })
}

pub(crate) fn review_alert_key(workpack_id: WorkpackId, round: u32, section_id: SectionId) -> String {
    format!("N-11/{workpack_id}/{round}/{section_id}")
}

/// The N-11 alerts that still ask this key for an answer. An answered one would ask again for ever.
pub(crate) fn reviews_due(state: &TenderState, workpack_id: WorkpackId, key_id: KeyId) -> BTreeSet<String> {
    let approved = state.tender.as_ref().is_some_and(|tender| tender.status == TenderStatus::Approved);
    let Some(approval) = state.approvals.last().filter(|_| approved) else { return BTreeSet::new() };
    owned_sections(state, key_id)
        .filter(|section| !approval.reviews.contains_key(&section.section_id))
        .map(|section| review_alert_key(workpack_id, approval.round, section.section_id))
        .collect()
}

impl App {
    /// Records the owner's answer to the release they looked at. An answer to an older round is refused,
    /// because the owner has not seen the newer one.
    pub fn review_release(
        &self,
        tender_id: WorkpackId,
        section_id: SectionId,
        approval_id: ApprovalId,
        accepted: bool,
    ) -> Result<SectionWorkspaceView, CommandError> {
        let key_id = self.actor()?.key_id;
        let (_, state) = self.tender(tender_id)?;
        owned_section(&state, key_id, section_id)?;
        let decision = if accepted { ReviewDecision::Accepted } else { ReviewDecision::Corrected };
        let answered = own_release(&state, section_id)
            .is_some_and(|release| release.approval_id == approval_id && release.review == Some(decision));
        if !answered {
            self.execute(tender_id, EventBody::ReviewDecided(ReviewDecided { approval_id, section_id, decision }))?;
        }
        self.my_section(tender_id, Some(section_id))
    }
}
