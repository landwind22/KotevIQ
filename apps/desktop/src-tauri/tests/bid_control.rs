//! Requirements that move, milestones, and missing items that are asked for or waived, on the PCs of a
//! whole team (FR-03, FR-15, N-03).
#![allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

mod common;

use common::{Pc, Team, answer, finance_section, gate, hse_section, open_tender, unblock_all_gates};
use kotev_desktop::ErrorCode;
use kotev_desktop::reminders::Addresses;
use kotev_domain::ids::{MissingItemId, ReqId, SectionId, WorkpackId};
use kotev_domain::tender::{MissingItem, MissingItemStatus, RequirementStatus};
use kotev_testkit::fixtures::{id, text, ts};

fn items_on(pc: &Pc, wp: WorkpackId, section: SectionId) -> Vec<MissingItem> {
    pc.app().my_section(wp, Some(section)).unwrap().missing_items
}

/// The HSE lead has published a draft and logged a missing certificate for their pass/fail requirement.
fn tender_with_a_gap(team: &Team) -> (WorkpackId, ReqId, MissingItemId) {
    let wp = open_tender(team);
    answer(&team.hse_lead, wp, hse_section(), "HSE plan", &[]);
    let req_id = gate(&team.hse_lead, hse_section());
    team.hse_lead.app().log_missing_item(wp, req_id, text("ISO 45001 certificate"), None).unwrap();
    team.sync_all();
    let item_id = items_on(&team.hse_lead, wp, hse_section())[0].item_id;
    (wp, req_id, item_id)
}

#[test]
fn fr_03_a_requirement_in_the_wrong_section_moves_with_its_open_gap_and_without_the_old_claims() {
    let team = Team::enrolled();
    let (wp, req_id, item_id) = tender_with_a_gap(&team);
    for lead in [&team.hse_lead, &team.finance_lead] {
        let refused = lead.app().move_requirement(wp, req_id, finance_section()).unwrap_err();
        assert_eq!(refused.code, ErrorCode::NotAllowed);
    }

    let desk = team.bid_manager.app().move_requirement(wp, req_id, finance_section()).unwrap();
    let moved = desk.requirements.iter().find(|r| r.req_id == req_id).unwrap();
    assert_eq!((moved.section_id, moved.status), (finance_section(), RequirementStatus::Assigned));
    assert_eq!(moved.evidence, []);
    // A second press changes nothing and is no error.
    team.bid_manager.app().move_requirement(wp, req_id, finance_section()).unwrap();
    team.sync_all();

    assert_eq!(items_on(&team.hse_lead, wp, hse_section()), []);
    let hse = team.hse_lead.app().my_section(wp, None).unwrap();
    assert!(hse.requirements.iter().all(|r| r.req_id != req_id), "the old owner no longer sees it (C-11)");
    let finance = team.finance_lead.app().my_section(wp, None).unwrap();
    assert!(finance.requirements.iter().any(|r| r.req_id == req_id));
    assert_eq!(finance.missing_items[0].item_id, item_id);
    assert_eq!(finance.missing_items[0].owner_key_id, finance.section.owner_key_id);
}

#[test]
fn c_10_the_bid_manager_cannot_undo_a_status_of_the_authority_by_moving_the_requirement() {
    let team = Team::enrolled();
    let (wp, req_id, _) = tender_with_a_gap(&team);
    let authority = team.authority.app();
    authority
        .override_requirement_view(wp, req_id, RequirementStatus::NotMet, text("The copy is out of date"))
        .unwrap();
    team.sync_all();

    let bid_manager = team.bid_manager.app();
    let refused = bid_manager.move_requirement(wp, req_id, finance_section()).unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotAllowed);
    team.sync_all();
    let desk = authority.authority_desk(wp).unwrap();
    let kept = desk.requirements.iter().find(|r| r.req_id == req_id).unwrap();
    assert_eq!((kept.section_id, kept.status), (hse_section(), RequirementStatus::NotMet));

    let moved = authority.move_requirement(wp, req_id, finance_section()).unwrap();
    assert_eq!(moved.requirements.iter().find(|r| r.req_id == req_id).unwrap().section_id, finance_section());
}

