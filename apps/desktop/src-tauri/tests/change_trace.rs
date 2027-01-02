//! Every change at the Final Authority Gate names its source, its reason and what the lead had written by then
//! (C-09, C-10, UC-08, UC-09, UC-10, ADR-0075).
#![allow(clippy::unwrap_used, clippy::panic, reason = "a panic in a test is a failed assertion")]

mod common;

use std::collections::BTreeSet;
use std::sync::Arc;

use common::{
    NextTime, Pc, Team, answer, finance_section, gate, hse_section, make_ready, open_tender, propose_text,
    released_text, requirements_of, sign_next, started_with,
};
use kotev_desktop::change_trace::{ChangeTraceView, LeadPassage, TracedChangeView, TracedWhat};
use kotev_desktop::release_review::{DecidedWith, OwnReleaseView};
use kotev_desktop::{App, ErrorCode};
use kotev_domain::event::{
    ApprovalReleased, DocumentAdded, EventBody, ImportedForPolish, RequirementsExtracted, Superseded,
};
use kotev_domain::ids::{DocId, ReqId, SectionId, SuggestionId, WorkpackId};
use kotev_domain::org::{Department, Role};
use kotev_domain::suggestion::{Insertion, Origin};
use kotev_domain::tender::{DocKind, PageNo, ReadabilityReport, RequirementStatus, Supersession, TenderStatus};
use kotev_testkit::fixtures::{id, sha, text, ts};

const INSERTED: &str = "We hold ISO 45001 certificate HS-4471.";
const WHY: &str = "The draft names no certificate number";

fn propose(authority: &Pc, wp: WorkpackId, req_id: ReqId, suggestion_id: SuggestionId) {
    propose_text(authority, wp, req_id, suggestion_id, INSERTED);
}

/// As the app publishes a draft: without a word about the status of any clause.
fn publish(pc: &Pc, wp: WorkpackId, section: SectionId, draft: &str) {
    pc.app().set_section_publishable(section, true).unwrap();
    pc.app().publish_version(wp, section, draft.as_bytes()).unwrap();
}

fn seqs(change: &TracedChangeView) -> Vec<u32> {
    change.lead.drafts.iter().map(|draft| draft.seq).collect()
}

fn trace(pc: &Pc, wp: WorkpackId) -> ChangeTraceView {
    pc.app().change_trace(wp).unwrap()
}

