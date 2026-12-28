//! The Bid Manager and the Authority call something wrong that the AI read or wrote, and the bid waits until the
//! Authority settles it (FR-107, C-10, C-11, ADR-0076).
#![allow(clippy::unwrap_used, clippy::panic, reason = "a panic in a test is a failed assertion")]

mod common;

use common::{Team, finance_section, gate, hse_section, make_ready, open_tender, propose_text, released_text_of};
use kotev_desktop::ErrorCode;
use kotev_desktop::change_trace::TracedWhat;
use kotev_desktop::doubts::Finding;
use kotev_domain::event::{DoubtSettled, EventBody};
use kotev_domain::ids::DoubtId;
use kotev_domain::readiness::{ReleaseRule, Threshold};
use kotev_domain::tender::{AiOutput, Binding, DoubtKind, DoubtOutcome, Supersession, TenderStatus};
use kotev_domain::time::UtcMillis;
use kotev_testkit::fixtures::{id, text};

const INVENTED: &str = "We hold ISO 45001 certificate HS-9999.";

#[test]
fn fr_107_a_requirement_that_was_read_wrong_holds_the_release_until_the_authority_corrects_it() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let req_id = gate(&team.hse_lead, hse_section());
    let (authority, bid_manager, lead) = (team.authority.app(), team.bid_manager.app(), team.hse_lead.app());
    make_ready(&team, wp);
    let rule = ReleaseRule::Overall(Threshold::new(9_000).unwrap());
    authority.set_bid_rules(wp, rule, vec!["ISO 45001 certificate".to_owned()]).unwrap();
    team.sync_all();
    assert!(authority.final_polish(wp).unwrap().ready);

    let note = text("Page 1 asks for ISO 45001 of the subcontractor");
    let refused = lead.raise_doubt(wp, req_id, AiOutput::Reading, DoubtKind::WrongMeaning, note.clone()).unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotAllowed);
    let desk = bid_manager.raise_doubt(wp, req_id, AiOutput::Reading, DoubtKind::WrongMeaning, note).unwrap();
    let [doubt] = desk.doubts.as_slice() else { panic!("{:?}", desk.doubts) };
    let doubt_id = doubt.doubt_id;
    team.sync_all();

    let polish = authority.final_polish(wp).unwrap();
    assert_eq!((polish.blocked, polish.open_doubts, polish.ready), (false, 1, false));
    assert_eq!(authority.release_bid(wp).unwrap_err().code, ErrorCode::Refused);
    // C-11: the lead who answers the clause is told, and nobody else.
    assert_eq!(lead.my_section(wp, None).unwrap().doubts.iter().map(|d| d.doubt_id).collect::<Vec<_>>(), [doubt_id]);
    assert_eq!(team.finance_lead.app().my_section(wp, Some(finance_section())).unwrap().doubts, []);

    let quote = text("The subcontractor shall hold a valid certificate for safety at work.");
    let corrected = Finding::Corrected { quote: quote.clone(), binding: Binding::Required };
    let why = || text("I read page 1 again");
    for (app, code) in [(lead, ErrorCode::NotAllowed), (bid_manager, ErrorCode::NotAllowed)] {
        assert_eq!(app.settle_doubt(wp, doubt_id, corrected.clone(), &why()).unwrap_err().code, code);
    }
    let desk = authority.settle_doubt(wp, doubt_id, corrected, &why()).unwrap();
    assert_eq!((desk.readiness.open_doubts, desk.readiness.ready), (0, false), "nobody has answered the new words");
    let new = desk.requirements.iter().find(|r| r.quote == quote).unwrap();
    let old = desk.requirements.iter().find(|r| r.req_id == req_id).unwrap();
    assert_eq!(old.superseded, Some(Supersession::ReplacedBy(new.req_id)));
    // The better words name the component no more. The clause stays its gate, and nobody is told that it is missing.
    assert_eq!((new.listed_as.clone(), desk.rules.not_in_tender), (Some(text("ISO 45001 certificate")), Vec::new()));
    team.sync_all();
    let section = lead.my_section(wp, None).unwrap();
    assert!(section.requirements.iter().any(|r| r.req_id == new.req_id) && section.doubts.is_empty());
    let traced = bid_manager.change_trace(wp).unwrap();
    assert_eq!(
        (&traced.changes[0].what, traced.changes[0].req_id),
        (&TracedWhat::ReadingCorrected { to: quote, was: Binding::Gate, binding: Binding::Required }, req_id)
    );
}

#[test]
fn fr_107_a_text_that_the_bid_manager_finds_wrong_after_the_release_is_not_in_the_next_one() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let req_id = gate(&team.hse_lead, hse_section());
    team.set_clocks("2027-02-02T09:00:00Z");
    let (authority, bid_manager) = (team.authority.app(), team.bid_manager.app());
    propose_text(&team.authority, wp, req_id, id(930), INVENTED);
    authority.decide_suggestion(wp, id(930), true, "The certificate is on file").unwrap();
    make_ready(&team, wp);
    authority.release_bid(wp).unwrap();
    team.sync_all();
    assert!(released_text_of(authority, wp, 1).contains(INVENTED));

    let released = bid_manager.change_trace(wp).unwrap();
    let accepted_at = released.changes.iter().find(|c| matches!(c.what, TracedWhat::TextDecided { .. })).unwrap().at;
    let unknown = AiOutput::InsertedText { accepted_at: UtcMillis::new(accepted_at.get() + 1).unwrap() };
    let about = AiOutput::InsertedText { accepted_at };
    let raise = |about| bid_manager.raise_doubt(wp, req_id, about, DoubtKind::NotInSource, text("No such number"));
    assert_eq!(raise(unknown).unwrap_err().code, ErrorCode::NotFound);
    let desk = raise(about).unwrap();
    assert_eq!(desk.tender.status, TenderStatus::Approved, "a doubt alone changes no release");
    let doubt_id = desk.doubts[0].doubt_id;
    team.sync_all();

    team.set_clocks("2027-02-02T10:00:00Z");
    let desk = authority.settle_doubt(wp, doubt_id, Finding::Struck, &text("The register has HS-4471")).unwrap();
    assert_eq!((desk.tender.status, desk.readiness.ready), (TenderStatus::Open, true));
    let polish = authority.final_polish(wp).unwrap();
    assert_eq!((polish.suggestions[0].state, polish.suggestions[0].decided.is_some()), ("found_wrong", false));
    for accepted in [true, false] {
        let again = authority.decide_suggestion(wp, id(930), accepted, "Once more").unwrap_err();
        assert_eq!(again.code, ErrorCode::Refused, "nothing is left to decide on words that were found wrong");
    }
    authority.release_bid(wp).unwrap();
    assert!(!released_text_of(authority, wp, 2).contains(INVENTED));
}