#[test]
fn fr_03_a_requirement_of_a_released_bid_stays_where_it_is() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    answer(&team.hse_lead, wp, hse_section(), "HSE plan", &[]);
    let req_id = gate(&team.hse_lead, hse_section());
    team.sync_all();
    unblock_all_gates(&team, wp);
    team.authority.app().release_bid(wp).unwrap();
    let refused = team.authority.app().move_requirement(wp, req_id, finance_section()).unwrap_err();
    assert_eq!(refused.code, ErrorCode::Refused);
}

#[test]
fn fr_15_the_owner_asks_for_a_missing_item_and_only_the_authority_waives_it() {
    let team = Team::enrolled();
    let (wp, req_id, item_id) = tender_with_a_gap(&team);
    let finance = team.finance_lead.app();
    assert!(finance.request_missing_item(wp, item_id).is_err(), "it is another section's item");

    let hse = team.hse_lead.app();
    assert_eq!(hse.request_missing_item(wp, item_id).unwrap().status, MissingItemStatus::Requested);
    assert!(hse.request_missing_item(wp, item_id).is_err(), "nobody asks twice");
    team.sync_all();
    for pc in [&team.hse_lead, &team.finance_lead, &team.bid_manager] {
        let refused = pc.app().waive_missing_item(wp, item_id, text("Not needed")).unwrap_err();
        assert_eq!(refused.code, ErrorCode::NotAllowed, "{:?}", pc.role);
    }

    let authority = team.authority.app();
    let before = authority.authority_desk(wp).unwrap().readiness;
    let waived = authority.waive_missing_item(wp, item_id, text("The buyer accepts a letter")).unwrap();
    assert!(matches!(waived.status, MissingItemStatus::Waived { .. }));
    let desk = authority.authority_desk(wp).unwrap();
    assert_eq!(desk.readiness.blocked, before.blocked, "waiving the item does not meet the requirement");
    team.sync_all();
    let shown = &items_on(&team.hse_lead, wp, hse_section())[0];
    assert!(
        matches!(&shown.status, MissingItemStatus::Waived { reason, .. } if reason.as_str() == "The buyer accepts a letter")
    );
    // The requirement can get another item, because the first one is closed.
    hse.log_missing_item(wp, req_id, text("Letter from the certifier"), None).unwrap();
}

#[test]
fn fr_86_a_private_section_asks_for_nothing() {
    let team = Team::enrolled();
    let (wp, _, item_id) = tender_with_a_gap(&team);
    team.hse_lead.app().set_section_publishable(hse_section(), false).unwrap();
    let refused = team.hse_lead.app().request_missing_item(wp, item_id).unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotAllowed);
    team.bid_manager.app().request_missing_item(wp, item_id).unwrap();
}

#[test]
fn n_03_the_authority_sets_a_milestone_moves_it_and_is_reminded_of_the_new_day() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let app = team.authority.app();
    let set = |changed, name, due| app.set_milestone(wp, changed, text(name), ts(due));
    let first = set(None, "Internal HSE review", "2027-02-20T12:00:00Z").unwrap().milestones;
    assert_eq!((first.len(), first[0].label.as_str()), (1, "Internal HSE review"));
    let review = first[0].milestone_id;
    let moved = set(Some(review), "Internal HSE review", "2027-02-22T12:00:00Z").unwrap().milestones;
    assert_eq!((moved.len(), moved[0].due_at), (1, ts("2027-02-22T12:00:00Z")));

    assert_eq!(set(None, "Too late", "2027-03-10T15:00:00Z").unwrap_err().code, ErrorCode::Refused);
    assert_eq!(set(None, "Past", "2027-01-31T12:00:00Z").unwrap_err().code, ErrorCode::Refused);
    let unknown = set(Some(id(999)), "Unknown", "2027-02-22T12:00:00Z");
    assert_eq!(unknown.unwrap_err().code, ErrorCode::NotFound);
    let refused = team.bid_manager.app().set_milestone(wp, None, text("Mine"), ts("2027-02-22T12:00:00Z"));
    assert_eq!(refused.unwrap_err().code, ErrorCode::NotAllowed);

    let reminded_at = |at| {
        app.deliver_due(&[], &Addresses::new(), ts(at)).unwrap();
        app.my_in_app_alerts(wp).unwrap().iter().filter(|alert| alert.code == "N-03").count()
    };
    assert_eq!(reminded_at("2027-02-20T12:00:00Z"), 0, "the first day no longer counts");
    assert_eq!(reminded_at("2027-02-21T12:00:00Z"), 1, "one day before");
    assert_eq!(reminded_at("2027-02-22T12:00:00Z"), 2, "when it is due");
}
