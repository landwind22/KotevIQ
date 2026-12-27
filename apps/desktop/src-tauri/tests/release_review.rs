//! The owners' answers to a release, on the PCs of a whole team (UC-10, N-11).
#![allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

mod common;

use common::{Pc, Team, answer, docx_text, finance_section, hse_section, open_tender, pack_parts, unblock_all_gates};
use kotev_desktop::ErrorCode;
use kotev_desktop::release_review::{OwnReleaseView, SectionReviewView};
use kotev_domain::ids::{SectionId, WorkpackId};
use kotev_domain::tender::{ReviewDecision, SectionStatus, TenderStatus};

/// A tender with two drafts that the Authority has released, known on every PC.
fn released_tender(team: &Team) -> WorkpackId {
    let wp = open_tender(team);
    answer(&team.hse_lead, wp, hse_section(), "HSE-FIRST-TEXT", &[]);
    answer(&team.finance_lead, wp, finance_section(), "FINANCE-TEXT", &[]);
    team.sync_all();
    unblock_all_gates(team, wp);
    team.authority.app().release_bid(wp).unwrap();
    team.sync_all();
    wp
}

fn release_on(pc: &Pc, wp: WorkpackId, section: SectionId) -> OwnReleaseView {
    pc.app().my_section(wp, Some(section)).unwrap().release.unwrap()
}

fn review_on_the_desk(pc: &Pc, wp: WorkpackId, section: SectionId) -> SectionReviewView {
    let release = pc.app().authority_desk(wp).unwrap().release.unwrap();
    release.sections.into_iter().find(|review| review.section_id == section).unwrap()
}

fn asks_for_a_review(pc: &Pc, wp: WorkpackId) -> bool {
    pc.app().my_in_app_alerts(wp).unwrap().iter().any(|alert| alert.code == "N-11")
}

#[test]
fn uc_10_an_owner_accepts_the_release_and_the_authority_sees_who_has_not_answered() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    assert_eq!(team.hse_lead.app().my_section(wp, None).unwrap().release, None);
    assert_eq!(team.authority.app().authority_desk(wp).unwrap().release, None);

    let team = Team::enrolled();
    let wp = released_tender(&team);
    let release = release_on(&team.hse_lead, wp, hse_section());
    assert_eq!((release.round, release.review), (1, None));
    assert!(asks_for_a_review(&team.hse_lead, wp), "n_11_the_owner_is_asked");

    let mine = team.hse_lead.app().review_release(wp, hse_section(), release.approval_id, true).unwrap();
    assert_eq!(mine.release.unwrap().review, Some(ReviewDecision::Accepted));
    assert_eq!((mine.section.status, mine.tender.status), (SectionStatus::Reviewed, TenderStatus::Approved));
    assert!(!asks_for_a_review(&team.hse_lead, wp), "n_11_an_answered_release_asks_no_more");
    team.sync_all();
    assert!(asks_for_a_review(&team.finance_lead, wp), "another owner's answer is not theirs");
    for pc in [&team.authority, &team.bid_manager] {
        assert_eq!(review_on_the_desk(pc, wp, hse_section()).review, Some(ReviewDecision::Accepted));
        assert_eq!(review_on_the_desk(pc, wp, finance_section()).review, None);
    }
    assert!(team.authority.app().final_polish(wp).unwrap().bid_pack.is_some());
}

#[test]
fn uc_10_a_mistake_found_after_the_release_goes_back_and_the_next_round_carries_the_correction() {
    let team = Team::enrolled();
    let wp = released_tender(&team);
    let authority = team.authority.app();
    let lead = team.hse_lead.app();
    let first = release_on(&team.hse_lead, wp, hse_section());
    // The owner accepts, and finds the mistake later.
    lead.review_release(wp, hse_section(), first.approval_id, true).unwrap();
    assert!(lead.publish_version(wp, hse_section(), b"HSE-SECOND-TEXT").is_err(), "a released bid does not change");
    let back = lead.review_release(wp, hse_section(), first.approval_id, false).unwrap();
    assert_eq!(back.tender.status, TenderStatus::Open);
    assert_eq!(back.release.unwrap().review, Some(ReviewDecision::Corrected));
    team.sync_all();

    let polish = authority.final_polish(wp).unwrap();
    assert_eq!((polish.tender_status, polish.round, polish.bid_pack), (TenderStatus::Open, 2, None));
    let sent_back = review_on_the_desk(&team.authority, wp, hse_section());
    assert_eq!((sent_back.review, sent_back.new_draft), (Some(ReviewDecision::Corrected), false));
    assert!(!asks_for_a_review(&team.finance_lead, wp), "no release stands, so nobody is asked");

    team.set_clocks("2027-02-03T09:00:00Z");
    lead.publish_version(wp, hse_section(), b"HSE-SECOND-TEXT").unwrap();
    team.sync_all();
    assert!(review_on_the_desk(&team.authority, wp, hse_section()).new_draft);
    assert!(!review_on_the_desk(&team.authority, wp, finance_section()).new_draft);

    assert_eq!(authority.release_bid(wp).unwrap().round, 2);
    let pack = authority.release_file(wp, 2).unwrap().unwrap();
    let text = docx_text(&pack_parts(&pack.content)[0].1);
    assert!(text.contains("HSE-SECOND-TEXT") && !text.contains("HSE-FIRST-TEXT"), "{text}");
    team.sync_all();
    let second = release_on(&team.hse_lead, wp, hse_section());
    assert_eq!((second.round, second.review), (2, None), "every owner answers for the new round");
    assert!(asks_for_a_review(&team.hse_lead, wp));
    assert!(asks_for_a_review(&team.finance_lead, wp));
}

#[test]
fn uc_10_c_11_an_owner_answers_only_for_their_own_section_and_only_for_the_round_they_saw() {
    let team = Team::enrolled();
    let wp = released_tender(&team);
    let first = release_on(&team.hse_lead, wp, hse_section());
    for pc in [&team.finance_lead, &team.bid_manager, &team.authority] {
        let refused = pc.app().review_release(wp, hse_section(), first.approval_id, false).unwrap_err();
        assert_eq!(refused.code, ErrorCode::NotFound, "{:?}", pc.role);
    }
    team.sync_all();
    assert_eq!(team.authority.app().authority_desk(wp).unwrap().tender.status, TenderStatus::Approved);

    let lead = team.hse_lead.app();
    lead.review_release(wp, hse_section(), first.approval_id, false).unwrap();
    // A second click changes nothing and is no error.
    lead.review_release(wp, hse_section(), first.approval_id, false).unwrap();
    team.sync_all();
    team.authority.app().release_bid(wp).unwrap();
    team.sync_all();
    for accepted in [true, false] {
        assert!(lead.review_release(wp, hse_section(), first.approval_id, accepted).is_err());
    }
    assert_eq!(release_on(&team.hse_lead, wp, hse_section()).review, None);
}