/// The bid was sent back, and the Authority accepted the text again before anybody saw that it is wrong.
#[test]
fn fr_107_words_that_were_found_wrong_stay_out_although_they_were_accepted_again() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let req_id = gate(&team.hse_lead, hse_section());
    team.set_clocks("2027-02-02T09:00:00Z");
    let (authority, lead) = (team.authority.app(), team.hse_lead.app());
    propose_text(&team.authority, wp, req_id, id(930), INVENTED);
    authority.decide_suggestion(wp, id(930), true, "The certificate is on file").unwrap();
    let accepted_at = authority.final_polish(wp).unwrap().suggestions[0].decided.as_ref().unwrap().at;
    make_ready(&team, wp);
    authority.release_bid(wp).unwrap();
    team.sync_all();
    let approval_id = lead.my_section(wp, None).unwrap().release.unwrap().approval_id;
    lead.review_release(wp, hse_section(), approval_id, false).unwrap();
    team.sync_all();
    team.set_clocks("2027-02-02T10:00:00Z");
    authority.take_back_suggestion(wp, id(930)).unwrap();
    authority.decide_suggestion(wp, id(930), true, "The certificate is on file since May").unwrap();

    let about = AiOutput::InsertedText { accepted_at };
    let bid_manager = team.bid_manager.app();
    let raised = bid_manager.raise_doubt(wp, req_id, about, DoubtKind::NotInSource, text("No such number")).unwrap();
    team.sync_all();
    authority.settle_doubt(wp, raised.doubts[0].doubt_id, Finding::Struck, &text("The register has HS-4471")).unwrap();
    assert_eq!(authority.final_polish(wp).unwrap().suggestions[0].state, "found_wrong");
    authority.release_bid(wp).unwrap();
    assert!(!released_text_of(authority, wp, 2).contains(INVENTED));
}

#[test]
fn fr_107_a_text_that_was_found_wrong_stays_out_of_the_release_when_the_app_stopped_before_it_was_taken_back() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let req_id = gate(&team.hse_lead, hse_section());
    team.set_clocks("2027-02-02T09:00:00Z");
    let authority = team.authority.app();
    propose_text(&team.authority, wp, req_id, id(930), INVENTED);
    authority.decide_suggestion(wp, id(930), true, "The certificate is on file").unwrap();
    make_ready(&team, wp);
    authority.release_bid(wp).unwrap();
    let accepted_at = authority.final_polish(wp).unwrap().suggestions[0].decided.as_ref().unwrap().at;
    let about = AiOutput::InsertedText { accepted_at };
    let doubt_id =
        authority.raise_doubt(wp, req_id, about, DoubtKind::NotInSource, text("No")).unwrap().doubts[0].doubt_id;
    team.set_clocks("2027-02-02T10:00:00Z");
    // The finding is in the history of the team, and this PC still holds the text as accepted.
    let settled = DoubtSettled { doubt_id, outcome: DoubtOutcome::Struck, reason: text("The register has HS-4471") };
    authority.execute(wp, EventBody::DoubtSettled(settled)).unwrap();
    assert!(authority.final_polish(wp).unwrap().suggestions[0].decided.is_some());
    authority.release_bid(wp).unwrap();
    assert!(!released_text_of(authority, wp, 2).contains(INVENTED));
}

#[test]
fn fr_107_whoever_raised_a_doubt_takes_it_back_and_a_settled_one_stays_settled() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let req_id = gate(&team.hse_lead, hse_section());
    let (authority, bid_manager) = (team.authority.app(), team.bid_manager.app());
    let doubt = |app: &kotev_desktop::App| -> DoubtId {
        let desk = app.raise_doubt(wp, req_id, AiOutput::Reading, DoubtKind::WrongWords, text("5 years")).unwrap();
        desk.doubts.iter().find(|d| d.settled.is_none()).unwrap().doubt_id
    };
    let own = doubt(bid_manager);
    let desk = bid_manager.settle_doubt(wp, own, Finding::Stands, &text("I read the wrong page")).unwrap();
    let settled = desk.doubts[0].settled.as_ref().unwrap();
    assert_eq!((&settled.outcome, desk.readiness.open_doubts), (&DoubtOutcome::Stands, 0));
    team.sync_all();
    let again = authority.settle_doubt(wp, own, Finding::Struck, &text("late")).unwrap_err();
    assert_eq!(again.code, ErrorCode::Refused);
    let of_the_authority = doubt(authority);
    team.sync_all();
    let refused = bid_manager.settle_doubt(wp, of_the_authority, Finding::Stands, &text("no")).unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotAllowed);
}