fn passage(change: &TracedChangeView, draft: usize) -> &str {
    match &change.lead.drafts[draft].passage {
        LeadPassage::Closest { text } => text.as_str(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn uc_08_each_insertion_keeps_its_source_its_reason_and_what_the_lead_had_written() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let req_id = gate(&team.hse_lead, hse_section());
    team.set_clocks("2027-02-02T09:00:00Z");
    let first = "Safety\n6.1 Our ISO 45001 certificate is being renewed.";
    publish(&team.hse_lead, wp, hse_section(), first);
    team.hse_lead.app().update_requirement_status(wp, req_id, RequirementStatus::PartlyMet).unwrap();
    team.set_clocks("2027-02-02T10:00:00Z");
    let second = "6.1 The bidder holds an ISO 45001 certificate, issued by the registrar and valid until 2029.";
    publish(&team.hse_lead, wp, hse_section(), second);
    team.sync_all();

    let authority = team.authority.app();
    propose(&team.authority, wp, req_id, id(930));
    // The Authority reads what the lead wrote before the decision.
    let polish = authority.final_polish(wp).unwrap();
    let lead = &polish.suggestions[0].lead;
    assert_eq!(lead.drafts.iter().map(|d| d.seq).collect::<Vec<_>>(), [2, 1]);
    assert_eq!(lead.drafts[0].status, Some(RequirementStatus::PartlyMet), "a new draft leaves the claim as it was");

    assert_eq!(authority.decide_suggestion(wp, id(930), true, "  ").unwrap_err().code, ErrorCode::Invalid);
    assert!(trace(&team.authority, wp).changes.is_empty(), "nothing went in without a reason");
    team.set_clocks("2027-02-03T09:00:00Z");
    authority.decide_suggestion(wp, id(930), true, WHY).unwrap();
    team.set_clocks("2027-02-03T10:00:00Z");
    authority.take_back_suggestion(wp, id(930)).unwrap();
    team.set_clocks("2027-02-03T11:00:00Z");
    let polish = authority.decide_suggestion(wp, id(930), true, WHY).unwrap();
    assert_eq!(polish.suggestions[0].decided.as_ref().unwrap().reason, Some(text(WHY)));

    // The lead goes on writing and marks the clause. The trace keeps what counted at the decision.
    team.set_clocks("2027-02-03T12:00:00Z");
    publish(&team.hse_lead, wp, hse_section(), "6.1 A third text about ISO 45001.");
    team.hse_lead.app().update_requirement_status(wp, req_id, RequirementStatus::NotMet).unwrap();
    team.sync_all();

    let traced = trace(&team.authority, wp);
    let decisions: Vec<_> = traced
        .changes
        .iter()
        .map(|change| match &change.what {
            TracedWhat::TextDecided { decision, .. } => *decision,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(decisions, ["accepted", "taken_back", "accepted"], "the newest first, and nothing is dropped");
    let [newest, ..] = traced.changes.as_slice() else { panic!("three changes") };
    let TracedWhat::TextDecided { text: inserted, sources: Some(sources), released_in, .. } = &newest.what else {
        panic!("{:?}", newest.what)
    };
    assert_eq!((inserted.as_str(), *released_in), (INSERTED, None));
    assert_eq!((sources[0].title.clone(), sources[0].page), (Some(text("iso-45001.txt")), Some(PageNo::MIN)));
    assert_eq!((newest.reason.as_ref().unwrap().as_str(), newest.clause_ref.as_deref()), (WHY, Some("6.1")));
    assert_eq!(seqs(newest), [2, 1]);
    assert_eq!(newest.lead.drafts[0].status, Some(RequirementStatus::PartlyMet));
    assert_eq!(passage(newest, 0), second);
    assert_eq!(passage(newest, 1), "6.1 Our ISO 45001 certificate is being renewed.");
    let audit = authority.export_audit_log_json().unwrap();
    assert_eq!(audit.matches("\"SuggestionAccepted\"").count(), 2);
}

#[test]
fn uc_10_the_release_tells_the_lead_and_the_bid_manager_what_went_in_and_why_and_the_client_nothing() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let req_id = gate(&team.hse_lead, hse_section());
    let draft = "6.1 The bidder holds an ISO 45001 certificate.";
    answer(&team.hse_lead, wp, hse_section(), draft, &[]);
    answer(&team.finance_lead, wp, finance_section(), "FINANCE-TEXT", &[]);
    team.sync_all();
    let authority = team.authority.app();
    propose(&team.authority, wp, req_id, id(930));
    authority.decide_suggestion(wp, id(930), true, WHY).unwrap();
    make_ready(&team, wp);
    authority.release_bid(wp).unwrap();
    team.sync_all();

    let client_reads = released_text(authority, wp);
    assert!(client_reads.contains(INSERTED) && !client_reads.contains(WHY), "{client_reads}");

    let release = team.hse_lead.app().my_section(wp, None).unwrap().release.unwrap();
    let Some([made]) = release.insertions.as_deref() else { panic!("{:?}", release.insertions) };
    assert_eq!((made.text.as_str(), made.reason.as_ref().unwrap().as_str()), (INSERTED, WHY));
    assert_eq!((made.decided_with, &release.left_out), (DecidedWith::Draft { seq: 1 }, &Vec::new()));
    // C-11: the owner of another section reads how many texts went in, and none of them.
    let elsewhere = team.finance_lead.app().my_section(wp, None).unwrap().release.unwrap();
    assert_eq!((elsewhere.change_count, elsewhere.insertions), (1, Some(Vec::new())));

    let text_change = |traced: &ChangeTraceView| {
        traced.changes.iter().find(|c| matches!(c.what, TracedWhat::TextDecided { .. })).cloned().unwrap()
    };
    let own = text_change(&trace(&team.authority, wp));
    let TracedWhat::TextDecided { released_in: Some(1), sources: Some(_), .. } = own.what else { panic!("{own:?}") };
    let seen = text_change(&trace(&team.bid_manager, wp));
    let TracedWhat::TextDecided { released_in: Some(1), sources: None, .. } = seen.what else { panic!("{seen:?}") };
    assert_eq!((seen.reason.as_ref().unwrap().as_str(), seen.lead.drafts[0].seq), (WHY, 1));
    assert_eq!(passage(&seen, 0), draft, "the Bid Manager reads every draft, so the trace quotes it here too");
    assert_eq!(team.hse_lead.app().change_trace(wp).unwrap_err().code, ErrorCode::NotAllowed);

    // The next round goes without the text. The people who read it in the first one are told.
    team.hse_lead.app().review_release(wp, hse_section(), release.approval_id, false).unwrap();
    team.sync_all();
    authority.take_back_suggestion(wp, id(930)).unwrap();
    authority.release_bid(wp).unwrap();
    team.sync_all();
    let release = team.hse_lead.app().my_section(wp, None).unwrap().release.unwrap();
    assert_eq!(release.insertions, Some(Vec::new()));
    assert_eq!(release.left_out.iter().map(|gone| gone.text.as_str()).collect::<Vec<_>>(), [INSERTED]);
    assert_eq!(decisions(&team.bid_manager, wp), [("left_out", Some(2)), ("accepted", Some(1))]);
    assert_eq!(decisions(&team.authority, wp), [("taken_back", None), ("accepted", Some(1))]);
}

/// The clock of a PC can stand still, or be set back.
#[test]
fn uc_10_a_release_holds_one_of_two_decisions_that_were_made_at_the_same_time() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let req_id = gate(&team.hse_lead, hse_section());
    team.sync_all();
    let authority = team.authority.app();
    propose(&team.authority, wp, req_id, id(930));
    authority.decide_suggestion(wp, id(930), true, "First reason").unwrap();
    authority.take_back_suggestion(wp, id(930)).unwrap();
    authority.decide_suggestion(wp, id(930), true, WHY).unwrap();
    make_ready(&team, wp);
    authority.release_bid(wp).unwrap();
    team.sync_all();
    let taken_back = ("taken_back", None);
    assert_eq!(decisions(&team.authority, wp), [("accepted", Some(1)), taken_back, ("accepted", None)]);
    assert_eq!(decisions(&team.bid_manager, wp), [("accepted", Some(1))]);
}

/// The Authority released the first round on another PC, whose clock ran ahead of the one here.
#[test]
fn uc_10_a_decision_here_never_shares_its_time_with_one_that_another_pc_released() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let req_id = gate(&team.hse_lead, hse_section());
    team.sync_all();
    let authority = team.authority.app();
    make_ready(&team, wp);
    let now = "2027-02-10T09:00:00Z";
    team.set_clocks(now);
    let there = Insertion {
        req_id,
        text: text("Accepted on another PC."),
        origin: Origin::OwnRecord,
        reason: Some(text("First reason")),
        accepted_at: ts(now),
        lead: None,
    };
    let release = ApprovalReleased {
        approval_id: id(940),
        round: 1,
        change_count: 1,
        acknowledged_gaps: BTreeSet::new(),
        outputs: Vec::new(),
        insertions: vec![there],
    };
    authority.execute(wp, EventBody::ImportedForPolish(ImportedForPolish { round: 1 })).unwrap();
    authority.execute(wp, EventBody::ApprovalReleased(release)).unwrap();
    team.sync_all();
    team.hse_lead.app().review_release(wp, hse_section(), id(940), false).unwrap();
    team.sync_all();
    propose(&team.authority, wp, req_id, id(930));
    authority.decide_suggestion(wp, id(930), true, WHY).unwrap();
    assert_eq!(decisions(&team.authority, wp), [("accepted", None), ("accepted", Some(1))]);
}

/// The sync of the window takes in an addendum after the round has begun and before the release is written.
#[test]
fn uc_10_a_release_holds_no_text_for_a_clause_that_an_addendum_withdrew_meanwhile() {
    let mut team = Team::enrolled();
    let wp = open_tender(&team);
    let clauses = requirements_of(&team.hse_lead, hse_section());
    let req_id = clauses.iter().find(|req| !req.is_gate()).unwrap().req_id;
    team.sync_all();
    propose(&team.authority, wp, req_id, id(930));
    team.authority.app().decide_suggestion(wp, id(930), true, WHY).unwrap();
    make_ready(&team, wp);
    team.sync_all();
    team.authority.app = None;
    let clock = NextTime::at("2027-02-10T09:00:00Z");
    let authority = started_with(&team.authority, &clock);
    authority.sync().unwrap();
    let bid_manager = team.bid_manager.app_arc();
    let withdraw = Box::new(move || {
        let addendum = DocumentAdded {
            doc_id: id(71),
            file_name: text("Addendum 1.pdf"),
            sha256: sha(71),
            pages: Some(1),
            kind: DocKind::Addendum { addendum_no: 1 },
            readability: ReadabilityReport::default(),
        };
        bid_manager.execute(wp, EventBody::DocumentAdded(addendum)).unwrap();
        let superseded = vec![Superseded { req_id, by: Supersession::Withdrawn }];
        let gone = RequirementsExtracted { doc_id: id(71), requirements: Vec::new(), superseded };
        bid_manager.execute(wp, EventBody::RequirementsExtracted(gone)).unwrap();
        bid_manager.sync().unwrap();
    });
    once_the_round_began(&clock, &authority, wp, withdraw);

    assert_eq!(authority.release_bid(wp).unwrap_err().code, ErrorCode::Refused);
    let polish = authority.final_polish(wp).unwrap();
    assert_eq!((polish.tender_status, polish.ready), (TenderStatus::WithAuthority, true));
    assert_eq!(authority.release_bid(wp).unwrap().tender_status, TenderStatus::Approved);
    authority.sync().unwrap();
    team.hse_lead.app().sync().unwrap();
    assert_eq!(release_of(&team.hse_lead, wp).insertions, Some(Vec::new()));
}

/// The Authority enters a client in the window while the bid is put together.
#[test]
fn fr_16_a_release_holds_no_text_that_names_a_client_who_was_entered_meanwhile() {
    let mut team = Team::enrolled();
    let wp = open_tender(&team);
    let clauses = requirements_of(&team.hse_lead, hse_section());
    let req_id = clauses.iter().find(|req| !req.is_gate()).unwrap().req_id;
    team.sync_all();
    propose_text(&team.authority, wp, req_id, id(930), "Okpai Power uses certificate HS-4471.");
    team.authority.app().decide_suggestion(wp, id(930), true, WHY).unwrap();
    make_ready(&team, wp);
    team.sync_all();
    team.authority.app = None;
    let clock = NextTime::at("2027-02-10T09:00:00Z");
    let authority = started_with(&team.authority, &clock);
    let window = authority.clone();
    let enter =
        Box::new(move || drop(window.set_organisation_names_view(Vec::new(), vec!["Okpai Power".into()]).unwrap()));
    once_the_round_began(&clock, &authority, wp, enter);

    assert_eq!(authority.release_bid(wp).unwrap_err().code, ErrorCode::HeldBack);
    authority.take_back_suggestion(wp, id(930)).unwrap();
    authority.decide_suggestion(wp, id(930), false, "").unwrap();
    assert_eq!(authority.release_bid(wp).unwrap().tender_status, TenderStatus::Approved);
    authority.sync().unwrap();
    team.hse_lead.app().sync().unwrap();
    assert_eq!(release_of(&team.hse_lead, wp).insertions, Some(Vec::new()));
}

/// A lead reads what became of the texts that they were asked about, wherever the clause stands by then.
#[test]
fn c_11_a_text_that_is_left_out_is_told_to_the_lead_who_had_it_in_the_release_before() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let clauses = requirements_of(&team.hse_lead, hse_section());
    let req_id = clauses.iter().find(|req| !req.is_gate()).unwrap().req_id;
    team.sync_all();
    let authority = team.authority.app();
    propose(&team.authority, wp, req_id, id(930));
    authority.decide_suggestion(wp, id(930), true, WHY).unwrap();
    make_ready(&team, wp);
    authority.release_bid(wp).unwrap();
    team.sync_all();
    let texts = |pc: &Pc| {
        let release = release_of(pc, wp);
        (release.insertions.unwrap().len(), release.left_out.len())
    };
    assert_eq!((texts(&team.hse_lead), texts(&team.finance_lead)), ((1, 0), (0, 0)));

    let released = release_of(&team.hse_lead, wp);
    team.hse_lead.app().review_release(wp, hse_section(), released.approval_id, false).unwrap();
    team.sync_all();
    authority.move_requirement(wp, req_id, finance_section()).unwrap();
    team.sync_all();
    assert_eq!((texts(&team.hse_lead), texts(&team.finance_lead)), ((1, 0), (0, 0)), "that release is as it was");
    authority.take_back_suggestion(wp, id(930)).unwrap();
    make_ready(&team, wp);
    authority.release_bid(wp).unwrap();
    team.sync_all();
    assert_eq!((texts(&team.hse_lead), texts(&team.finance_lead)), ((0, 1), (0, 0)));
}

/// Does something the first time that somebody asks for the time after the round of a release has begun, and syncs.
fn once_the_round_began(clock: &Arc<NextTime>, app: &Arc<App>, wp: WorkpackId, does: Box<dyn FnOnce() + Send>) {
    let (again, window) = (clock.clone(), app.clone());
    clock.then(move || {
        if window.final_polish(wp).unwrap().tender_status != TenderStatus::WithAuthority {
            return once_the_round_began(&again, &window, wp, does);
        }
        does();
        window.sync().unwrap();
    });
}

fn release_of(pc: &Pc, wp: WorkpackId) -> OwnReleaseView {
    pc.app().my_section(wp, None).unwrap().release.unwrap()
}

/// An older build of the app wrote down only how many texts a release holds.
#[test]
fn uc_10_a_release_that_does_not_list_its_texts_says_so_and_claims_nothing_about_them() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let req_id = gate(&team.hse_lead, hse_section());
    team.sync_all();
    let authority = team.authority.app();
    propose(&team.authority, wp, req_id, id(930));
    authority.decide_suggestion(wp, id(930), true, WHY).unwrap();
    make_ready(&team, wp);
    authority.release_bid(wp).unwrap();
    team.sync_all();
    let lead = team.hse_lead.app();
    let first = lead.my_section(wp, None).unwrap().release.unwrap();
    lead.review_release(wp, hse_section(), first.approval_id, false).unwrap();
    team.sync_all();
    let second = ApprovalReleased {
        approval_id: id(940),
        round: 2,
        change_count: 1,
        acknowledged_gaps: BTreeSet::new(),
        outputs: Vec::new(),
        insertions: Vec::new(),
    };
    authority.execute(wp, EventBody::ImportedForPolish(ImportedForPolish { round: 2 })).unwrap();
    authority.execute(wp, EventBody::ApprovalReleased(second)).unwrap();
    team.sync_all();
    let release = lead.my_section(wp, None).unwrap().release.unwrap();
    assert_eq!((release.round, release.change_count, release.insertions), (2, 1, None));
    assert_eq!(release.left_out, []);
    assert_eq!(decisions(&team.bid_manager, wp), [("accepted", Some(1))]);
}

/// What happened to the texts, the newest first, and the release that says so.
fn decisions(pc: &Pc, wp: WorkpackId) -> Vec<(&'static str, Option<u32>)> {
    let of = |change: &TracedChangeView| match change.what {
        TracedWhat::TextDecided { decision, released_in, .. } => Some((decision, released_in)),
        _ => None,
    };
    trace(pc, wp).changes.iter().filter_map(of).collect()
}

#[test]
fn uc_08_a_text_is_left_out_only_when_no_wording_of_its_clause_holds_it() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let authority = team.authority.app();
    let clause = |text: &str, replaces: Option<DocId>| {
        let doc = authority.ingest_document_text_view(wp, "ITT_Additional.md", replaces, text).unwrap().doc_id;
        let desk = authority.authority_desk(wp).unwrap();
        (doc, desk.requirements.iter().find(|r| r.doc_id == doc && r.is_live()).unwrap().req_id)
    };
    // To give another reason, a decision has to be taken back and made again.
    let accept = |req_id: ReqId, n: u64| {
        propose(&team.authority, wp, req_id, id(n));
        authority.decide_suggestion(wp, id(n), true, "First reason").unwrap();
        authority.take_back_suggestion(wp, id(n)).unwrap();
        authority.decide_suggestion(wp, id(n), true, WHY).unwrap();
    };
    let release = || {
        make_ready(&team, wp);
        authority.release_bid(wp).unwrap();
        team.sync_all();
    };
    let lead = team.hse_lead.app();
    let left_out = || lead.my_section(wp, None).unwrap().release.unwrap().left_out.len();
    let send_back = || {
        let released = lead.my_section(wp, None).unwrap().release.unwrap();
        lead.review_release(wp, hse_section(), released.approval_id, false).unwrap();
        team.sync_all();
    };

    let (doc, first) = clause("4.1 The contractor shall submit a valid ISO 45001 certificate.", None);
    accept(first, 930);
    release();
    send_back();
    let amended = "Clause 4.1 is amended to read: The contractor shall submit a valid ISO 45001:2018 certificate.";
    let (doc, second) = clause(amended, Some(doc));
    accept(second, 931);
    release();
    let is_left_out = |pc: &Pc| decisions(pc, wp).into_iter().find(|(decision, _)| *decision == "left_out");
    assert_eq!((left_out(), is_left_out(&team.bid_manager), is_left_out(&team.authority)), (0, None, None));

    send_back();
    clause(&amended.replace("2018", "2024"), Some(doc));
    release();
    let gone = Some(("left_out", Some(3)));
    assert_eq!((left_out(), is_left_out(&team.bid_manager), is_left_out(&team.authority)), (1, gone, gone));
}

#[test]
fn uc_08_a_draft_that_was_not_here_at_the_decision_is_not_said_to_have_counted() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let req_id = gate(&team.hse_lead, hse_section());
    team.set_clocks("2027-02-02T09:00:00Z");
    publish(&team.hse_lead, wp, hse_section(), "6.1 Our ISO 45001 certificate is being renewed.");
    team.sync_all();
    // The lead writes on without a network, before the Authority decides.
    team.set_clocks("2027-02-03T09:00:00Z");
    publish(&team.hse_lead, wp, hse_section(), "6.1 We hold the ISO 45001 certificate since Monday.");
    team.set_clocks("2027-02-03T10:00:00Z");
    propose(&team.authority, wp, req_id, id(930));
    team.authority.app().decide_suggestion(wp, id(930), true, WHY).unwrap();
    team.sync_all();

    let [decided] = trace(&team.authority, wp).changes.try_into().unwrap();
    assert_eq!(seqs(&decided), [1], "the second draft is older than the decision, and nobody here had it");
    assert_eq!(seqs_now(&team.authority, wp), [2, 1]);
}

#[test]
fn c_10_a_change_by_hand_stands_beside_the_draft_and_the_claim_that_its_author_had_here() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let clauses: Vec<_> = requirements_of(&team.hse_lead, hse_section()).iter().map(|req| req.req_id).collect();
    let [first, second, ..] = clauses[..] else { panic!("two clauses for HSE") };
    let (lead, bid_manager) = (team.hse_lead.app(), team.bid_manager.app());
    let claim = |status| {
        for clause in [first, second] {
            lead.update_requirement_status(wp, clause, status).unwrap();
        }
    };
    team.set_clocks("2027-02-02T09:00:00Z");
    publish(&team.hse_lead, wp, hse_section(), "6.1 Our ISO 45001 certificate is being renewed.");
    claim(RequirementStatus::PartlyMet);
    team.sync_all();
    // The lead goes on, and the Bid Manager has no network when the change is made.
    team.set_clocks("2027-02-03T09:00:00Z");
    claim(RequirementStatus::NotMet);
    lead.sync().unwrap();
    team.set_clocks("2027-02-03T10:00:00Z");
    bid_manager.rule_on_gate(wp, first, true, text("Clause 4 says so")).unwrap();
    team.sync_all();
    team.set_clocks("2027-02-04T09:00:00Z");
    publish(&team.hse_lead, wp, hse_section(), "6.1 We hold the ISO 45001 certificate since Monday.");
    lead.sync().unwrap();
    team.set_clocks("2027-02-04T10:00:00Z");
    bid_manager.rule_on_gate(wp, second, true, text("The buyer confirmed it")).unwrap();
    team.sync_all();
    team.set_clocks("2027-02-05T09:00:00Z");
    bid_manager.move_requirement(wp, second, finance_section()).unwrap();
    team.sync_all();

    for pc in [&team.authority, &team.bid_manager] {
        let had: Vec<_> =
            trace(pc, wp).changes.iter().map(|made| (seqs(made), made.lead.drafts[0].status.unwrap())).collect();
        let (not_met, partly) = (RequirementStatus::NotMet, RequirementStatus::PartlyMet);
        assert_eq!(had, [(vec![2], not_met), (vec![1], not_met), (vec![1], partly)], "the newest first");
    }
}

/// The drafts beside the suggestion on the Final Polish screen.
fn seqs_now(pc: &Pc, wp: WorkpackId) -> Vec<u32> {
    let polish = pc.app().final_polish(wp).unwrap();
    polish.suggestions[0].lead.drafts.iter().map(|draft| draft.seq).collect()
}

#[test]
fn c_10_a_clause_that_moves_keeps_what_its_first_lead_had_claimed_in_the_trace() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let req_id = gate(&team.hse_lead, hse_section());
    let bid_manager = team.bid_manager.app();
    bid_manager.move_requirement(wp, req_id, finance_section()).unwrap();
    bid_manager.move_requirement(wp, req_id, hse_section()).unwrap();
    assert!(trace(&team.bid_manager, wp).changes.is_empty(), "nobody had written yet");
    team.sync_all();
    publish(&team.hse_lead, wp, hse_section(), "6.1 Our ISO 45001 certificate is being renewed.");
    team.hse_lead.app().update_requirement_status(wp, req_id, RequirementStatus::PartlyMet).unwrap();
    team.sync_all();
    bid_manager.move_requirement(wp, req_id, finance_section()).unwrap();
    team.sync_all();

    let [moved] = trace(&team.authority, wp).changes.try_into().unwrap();
    assert_eq!(moved.what, TracedWhat::Moved { to: Department::Finance, dropped: RequirementStatus::PartlyMet });
    assert_eq!((moved.department, moved.reason), (Department::Hse, None));
    assert_eq!(moved.lead.drafts[0].status, Some(RequirementStatus::PartlyMet));
}

#[test]
fn c_10_a_status_a_gate_and_a_waiver_set_by_hand_stand_in_the_trace_beside_what_the_lead_claimed() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let req_id = gate(&team.hse_lead, hse_section());
    team.set_clocks("2027-02-02T09:00:00Z");
    answer(&team.hse_lead, wp, hse_section(), "Nothing about it yet.", &[]);
    team.sync_all();
    team.set_clocks("2027-02-03T09:00:00Z");
    let app = team.authority.app();
    app.override_requirement_view(wp, req_id, RequirementStatus::Met, text("The registrar confirmed it")).unwrap();
    team.set_clocks("2027-02-03T10:00:00Z");
    app.rule_on_gate(wp, req_id, false, text("The client dropped it")).unwrap();
    team.sync_all();

    for pc in [&team.authority, &team.bid_manager] {
        let traced = trace(pc, wp);
        let [gate, status] = traced.changes.as_slice() else { panic!("{:?}", traced.changes) };
        assert_eq!(gate.what, TracedWhat::GateSet { was_gate: true, is_gate: false });
        let TracedWhat::StatusSet { to: RequirementStatus::Met, .. } = status.what else { panic!("{status:?}") };
        assert_eq!(status.reason.as_ref().unwrap().as_str(), "The registrar confirmed it");
        assert_eq!(status.lead.drafts.len(), 1);
    }
    assert_eq!(trace(&team.authority, wp).changes[0].lead.drafts[0].passage, LeadPassage::NoneClose);
}

fn find_python3() -> Option<std::path::PathBuf> {
    let venv = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(if cfg!(windows) {
        "../../../worker/.venv/Scripts/python.exe"
    } else {
        "../../../worker/.venv/bin/python"
    });
    if venv.is_file() {
        return Some(venv);
    }
    for bin in ["python3", "python"] {
        if std::process::Command::new(bin)
            .args(["-c", "import sys; assert sys.version_info[0] == 3"])
            .output()
            .is_ok_and(|out| out.status.success())
        {
            return Some(std::path::PathBuf::from(bin));
        }
    }
    None
}

fn configure_worker(pc: &mut Pc, python: &std::path::Path, script: &std::path::Path) {
    let settings = serde_json::json!({
        "workpack_dir": pc.config().workpack_dir,
        "worker_program": python,
        "worker_args": [script],
    });
    std::fs::write(pc.data_dir.join("settings.json"), settings.to_string()).unwrap();
    pc.restart();
}

fn assert_staging_empty(data_dir: &std::path::Path) {
    let staging = data_dir.join("draft-staging");
    if staging.exists() {
        let entries: Vec<_> = std::fs::read_dir(&staging).unwrap().collect::<Result<_, _>>().unwrap();
        assert!(entries.is_empty(), "draft-staging must be empty after extraction, found {entries:?}");
    }
}

fn install_pdf_stub(team: &mut Pc, root: &std::path::Path, python: &std::path::Path) -> std::path::PathBuf {
    let stub = root.join("parse_pdf_stub.py");
    let marker = root.join("pdf_parsed.marker");
    std::fs::write(
        &stub,
        format!(
            r#"import hashlib, json, sys
for line in sys.stdin:
    req = json.loads(line)
    rid = req["id"]
    if req["method"] == "parse":
        path = req["params"]["path"]
        data = open(path, "rb").read()
        if data.startswith(b"%PDF"):
            assert path.endswith(".pdf"), path
            if b"CORRUPT" in data:
                sys.stdout.write(json.dumps({{"jsonrpc": "2.0", "id": rid, "error": {{"code": -32001, "message": "unreadable"}}}}) + "\n")
            else:
                open({:?}, "w").write("ok")
                res = {{
                    "sha256": hashlib.sha256(data).hexdigest(),
                    "margins": "",
                    "pages": [{{
                        "number": 1,
                        "text": "6.1 Certificates\nISO 45001 certificate renewed in June.",
                        "heading_path": [],
                        "ocr_used": False,
                        "ocr_confidence": None,
                        "page_kind": "native",
                        "blocks": []
                    }}],
                    "ocr_provenance": None
                }}
                sys.stdout.write(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": res}}) + "\n")
        else:
            sys.stdout.write(json.dumps({{"jsonrpc": "2.0", "id": rid, "error": {{"code": -32001, "message": "unsupported_format"}}}}) + "\n")
    else:
        sys.stdout.write(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": {{}}}}) + "\n")
    sys.stdout.flush()
"#,
            marker.to_string_lossy()
        ),
    )
    .unwrap();
    configure_worker(team, python, &stub);
    marker
}

fn docx_with_lines(authority: &App, lines: &[&str]) -> Vec<u8> {
    use kotev_worker_client::{DocxParagraph, DocxRun};
    let paragraphs: Vec<_> = lines
        .iter()
        .map(|line| DocxParagraph { runs: vec![DocxRun { text: (*line).to_owned(), inserted: None }] })
        .collect();
    authority.worker_client().unwrap().build_docx(&paragraphs).unwrap().bytes
}

fn verify_pdf_draft_quoting(team: &mut Team, wp: WorkpackId, req_id: ReqId, python: &std::path::Path) {
    let marker = install_pdf_stub(&mut team.authority, team.root.path(), python);
    team.set_clocks("2027-02-03T09:00:00Z");
    team.hse_lead.app().publish_version(wp, hse_section(), b"%PDF-1.7\nstage4 valid pdf bytes").unwrap();
    team.sync_all();
    let pdf_polish = team.authority.app().final_polish(wp).unwrap();
    assert!(marker.exists(), "stub must have received a staged .pdf file");
    assert_eq!(pdf_polish.unread_drafts, [], "PDF draft should be read via worker");
    assert!(matches!(
        &pdf_polish.suggestions[0].lead.drafts[0].passage,
        LeadPassage::Closest { text } if text.as_str().contains("renewed in June")
    ));
    team.set_clocks("2027-02-03T10:00:00Z");
    team.authority.app().override_requirement_view(wp, req_id, RequirementStatus::Met, text(WHY)).unwrap();
    team.sync_all();
    assert!(passage(&trace(&team.authority, wp).changes[0], 0).contains("renewed in June"));
    assert_staging_empty(&team.authority.data_dir);
    assert_eq!(trace(&team.bid_manager, wp).changes[0].lead.drafts[0].passage, LeadPassage::File);

    team.set_clocks("2027-02-04T09:00:00Z");
    team.hse_lead.app().publish_version(wp, hse_section(), b"%PDF-1.7\nCORRUPT").unwrap();
    team.sync_all();
    assert_eq!(team.authority.app().final_polish(wp).unwrap().unread_drafts, [Department::Hse]);
    team.set_clocks("2027-02-04T10:00:00Z");
    team.authority.app().override_requirement_view(wp, req_id, RequirementStatus::PartlyMet, text(WHY)).unwrap();
    assert_eq!(trace(&team.authority, wp).changes[0].lead.drafts[0].passage, LeadPassage::File);
    assert_staging_empty(&team.authority.data_dir);
}

#[test]
fn uc_08_a_word_or_pdf_draft_is_quoted_via_the_worker_and_staged_files_are_removed() {
    let python = find_python3().unwrap();
    let worker_main = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../worker/main.py");
    let mut team = Team::enrolled();
    let wp = open_tender(&team);
    let req_id = gate(&team.hse_lead, hse_section());
    configure_worker(&mut team.authority, &python, &worker_main);

    let docx_bytes = docx_with_lines(
        team.authority.app(),
        &["6.1 Certificates", "Our registrar renewed our ISO 45001 certificate in May."],
    );
    team.set_clocks("2027-02-02T09:00:00Z");
    team.hse_lead.app().set_section_publishable(hse_section(), true).unwrap();
    team.hse_lead.app().publish_version(wp, hse_section(), &docx_bytes).unwrap();
    team.sync_all();

    propose(&team.authority, wp, req_id, id(940));
    let polish = team.authority.app().final_polish(wp).unwrap();
    assert_eq!(polish.unread_drafts, [], "DOCX draft should be read via worker");
    assert!(matches!(
        &polish.suggestions[0].lead.drafts[0].passage,
        LeadPassage::Closest { text } if text.as_str().contains("ISO 45001 certificate in May")
    ));
    assert_staging_empty(&team.authority.data_dir);

    team.set_clocks("2027-02-02T10:00:00Z");
    team.authority.app().decide_suggestion(wp, id(940), true, WHY).unwrap();
    assert!(passage(&trace(&team.authority, wp).changes[0], 0).contains("ISO 45001 certificate in May"));
    assert_staging_empty(&team.authority.data_dir);

    let unrelated_docx = docx_with_lines(team.authority.app(), &["Unrelated cafeteria schedule for Tuesday."]);
    team.set_clocks("2027-02-02T11:00:00Z");
    team.hse_lead.app().publish_version(wp, hse_section(), &unrelated_docx).unwrap();
    team.sync_all();
    assert_eq!(team.authority.app().final_polish(wp).unwrap().unread_drafts, []);
    propose(&team.authority, wp, req_id, id(941));
    team.set_clocks("2027-02-02T12:00:00Z");
    team.authority.app().decide_suggestion(wp, id(941), false, WHY).unwrap();
    assert_eq!(trace(&team.authority, wp).changes[0].lead.drafts[0].passage, LeadPassage::NoneClose);
    assert_staging_empty(&team.authority.data_dir);

    verify_pdf_draft_quoting(&mut team, wp, req_id, &python);

    team.authority.app().configure_app_lock("correct horse battery", 15).unwrap();
    team.authority.app().lock_app_now().unwrap();
    assert_staging_empty(&team.authority.data_dir);
    assert!(team.authority.app().unlock_app("correct horse battery").unwrap());
    team.authority
        .app()
        .record_outcome_and_archive(wp, kotev_store::TenderOutcome::NoBid, "No bid".into(), 100, 10)
        .unwrap();
    team.authority.app().request_early_shred(wp, &team.kit[0], &team.kit[1]).unwrap();
    assert_staging_empty(&team.authority.data_dir);
}

fn trail_files_for(workpack_dir: &std::path::Path, wp: WorkpackId) -> Vec<std::path::PathBuf> {
    let suffix = format!("-{wp}.json");
    std::fs::read_dir(workpack_dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("decision-trail-") && name.ends_with(&suffix))
        })
        .collect()
}

fn successor_pc(
    team: &mut Team,
    old_pc: &App,
    name: &str,
    seed: u64,
    wp: WorkpackId,
    old_directory: &[u8],
) -> (Pc, Vec<u8>, String) {
    let lost = old_pc.device_id();
    let next = Pc::new(team.root.path(), name, team.authority.key_id, Role::Authority, &team.workpack_dir, seed);
    next.set_clock(ts("2027-02-05T10:00:00Z"));
    for entry in &mut team.listed.devices {
        if entry.device.device_id == lost {
            entry.status = kotev_crypto::directory::DeviceStatus::Inactive;
        }
    }
    team.listed.devices.push(kotev_crypto::directory::DirectoryEntry {
        device: next.app().device_public().unwrap(),
        key_id: next.key_id,
        role: Role::Authority,
        status: kotev_crypto::directory::DeviceStatus::Active,
    });
    let signed = sign_next(next.app(), &mut team.listed);
    let code = next.app().fingerprint_code().unwrap();
    for pc in [&team.bid_manager, &team.hse_lead, &team.finance_lead] {
        pc.app().enrol(&signed, &code, kotev_crypto::enrolment::RePin::Confirmed).unwrap();
    }
    let old_code = old_pc.fingerprint_code().unwrap();
    next.app().sync().unwrap();
    let recovered = next.app().recover_keys(wp, old_directory, &old_code, &team.kit[0], &team.kit[2]).unwrap();
    assert!(recovered.epochs.starts_with(&[1]) && recovered.refused.is_empty(), "{recovered:?}");
    next.app().sync().unwrap();
    (next, signed, code)
}

fn seal_signed_trail(
    signer: &Pc,
    recipient: &kotev_crypto::DevicePublic,
    wp: WorkpackId,
    written_at: kotev_domain::time::UtcMillis,
    req_id: ReqId,
    suggestion_id: SuggestionId,
    body: &str,
) -> Vec<u8> {
    use kotev_crypto::content_key::ContentKeyId;
    use kotev_crypto::device::DeviceIdentity;
    use kotev_crypto::entropy::SeededEntropy;
    use kotev_crypto::object::seal_object_chunked;
    use kotev_crypto::team_objects::{DECISION_TRAIL_SIGNATURE, DecisionTrailFile, SealedRoute};
    use kotev_crypto::vault::KeyVault as _;
    use kotev_crypto::wrap::seal_bytes;
    use kotev_desktop::secrets::{SecretName, SecretStore as _};

    let id_bytes = signer.secrets.load(SecretName::DeviceIdentity).unwrap().unwrap();
    let identity = DeviceIdentity::from_keystore_bytes(signer.app().device_id(), id_bytes[16..80].try_into().unwrap());
    let key = signer.store().load(ContentKeyId { workpack_id: wp, epoch: 1 }).unwrap().unwrap();
    let entropy = SeededEntropy::new(77);
    let plain = serde_json::json!({
        "decisions": [{
            "from_device_id": signer.app().device_id(),
            "suggestion_id": suggestion_id,
            "step_index": 0,
            "req_id": req_id,
            "text": body,
            "origin": "own_record",
            "kind": "rejected",
            "at": written_at,
            "by": signer.key_id,
            "reason": "forged",
            "lead": null
        }]
    });
    let inner = seal_object_chunked(&serde_json::to_vec(&plain).unwrap(), &key, &entropy).unwrap().bytes;
    let route = SealedRoute {
        tender_id: wp,
        signer_device_id: signer.app().device_id(),
        sealed_for: recipient.device_id,
        written_at,
    };
    let sealed = seal_bytes(recipient, &route.decision_trail_purpose(), &inner, &entropy).unwrap();
    let signature = identity.sign(&route.framed(DECISION_TRAIL_SIGNATURE, sealed.as_bytes()));
    serde_json::to_vec(&DecisionTrailFile { route, sealed, signature }).unwrap()
}

fn assert_shred_cleans_decision_trail(team: &Team, wp: WorkpackId, pc_b: &Pc, pc_c: &Pc, saved_copy: &[u8]) {
    use kotev_desktop::secrets::{SecretName, SecretStore as _};

    pc_c.app().record_outcome_and_archive(wp, kotev_store::TenderOutcome::NoBid, "Closed".into(), 100, 10).unwrap();
    pc_c.app().request_early_shred(wp, &team.kit[0], &team.kit[1]).unwrap();
    assert_eq!(
        trail_files_for(&team.workpack_dir, wp),
        Vec::<std::path::PathBuf>::new(),
        "clear_shredded removes folder decision trail files immediately on shred"
    );
    let trail_file: kotev_crypto::team_objects::DecisionTrailFile = serde_json::from_slice(saved_copy).unwrap();
    let restored = team.workpack_dir.join(format!("decision-trail-{}-{wp}.json", trail_file.route.signer_device_id));
    std::fs::write(&restored, saved_copy).unwrap();
    let id_bytes = pc_b.secrets.load(SecretName::DeviceIdentity).unwrap().unwrap();
    let outer = kotev_crypto::wrap::open_bytes(
        &kotev_crypto::device::DeviceIdentity::from_keystore_bytes(
            pc_b.app().device_id(),
            id_bytes[16..80].try_into().unwrap(),
        ),
        &trail_file.route.decision_trail_purpose(),
        &trail_file.sealed,
    )
    .unwrap();
    let inner_id = kotev_crypto::names::version_id(&outer);
    assert!(
        kotev_crypto::object::open_object(&outer, wp, inner_id, &pc_c.store()).is_err(),
        "C-15: leftover trail copy is unreadable once C shreds tender key"
    );
    assert!(
        kotev_crypto::object::open_object(&outer, wp, inner_id, &team.bid_manager.store()).is_ok(),
        "still readable before bid manager shreds"
    );
    team.bid_manager.app().sync().unwrap();
    assert_eq!(
        trail_files_for(&team.workpack_dir, wp),
        Vec::<std::path::PathBuf>::new(),
        "bid manager shredding also deletes any restored decision trail file"
    );
    assert!(
        kotev_crypto::object::open_object(&outer, wp, inner_id, &team.bid_manager.store()).is_err(),
        "C-15: leftover trail copy is unreadable once bid manager shreds tender key"
    );
}

fn seed_authority_decisions(team: &Team, wp: WorkpackId) -> (ReqId, ReqId) {
    let req_released = gate(&team.hse_lead, hse_section());
    let req_fin = requirements_of(&team.finance_lead, finance_section())[0].req_id;
    let hse_other = requirements_of(&team.hse_lead, hse_section())
        .into_iter()
        .find(|req| req.req_id != req_released)
        .unwrap()
        .req_id;
    answer(&team.hse_lead, wp, hse_section(), "6.1 ISO 45001 draft", &[]);
    answer(&team.finance_lead, wp, finance_section(), "FINANCE-TEXT", &[]);
    team.sync_all();

    let old_a = team.authority.app();
    team.set_clocks("2027-02-02T09:00:00Z");
    propose(&team.authority, wp, req_released, id(930));
    old_a.decide_suggestion(wp, id(930), true, WHY).unwrap();
    make_ready(team, wp);
    old_a.release_bid(wp).unwrap();
    team.sync_all();
    let release = release_of(&team.hse_lead, wp);
    team.hse_lead.app().review_release(wp, hse_section(), release.approval_id, false).unwrap();
    team.sync_all();

    team.set_clocks("2027-02-03T09:00:00Z");
    propose_text(&team.authority, wp, hse_other, id(931), "Rejected draft text.");
    old_a.decide_suggestion(wp, id(931), false, "Outdated standard").unwrap();
    team.set_clocks("2027-02-03T10:00:00Z");
    propose_text(&team.authority, wp, hse_other, id(932), "Taken-back draft text.");
    old_a.decide_suggestion(wp, id(932), true, "Temporary accept").unwrap();
    team.set_clocks("2027-02-03T11:00:00Z");
    old_a.take_back_suggestion(wp, id(932)).unwrap();
    team.set_clocks("2027-02-03T12:00:00Z");
    propose_text(&team.authority, wp, req_fin, id(933), "Unreleased accepted text.");
    old_a.decide_suggestion(wp, id(933), true, "Waiting for round 2").unwrap();
    (req_fin, hse_other)
}

type DecidedRow = (&'static str, String, bool, Option<u32>, Option<String>);

fn decided_rows(pc: &Pc, wp: WorkpackId) -> Vec<DecidedRow> {
    use kotev_domain::tender::NonEmptyText;

    trace(pc, wp)
        .changes
        .into_iter()
        .filter_map(|c| match c.what {
            TracedWhat::TextDecided { decision, text, sources, released_in, .. } => Some((
                decision,
                text.as_str().to_owned(),
                sources.is_none(),
                released_in,
                c.reason.as_ref().map(NonEmptyText::as_str).map(str::to_owned),
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn g_38_handing_over_the_authority_role_moves_rejected_taken_back_and_unreleased_decisions_to_the_new_pc() {
    let mut team = Team::enrolled();
    let wp = open_tender(&team);
    let (req_fin, hse_other) = seed_authority_decisions(&team, wp);
    let old_dir = team.directory.clone();
    let old_a = team.authority.app_arc();
    let (pc_b, signed_b, code_b) = successor_pc(&mut team, &old_a, "authority-b", 5, wp, &old_dir);
    let bm_forged = seal_signed_trail(
        &team.bid_manager,
        &pc_b.app().device_public().unwrap(),
        wp,
        ts("2027-02-03T13:00:00Z"),
        req_fin,
        id(990),
        "Forged Bid Manager trail.",
    );
    let forged = team.workpack_dir.join(format!("decision-trail-{}-{wp}.json", team.bid_manager.app().device_id()));
    std::fs::write(&forged, bm_forged).unwrap();
    old_a.hand_over_view(wp, &signed_b, &code_b).unwrap();
    let files_after_a = trail_files_for(&team.workpack_dir, wp);
    assert!(files_after_a.iter().any(|p| p.to_string_lossy().contains(&old_a.device_id().to_string())));
    pc_b.app().sync().unwrap();
    team.bid_manager.app().sync().unwrap();

    let row = |d: &'static str, t: &str, rel: Option<u32>, r: Option<&str>| {
        (d, t.to_owned(), true, rel, r.map(str::to_owned))
    };
    assert_eq!(
        decided_rows(&pc_b, wp),
        [
            row("accepted", "Unreleased accepted text.", None, Some("Waiting for round 2")),
            row("taken_back", "Taken-back draft text.", None, None),
            row("accepted", "Taken-back draft text.", None, Some("Temporary accept")),
            row("rejected", "Rejected draft text.", None, Some("Outdated standard")),
            row("accepted", INSERTED, Some(1), Some(WHY)),
        ]
    );
    assert_eq!(pc_b.app().final_polish(wp).unwrap().suggestions, []);
    assert_eq!(decided_rows(&team.bid_manager, wp).into_iter().map(|r| r.1).collect::<Vec<_>>(), [INSERTED]);

    let extra_from_a = seal_signed_trail(
        &team.authority,
        &pc_b.app().device_public().unwrap(),
        wp,
        ts("2027-02-03T14:00:00Z"),
        req_fin,
        id(992),
        "Extra trail from A without second handover.",
    );
    let old_a_trail_path =
        files_after_a.iter().find(|p| p.to_string_lossy().contains(&old_a.device_id().to_string())).unwrap().clone();
    let saved_copy = std::fs::read(&old_a_trail_path).unwrap();
    std::fs::write(&old_a_trail_path, extra_from_a).unwrap();
    pc_b.app().sync().unwrap();
    assert!(!decided_rows(&pc_b, wp).iter().any(|(_, t, ..)| t == "Extra trail from A without second handover."));

    pc_b.set_clock(ts("2027-02-03T08:59:00Z"));
    propose_text(&pc_b, wp, hse_other, id(935), "After rollback on B.");
    pc_b.app().decide_suggestion(wp, id(935), false, "After rollback").unwrap();
    let rollback_at = trace(&pc_b, wp)
        .changes
        .into_iter()
        .find(|c| matches!(&c.what, TracedWhat::TextDecided { text, .. } if text.as_str() == "After rollback on B."))
        .unwrap()
        .at;
    assert_eq!(rollback_at.get(), ts("2027-02-03T11:00:00Z").get() + 1);

    team.set_clocks("2027-02-04T09:00:00Z");
    propose_text(&pc_b, wp, req_fin, id(934), "Rejected on B text.");
    pc_b.app().decide_suggestion(wp, id(934), false, "Refused by successor B").unwrap();
    let (pc_c, signed_c, code_c) = successor_pc(&mut team, pc_b.app(), "authority-c", 6, wp, &signed_b);
    let no_spine_a_to_c = seal_signed_trail(
        &team.authority,
        &pc_c.app().device_public().unwrap(),
        wp,
        ts("2027-02-04T10:00:00Z"),
        req_fin,
        id(991),
        "Old A trail without spine handover to C.",
    );
    let forged_a_path = team.workpack_dir.join(format!("decision-trail-{}-{wp}.json", old_a.device_id()));
    std::fs::write(&forged_a_path, no_spine_a_to_c).unwrap();
    pc_b.app().hand_over_view(wp, &signed_c, &code_c).unwrap();
    pc_c.app().sync().unwrap();
    let c_texts: Vec<_> = decided_rows(&pc_c, wp).into_iter().map(|(d, t, ..)| (d, t)).collect();
    for (decision, body) in [
        ("rejected", "Rejected on B text."),
        ("rejected", "After rollback on B."),
        ("rejected", "Rejected draft text."),
        ("taken_back", "Taken-back draft text."),
        ("accepted", "Unreleased accepted text."),
    ] {
        assert!(c_texts.contains(&(decision, body.to_owned())), "missing ({decision}, {body}): {c_texts:?}");
    }
    assert!(!c_texts.iter().any(|(_, t)| t == "Old A trail without spine handover to C."));
    assert!(!c_texts.iter().any(|(_, t)| t == "Forged Bid Manager trail."));
    assert_eq!(c_texts.iter().filter(|(d, t)| *d == "accepted" && t == INSERTED).count(), 1);
    assert_shred_cleans_decision_trail(&team, wp, &pc_b, &pc_c, &saved_copy);
}
