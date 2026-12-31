//! Final Polish asks the local model for a suggestion from the Authority's own files, and the Authority can take
//! a decision back until the release (UC-08, FR-34, C-09, C-10, ADR-0070).
//!
//! The model is a scripted server on 127.0.0.1. `the_real_model_…` runs the pinned one, by hand.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a panic in a test is a failed assertion")]

mod common;

use std::collections::BTreeSet;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use common::{
    Pc, Team, answer, finance_section, gate, hse_section, index_files, make_ready, offer, open_tender, released_text,
    requirements_of, sign_next,
};
use kotev_crypto::DeviceIdentity;
use kotev_crypto::directory::{DeviceStatus, DirectoryEntry};
use kotev_crypto::entropy::SeededEntropy;
use kotev_desktop::polish_drafts::{DraftFinding, DraftOutcome};
use kotev_desktop::reuse::Warnings;
use kotev_desktop::views::HeritageHitView;
use kotev_desktop::{App, ErrorCode};
use kotev_domain::event::{DocumentAdded, EventBody, TenderCreated};
use kotev_domain::ids::{DocId, ReqId, WorkpackId};
use kotev_domain::org::{Department, Role};
use kotev_domain::tender::{Counting, DocKind, Importance, ReadabilityReport, Sha256Hex, TenderStatus};
use kotev_testkit::fixtures::{id, text};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

const CERTIFICATE: &str = "Certificate of registration HS-4471. ISO 45001 occupational health and safety. Issued by Bureau Veritas on \
     4 August 2026, valid until 3 August 2029.";
const ANSWER: &str = "We hold ISO 45001 certificate HS-4471, issued by Bureau Veritas on 4 August 2026.";
const SESSION_KEY: &str = "session-key-7f3a9c1e5b";

fn loopback_is_up() -> bool {
    TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr().and_then(TcpStream::connect)).is_ok()
}

/// A model that writes what `reply` returns for each request, and keeps what it was asked.
struct ScriptedModel {
    url: String,
    asked: Arc<Mutex<Vec<String>>>,
}

impl ScriptedModel {
    fn start(reply: impl Fn() -> String + Send + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&asked);
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                log.lock().unwrap().push(user_message(&stream));
                let body = json!({
                    "choices": [{ "index": 0, "message": { "role": "assistant", "content": reply() }, "finish_reason": "stop" }],
                    "usage": { "prompt_tokens": 10, "completion_tokens": 5 },
                })
                .to_string();
                let head = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all(head.as_bytes()).unwrap();
                stream.write_all(body.as_bytes()).unwrap();
            }
        });
        Self { url, asked }
    }

    fn says(text: &str, sources: &[&str]) -> Self {
        let reply = json!({ "answered": true, "text": text, "sources": sources }).to_string();
        Self::start(move || reply.clone())
    }

    fn runs_on(self, pc: &Pc) -> Self {
        pc.app().attach_mode_a(Some(self.url.clone()), None, None, SESSION_KEY.to_owned());
        self
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

/// The document text of one request: what the requirement says and the passages.
fn user_message(stream: &TcpStream) -> String {
    let mut reader = BufReader::new(stream);
    let mut length = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if line.trim().is_empty() {
            break;
        }
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    let body: Value = serde_json::from_slice(&body).unwrap();
    let messages = body["messages"].as_array().unwrap();
    messages.iter().find(|m| m["role"] == "user").unwrap()["content"].as_str().unwrap().to_owned()
}

/// Allows the file of a passage with the warnings that the search shows.
fn allow(app: &App, hit: &HeritageHitView) {
    let shown = Warnings { flags: hit.flags.clone(), clients: hit.other_clients.clone() };
    app.allow_reuse(hit.content_hash.clone(), Some(&shown)).unwrap();
}

/// Indexes a folder with these files on the Authority's PC.
fn own_files(team: &Team, files: &[(&str, &str)]) {
    index_files(&team.authority, &team.root.path().join("our-files"), files);
}

/// An open tender and its ISO 45001 requirement, with the certificate in the Authority's files.
fn tender_with_the_certificate(team: &Team) -> (WorkpackId, ReqId) {
    let wp = open_tender(team);
    own_files(team, &[("iso-45001.txt", CERTIFICATE)]);
    (wp, gate(&team.hse_lead, hse_section()))
}

fn gap(outcome: DraftOutcome) -> (&'static str, Vec<DraftFinding>) {
    match outcome {
        DraftOutcome::Gap { reason, findings } => (reason, findings),
        DraftOutcome::Suggested { .. } => panic!("expected a gap"),
    }
}

fn refused(app: &App, wp: WorkpackId, req_id: ReqId) -> ErrorCode {
    app.draft_suggestion(wp, req_id).unwrap_err().code
}

#[test]
fn uc_08_the_authority_gets_a_suggestion_from_an_own_file_takes_a_decision_back_and_releases_the_text() {
    if !loopback_is_up() {
        return;
    }
    let team = Team::enrolled();
    let (wp, req_id) = tender_with_the_certificate(&team);
    answer(&team.hse_lead, wp, hse_section(), "HSE-TEXT", &[]);
    answer(&team.finance_lead, wp, finance_section(), "FINANCE-TEXT", &[]);
    team.sync_all();
    let model = ScriptedModel::says(ANSWER, &["S1"]).runs_on(&team.authority);
    let authority = team.authority.app();
    assert!(authority.final_polish(wp).unwrap().local_ai);

    let drafted = authority.draft_suggestion(wp, req_id).unwrap();
    let DraftOutcome::Suggested { suggestion_id } = drafted.outcome else { panic!("{:?}", drafted.outcome) };
    let [suggestion] = drafted.polish.suggestions.as_slice() else { panic!("one suggestion") };
    assert_eq!((suggestion.suggestion_id, suggestion.req_id), (suggestion_id, req_id));
    let [source] = suggestion.sources.as_slice() else { panic!("one source") };
    assert_eq!(source.title.as_str(), "iso-45001.txt", "the Authority reads a file name, not an ID");
    assert_eq!(source.passage.as_ref().unwrap().as_str(), CERTIFICATE);
    assert_eq!(source.doc_date.unwrap().to_string(), "2026-08-04");
    let [asked] = model.asked().try_into().unwrap();
    assert!(asked.contains("ISO 45001 certificate, or the bid will be disqualified"), "{asked}");
    assert!(!asked.contains(team.root.path().to_str().unwrap()), "C-19: no path reaches the model");

    // A second text for the same requirement would put two answers in the bid.
    assert_eq!(refused(authority, wp, req_id), ErrorCode::Refused);
    authority.decide_suggestion(wp, suggestion_id, true, "The draft names no certificate").unwrap();
    assert_eq!(refused(authority, wp, req_id), ErrorCode::Refused);
    let back = authority.take_back_suggestion(wp, suggestion_id).unwrap();
    assert_eq!(
        serde_json::to_value(&back.suggestions[0]).unwrap()["state"],
        "passed_checks",
        "it waits for a decision"
    );
    assert_eq!(authority.take_back_suggestion(wp, suggestion_id).unwrap_err().code, ErrorCode::Refused);
    authority.decide_suggestion(wp, suggestion_id, true, "The draft names no certificate").unwrap();
    let audit = authority.export_audit_log_json().unwrap();
    assert!(audit.contains("SuggestionDrafted") && audit.contains("SuggestionDecisionTakenBack"));

    make_ready(&team, wp);
    authority.release_bid(wp).unwrap();
    assert!(released_text(authority, wp).contains(ANSWER));
    // The bid pack is made. A later decision would describe a text that it does not hold.
    assert_eq!(authority.take_back_suggestion(wp, suggestion_id).unwrap_err().code, ErrorCode::Refused);
    assert_eq!(authority.decide_suggestion(wp, suggestion_id, false, "").unwrap_err().code, ErrorCode::Refused);
    let other = requirements_of(&team.hse_lead, hse_section()).iter().find(|r| r.req_id != req_id).unwrap().req_id;
    assert_eq!(refused(authority, wp, other), ErrorCode::Refused);
    assert_eq!(model.asked().len(), 1, "a refusal costs no minute of the model's time");
}

#[test]
fn fr_110_a_draft_rests_on_the_passage_that_the_bid_manager_offers_first_and_says_who_offered_it() {
    if !loopback_is_up() {
        return;
    }
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let req_id = gate(&team.hse_lead, hse_section());
    own_files(&team, &[("old-iso-45001.txt", "ISO 45001 certificate HS-1000, issued by Bureau Veritas in 2019.")]);
    index_files(&team.bid_manager, &team.root.path().join("bid-manager"), &[("iso-45001.txt", CERTIFICATE)]);
    let offered = offer(&team, wp, req_id, "ISO 45001 certificate").unwrap().offers.remove(0);
    let model = ScriptedModel::says(ANSWER, &["S1"]).runs_on(&team.authority);
    let authority = team.authority.app();
    authority.offers(wp).unwrap();

    let drafted = authority.draft_suggestion(wp, req_id).unwrap();
    let DraftOutcome::Suggested { suggestion_id } = drafted.outcome else { panic!("{:?}", drafted.outcome) };
    let source = &drafted.polish.suggestions[0].sources[0];
    assert_eq!((source.title.as_str(), source.offered_by.as_ref()), ("iso-45001.txt", Some(&offered.by_person)));
    let asked = model.asked().remove(0);
    let (first, second) = (asked.find("HS-4471").unwrap(), asked.find("HS-1000").unwrap());
    assert!(first < second, "the passage that a person chose comes before what the search found");

    // A withdrawn passage proves nothing any more, so nobody can put a text from it into the bid.
    team.bid_manager.app().withdraw_offer(wp, offered.offer_id).unwrap();
    authority.offers(wp).unwrap();
    let state = |polish: &kotev_desktop::views::FinalPolishView| polish.suggestions[0].state;
    assert_eq!(state(&authority.final_polish(wp).unwrap()), "source_gone");
    let accept = || authority.decide_suggestion(wp, suggestion_id, true, "The draft names no certificate");
    assert_eq!(accept().unwrap_err().code, ErrorCode::Refused);
    authority.decide_suggestion(wp, suggestion_id, false, "").unwrap();

    // Offered again and accepted, it stays the source of the text, whatever becomes of the offer.
    let again = offer(&team, wp, req_id, "ISO 45001 certificate").unwrap().offers.remove(0);
    authority.offers(wp).unwrap();
    let DraftOutcome::Suggested { suggestion_id } = authority.draft_suggestion(wp, req_id).unwrap().outcome else {
        panic!("a second draft")
    };
    authority.decide_suggestion(wp, suggestion_id, true, "The draft names no certificate").unwrap();
    team.bid_manager.app().withdraw_offer(wp, again.offer_id).unwrap();
    authority.offers(wp).unwrap();
    let trace = serde_json::to_value(authority.change_trace(wp).unwrap()).unwrap();
    let accepted = trace["changes"].as_array().unwrap().iter().find(|c| c["what"]["decision"] == "accepted").unwrap();
    assert_eq!(accepted["what"]["sources"][0]["offered_by"], offered.by_person.as_str());
    assert_eq!(accepted["what"]["sources"][0]["passage"], CERTIFICATE);
}

/// The Bid Manager offered a passage, and the same document comes with an addendum later. A tender says what a bidder must
/// hold, which proves nothing about this one.
#[test]
fn fr_110_an_offered_document_that_becomes_part_of_a_tender_proves_nothing_any_more() {
    if !loopback_is_up() {
        return;
    }
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let req_id = gate(&team.hse_lead, hse_section());
    index_files(&team.bid_manager, &team.root.path().join("bid-manager"), &[("iso-45001.txt", CERTIFICATE)]);
    offer(&team, wp, req_id, "ISO 45001 certificate").unwrap();
    let model = ScriptedModel::says(ANSWER, &["S1"]).runs_on(&team.authority);
    let authority = team.authority.app();
    let shown = || authority.offers(wp).unwrap().offers.iter().map(|o| (o.ownership, o.may_prove)).collect::<Vec<_>>();
    assert_eq!(shown(), [("unknown", true)]);
    let DraftOutcome::Suggested { suggestion_id } = authority.draft_suggestion(wp, req_id).unwrap().outcome else {
        panic!("a first draft")
    };

    let hits = team.bid_manager.app().heritage_search(wp, "ISO 45001 certificate").unwrap().hits;
    let annex = DocumentAdded {
        doc_id: id(77),
        kind: DocKind::Annex,
        file_name: text("Annex F.txt"),
        sha256: hits[0].content_hash.clone(),
        pages: Some(1),
        readability: ReadabilityReport::default(),
    };
    authority.execute(wp, EventBody::DocumentAdded(annex)).unwrap();
    assert_eq!(shown(), [("not_ours", false)]);
    assert_eq!(authority.final_polish(wp).unwrap().suggestions[0].state, "source_not_ours");
    let accepted = authority.decide_suggestion(wp, suggestion_id, true, "The draft names no certificate");
    assert_eq!(accepted.unwrap_err().code, ErrorCode::Refused);
    authority.decide_suggestion(wp, suggestion_id, false, "").unwrap();
    let again = authority.draft_suggestion(wp, req_id).unwrap().outcome;
    assert!(matches!(again, DraftOutcome::Gap { .. }), "{again:?}");
    assert_eq!(model.asked().len(), 1, "the model is not asked about a document of a tender");
}

/// Offered passages that miss the point must not hide the certificate that the Authority holds.
#[test]
fn fr_110_offered_passages_leave_a_place_for_the_files_of_the_authority() {
    if !loopback_is_up() {
        return;
    }
    let team = Team::enrolled();
    let (wp, req_id) = tender_with_the_certificate(&team);
    let folder = team.root.path().join("bid-manager");
    let training = |word: &str| format!("{word} training of the crew for ISO 45001.");
    // The Authority holds the last one too. It fits better, and must not take the place of the certificate.
    own_files(&team, &[("training.txt", &training("Charlie"))]);
    for word in ["Alpha", "Bravo", "Charlie"] {
        index_files(&team.bid_manager, &folder, &[(&format!("{word}.txt"), &training(word))]);
        offer(&team, wp, req_id, word).unwrap();
    }
    let model = ScriptedModel::says(ANSWER, &["S3"]).runs_on(&team.authority);
    let authority = team.authority.app();
    assert_eq!(authority.offers(wp).unwrap().offers.len(), 3);
    let drafted = authority.draft_suggestion(wp, req_id).unwrap();
    assert!(matches!(drafted.outcome, DraftOutcome::Suggested { .. }), "{:?}", drafted.outcome);
    let asked = model.asked().remove(0);
    assert_eq!(asked.matches("training of the crew").count(), 2);
    assert!(asked.contains("HS-4471"));
}

/// Two people run the bid and both offer the certificate.
#[test]
fn fr_110_a_passage_that_two_people_offer_is_one_source() {
    if !loopback_is_up() {
        return;
    }
    let mut team = Team::enrolled();
    let wp = open_tender(&team);
    let req_id = gate(&team.hse_lead, hse_section());
    index_files(&team.bid_manager, &team.root.path().join("bid-manager"), &[("iso-45001.txt", CERTIFICATE)]);
    offer(&team, wp, req_id, "ISO 45001 certificate").unwrap();
    let device = DeviceIdentity::generate(id(77), &SeededEntropy::new(77)).unwrap().public().unwrap();
    let second = DirectoryEntry { device, key_id: id(78), role: Role::BidManager, status: DeviceStatus::Active };
    team.listed.devices.push(second);
    sign_next(team.authority.app(), &mut team.listed);
    let (authority, store) = (team.authority.app(), team.authority.store());
    authority.offers(wp).unwrap();
    let mut theirs = store.offers_for_tender(wp).unwrap().remove(0);
    (theirs.device_id, theirs.offered_by) = (device.device_id, second.key_id);
    theirs.offers[0].offer_id = id(7_000);
    store.keep_offers(&theirs).unwrap();
    assert_eq!(authority.offers(wp).unwrap().offers.len(), 2);

    let model = ScriptedModel::says(ANSWER, &["S1"]).runs_on(&team.authority);
    let drafted = authority.draft_suggestion(wp, req_id).unwrap();
    assert!(matches!(drafted.outcome, DraftOutcome::Suggested { .. }), "{:?}", drafted.outcome);
    assert_eq!(model.asked().remove(0).matches("HS-4471").count(), 1);
}

#[test]
fn c_10_only_the_authority_asks_for_a_suggestion_and_only_while_the_local_model_runs() {
    let team = Team::enrolled();
    let (wp, req_id) = tender_with_the_certificate(&team);
    for pc in [&team.bid_manager, &team.hse_lead] {
        assert_eq!(refused(pc.app(), wp, req_id), ErrorCode::NotAllowed);
        assert_eq!(pc.app().take_back_suggestion(wp, id(1)).unwrap_err().code, ErrorCode::NotAllowed);
    }
    let authority = team.authority.app();
    assert!(!authority.final_polish(wp).unwrap().local_ai);
    assert_eq!(refused(authority, wp, req_id), ErrorCode::Unavailable);
}

#[test]
fn uc_08_files_that_do_not_answer_give_a_gap_and_save_nothing() {
    if !loopback_is_up() {
        return;
    }
    let team = Team::enrolled();
    let (wp, req_id) = tender_with_the_certificate(&team);
    let authority = team.authority.app();
    let _model = ScriptedModel::says("", &[]).runs_on(&team.authority);
    let drafted = authority.draft_suggestion(wp, req_id).unwrap();
    assert_eq!(gap(drafted.outcome), ("no_answer_in_files", Vec::new()));

    let _model = ScriptedModel::says("We hold ISO 45001 certificate HS-9999.", &["S1"]).runs_on(&team.authority);
    let drafted = authority.draft_suggestion(wp, req_id).unwrap();
    let (reason, findings) = gap(drafted.outcome);
    assert_eq!(reason, "failed_checks");
    assert!(
        findings.iter().any(|f| f.kind == "not_in_source" && f.words.as_deref().is_some_and(|w| w.contains("9999")))
    );
    assert!(drafted.polish.suggestions.is_empty(), "C-09: a text that fails a check is never shown");
}

/// A tender says what a bidder must hold. That proves nothing about this bidder.
#[test]
fn c_09_a_tender_document_in_a_searched_folder_is_no_source() {
    if !loopback_is_up() {
        return;
    }
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let old_tender = "The bidder shall hold a valid ISO 45001 certificate, or the bid will be disqualified.";
    second_tender(&team, "Harbour Authority", old_tender);
    own_files(&team, &[("old-tender.txt", old_tender)]);
    let model = ScriptedModel::says("We hold a valid ISO 45001 certificate.", &["S1"]).runs_on(&team.authority);
    let drafted = team.authority.app().draft_suggestion(wp, gate(&team.hse_lead, hse_section())).unwrap();
    assert_eq!(gap(drafted.outcome), ("no_matching_files", Vec::new()));
    assert_eq!(model.asked().len(), 0);
}

#[test]
fn c_09_a_text_that_names_the_buyer_of_another_tender_is_discarded() {
    if !loopback_is_up() {
        return;
    }
    let team = Team::enrolled();
    let (wp, req_id) = tender_with_the_certificate(&team);
    second_tender(&team, "Harbour Authority", "Quay wall repairs.");
    let _model =
        ScriptedModel::says(&format!("{ANSWER} Harbour Authority accepted it."), &["S1"]).runs_on(&team.authority);
    let authority = team.authority.app();
    let (reason, findings) = gap(authority.draft_suggestion(wp, req_id).unwrap().outcome);
    assert_eq!(reason, "failed_checks");
    let named = DraftFinding { kind: "names_other_client", words: Some("Harbour Authority".to_owned()) };
    assert!(findings.contains(&named), "{findings:?}");

    // A person can allow a file that names the buyer. The text that comes of it still may not.
    own_files(&team, &[("iso-45001.txt", &format!("{CERTIFICATE} Accepted by Harbour Authority."))]);
    assert_eq!(gap(authority.draft_suggestion(wp, req_id).unwrap().outcome).0, "only_held_files");
    let found = authority.heritage_search(wp, "ISO 45001 certificate").unwrap();
    allow(authority, &found.hits[0]);
    let (reason, findings) = gap(authority.draft_suggestion(wp, req_id).unwrap().outcome);
    assert_eq!(reason, "failed_checks");
    assert!(findings.contains(&named), "{findings:?}");
}

/// The model writes for minutes, and the Authority can release the bid from the other window meanwhile.
#[test]
fn uc_08_a_suggestion_that_comes_after_the_release_is_not_kept() {
    if !loopback_is_up() {
        return;
    }
    let team = Team::enrolled();
    let (wp, req_id) = tender_with_the_certificate(&team);
    answer(&team.hse_lead, wp, hse_section(), "HSE-TEXT", &[]);
    answer(&team.finance_lead, wp, finance_section(), "FINANCE-TEXT", &[]);
    team.sync_all();
    make_ready(&team, wp);
    let app = team.authority.app_arc();
    let reply = json!({ "answered": true, "text": ANSWER, "sources": ["S1"] }).to_string();
    let model = ScriptedModel::start(move || {
        app.release_bid(wp).unwrap();
        reply.clone()
    })
    .runs_on(&team.authority);
    let authority = team.authority.app();
    assert_eq!(refused(authority, wp, req_id), ErrorCode::Refused);
    assert_eq!(model.asked().len(), 1);
    assert_eq!(authority.final_polish(wp).unwrap().suggestions, []);
}

/// A certificate in the folder of past bids may belong to a partner of a joint bid.
#[test]
fn fr_106_a_file_that_does_not_name_the_organisation_is_no_proof() {
    if !loopback_is_up() {
        return;
    }
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let req_id = gate(&team.hse_lead, hse_section());
    let partner = format!("Issued to Saipem Contracting. {CERTIFICATE}");
    own_files(&team, &[("partner-iso.txt", &partner)]);
    let authority = team.authority.app();
    authority.set_organisation_names_view(vec!["Kestrel Marine Ltd".to_owned()], Vec::new()).unwrap();
    let model = ScriptedModel::says(ANSWER, &["S1"]).runs_on(&team.authority);

    let left_out = BTreeSet::from(["partner-iso.txt".to_owned()]);
    let drafted = authority.draft_suggestion(wp, req_id).unwrap();
    assert_eq!((gap(drafted.outcome), &drafted.left_out), (("only_files_of_others", Vec::new()), &left_out));
    assert_eq!(model.asked().len(), 0, "the model never reads it");

    let own = format!("Issued to KESTREL MARINE LIMITED. {CERTIFICATE}");
    own_files(&team, &[("partner-iso.txt", &partner), ("own-iso.txt", &own)]);
    let drafted = authority.draft_suggestion(wp, req_id).unwrap();
    assert!(matches!(drafted.outcome, DraftOutcome::Suggested { .. }), "{:?}", drafted.outcome);
    assert!(!model.asked()[0].contains("Saipem"));
    assert_eq!(drafted.left_out, left_out, "it may be an own file with a better proof");
    let source = &drafted.polish.suggestions[0].sources[0];
    assert_eq!((source.title.as_str(), source.ownership), ("own-iso.txt", Some("ours")));
}

#[test]
fn fr_106_a_file_left_out_is_named_when_the_own_files_give_no_answer() {
    if !loopback_is_up() {
        return;
    }
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let req_id = gate(&team.hse_lead, hse_section());
    let plan = "Kestrel Marine: the ISO 45001 certificate register is kept by the HSE manager.";
    own_files(&team, &[("iso.txt", CERTIFICATE), ("register.txt", plan)]);
    let authority = team.authority.app();
    authority.set_organisation_names_view(vec!["Kestrel Marine".to_owned()], Vec::new()).unwrap();
    let nothing = json!({ "answered": false, "text": "", "sources": [] }).to_string();
    let _model = ScriptedModel::start(move || nothing.clone()).runs_on(&team.authority);
    let drafted = authority.draft_suggestion(wp, req_id).unwrap();
    assert_eq!(gap(drafted.outcome), ("no_answer_in_files", Vec::new()));
    assert_eq!(drafted.left_out, ["iso.txt".to_owned()].into());
}

/// The model reads nothing of a file that is held back, and the reply names the file to look at.
#[test]
fn fr_16_a_file_that_is_held_back_is_drafted_from_only_after_a_person_allowed_it() {
    if !loopback_is_up() {
        return;
    }
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let req_id = gate(&team.hse_lead, hse_section());
    own_files(&team, &[("iso.txt", &format!("STRICTLY CONFIDENTIAL. {CERTIFICATE}"))]);
    let authority = team.authority.app();
    let model = ScriptedModel::says(ANSWER, &["S1"]).runs_on(&team.authority);

    let drafted = authority.draft_suggestion(wp, req_id).unwrap();
    assert_eq!(gap(drafted.outcome), ("only_held_files", Vec::new()));
    assert_eq!((drafted.held_back, drafted.left_out), (["iso.txt".to_owned()].into(), BTreeSet::new()));
    assert_eq!(model.asked().len(), 0, "the model never reads it");

    let found = authority.heritage_search(wp, "ISO 45001 certificate").unwrap();
    allow(authority, &found.hits[0]);
    let drafted = authority.draft_suggestion(wp, req_id).unwrap();
    assert!(matches!(drafted.outcome, DraftOutcome::Suggested { .. }), "{:?}", drafted.outcome);
    assert_eq!(drafted.held_back, BTreeSet::new());

    // A person who holds the file back again means its words too, wherever they are by now.
    let id = drafted.polish.suggestions[0].suggestion_id;
    authority.allow_reuse(found.hits[0].content_hash.clone(), None).unwrap();
    assert_eq!(authority.final_polish(wp).unwrap().suggestions[0].state, "source_held_back");
    let accept = || authority.decide_suggestion(wp, id, true, "The draft names no certificate");
    assert_eq!(accept().unwrap_err().code, ErrorCode::Refused);
    allow(authority, &found.hits[0]);
    assert_eq!(accept().unwrap().suggestions[0].state, "accepted");
}

/// Nobody reads the text again between the decision and the release, so the release asks once more.
#[test]
fn fr_16_a_bid_is_not_released_with_the_words_of_a_file_that_was_held_back_since() {
    if !loopback_is_up() {
        return;
    }
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let req_id = gate(&team.hse_lead, hse_section());
    own_files(&team, &[("iso.txt", &format!("STRICTLY CONFIDENTIAL. {CERTIFICATE}"))]);
    let authority = team.authority.app();
    let _model = ScriptedModel::says(ANSWER, &["S1"]).runs_on(&team.authority);
    let found = authority.heritage_search(wp, "ISO 45001 certificate").unwrap();
    allow(authority, &found.hits[0]);
    let drafted = authority.draft_suggestion(wp, req_id).unwrap();
    let id = drafted.polish.suggestions[0].suggestion_id;
    authority.decide_suggestion(wp, id, true, "The draft names no certificate").unwrap();
    make_ready(&team, wp);

    authority.allow_reuse(found.hits[0].content_hash.clone(), None).unwrap();
    let told = || {
        let shown = authority.final_polish(wp).unwrap();
        (shown.suggestions[0].state, shown.suggestions[0].lost_proof, shown.ready)
    };
    assert_eq!(told(), ("accepted", Some("source_held_back"), true));
    assert_eq!(authority.release_bid(wp).unwrap_err().code, ErrorCode::HeldBack);
    assert!(authority.final_polish(wp).unwrap().bid_pack.is_none());
    allow(authority, &found.hits[0]);
    assert_eq!(told(), ("accepted", None, true));
    let released = authority.release_bid(wp).unwrap();
    authority.allow_reuse(found.hits[0].content_hash.clone(), None).unwrap();
    assert_eq!((released.suggestions[0].state, told().1), ("released", None), "what is out is out");
}

/// A file that somebody saves in another folder is the same file, so it is still the source and still held back.
#[test]
fn fr_16_a_file_that_was_moved_is_still_the_source_that_is_held_back() {
    if !loopback_is_up() {
        return;
    }
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let req_id = gate(&team.hse_lead, hse_section());
    let words = format!("STRICTLY CONFIDENTIAL. {CERTIFICATE}");
    own_files(&team, &[("iso.txt", &words)]);
    let authority = team.authority.app();
    let _model = ScriptedModel::says(ANSWER, &["S1"]).runs_on(&team.authority);
    let found = authority.heritage_search(wp, "ISO 45001 certificate").unwrap();
    allow(authority, &found.hits[0]);
    let id = authority.draft_suggestion(wp, req_id).unwrap().polish.suggestions[0].suggestion_id;
    authority.decide_suggestion(wp, id, true, "The draft names no certificate").unwrap();
    make_ready(&team, wp);

    std::fs::remove_file(team.root.path().join("our-files").join("iso.txt")).unwrap();
    own_files(&team, &[("certificates 2026.txt", &words)]);
    let lost = || authority.final_polish(wp).unwrap().suggestions[0].lost_proof;
    assert_eq!(lost(), None, "the same bytes under another name");
    authority.allow_reuse(found.hits[0].content_hash.clone(), None).unwrap();
    assert_eq!(lost(), Some("source_held_back"));
    assert_eq!(authority.release_bid(wp).unwrap_err().code, ErrorCode::HeldBack);

    authority.wipe_heritage_index().unwrap();
    own_files(&team, &[]);
    assert_eq!(lost(), Some("source_gone"), "a wiped index keeps nothing that knows the file again");
}

/// Whoever allows a file allows its words to be read again. The text for this buyer still names nobody else.
#[test]
fn fr_16_a_text_that_names_a_client_entered_since_stays_out_of_the_bid_whatever_file_is_allowed() {
    if !loopback_is_up() {
        return;
    }
    let team = Team::enrolled();
    let (wp, req_id) = tender_with_the_certificate(&team);
    let authority = team.authority.app();
    let _model = ScriptedModel::says(ANSWER, &["S1"]).runs_on(&team.authority);
    let id = authority.draft_suggestion(wp, req_id).unwrap().polish.suggestions[0].suggestion_id;
    let accept = || authority.decide_suggestion(wp, id, true, "The draft names no certificate");
    let shown = || {
        let suggestion = authority.final_polish(wp).unwrap().suggestions.remove(0);
        (suggestion.state, suggestion.lost_proof)
    };
    let enter = |clients: &[&str]| {
        let clients = clients.iter().map(|&client| client.to_owned()).collect();
        authority.set_organisation_names_view(Vec::new(), clients).unwrap();
    };

    enter(&["Bureau Veritas"]);
    allow(authority, &authority.heritage_search(wp, "ISO 45001 certificate").unwrap().hits[0]);
    assert_eq!(shown(), ("names_other_client", None));
    assert_eq!(accept().unwrap_err().code, ErrorCode::Refused);
    enter(&[]);
    assert_eq!(accept().unwrap().suggestions[0].state, "accepted");
    make_ready(&team, wp);
    enter(&["Bureau Veritas"]);
    assert_eq!(shown(), ("accepted", Some("names_other_client")));
    assert_eq!(authority.release_bid(wp).unwrap_err().code, ErrorCode::HeldBack);
    authority.take_back_suggestion(wp, id).unwrap();
    assert_eq!(authority.decide_suggestion(wp, id, false, "").unwrap().suggestions[0].state, "rejected");
    authority.release_bid(wp).unwrap();
}

/// The Authority's PC gets no word of a passage whose file is held back since, and still knows what rests on it.
#[test]
fn fr_16_a_bid_is_not_released_with_the_words_of_an_offer_that_was_held_back_since() {
    if !loopback_is_up() {
        return;
    }
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let req_id = gate(&team.hse_lead, hse_section());
    let folder = team.root.path().join("bid-manager");
    index_files(&team.bid_manager, &folder, &[("iso.txt", &format!("STRICTLY CONFIDENTIAL. {CERTIFICATE}"))]);
    let bid_manager = team.bid_manager.app();
    let found = bid_manager.heritage_search(wp, "ISO 45001 certificate").unwrap();
    allow(bid_manager, &found.hits[0]);
    offer(&team, wp, req_id, "ISO 45001 certificate").unwrap();
    let authority = team.authority.app();
    authority.offers(wp).unwrap();
    let _model = ScriptedModel::says(ANSWER, &["S1"]).runs_on(&team.authority);
    let id = authority.draft_suggestion(wp, req_id).unwrap().polish.suggestions[0].suggestion_id;
    let content = || found.hits[0].content_hash.clone();
    let shown = || {
        authority.offers(wp).unwrap();
        let suggestion = authority.final_polish(wp).unwrap().suggestions.remove(0);
        (suggestion.state, suggestion.lost_proof)
    };
    let accept = || authority.decide_suggestion(wp, id, true, "The draft names no certificate");

    bid_manager.allow_reuse(content(), None).unwrap();
    assert_eq!(shown(), ("offer_held_back", None));
    assert_eq!(accept().unwrap_err().code, ErrorCode::Refused);
    allow(bid_manager, &found.hits[0]);
    assert_eq!(shown(), ("passed_checks", None));
    accept().unwrap();
    make_ready(&team, wp);

    bid_manager.allow_reuse(content(), None).unwrap();
    assert_eq!(authority.release_bid(wp).unwrap_err().code, ErrorCode::HeldBack, "without a look at the offers first");
    assert_eq!(shown(), ("accepted", Some("offer_held_back")));
    allow(bid_manager, &found.hits[0]);
    assert_eq!(shown(), ("accepted", None));

    let offer_id = bid_manager.offers(wp).unwrap().offers[0].offer_id;
    assert_eq!(bid_manager.withdraw_offer(wp, offer_id).unwrap().offers, []);
    assert_eq!(shown(), ("accepted", Some("source_gone")), "a note, which holds no release");
    bid_manager.allow_reuse(content(), None).unwrap();
    assert_eq!(authority.release_bid(wp).unwrap_err().code, ErrorCode::HeldBack, "nobody allowed these words");
    assert_eq!(shown(), ("accepted", Some("offer_held_back")));
    authority.take_back_suggestion(wp, id).unwrap();
    authority.decide_suggestion(wp, id, false, "").unwrap();
    authority.release_bid(wp).unwrap();
}

/// The Bid Manager gets a new laptop. What the old one offered is still in the bid.
#[test]
fn fr_16_a_text_from_the_offer_of_a_pc_that_is_out_of_use_is_still_checked() {
    if !loopback_is_up() {
        return;
    }
    let mut team = Team::enrolled();
    let wp = open_tender(&team);
    let req_id = gate(&team.hse_lead, hse_section());
    let words = format!("{CERTIFICATE} Used for Okpai Power.");
    index_files(&team.bid_manager, &team.root.path().join("bid-manager"), &[("iso.txt", &words)]);
    offer(&team, wp, req_id, "ISO 45001 certificate").unwrap();
    let authority = team.authority.app();
    authority.offers(wp).unwrap();
    let _model = ScriptedModel::says(ANSWER, &["S1"]).runs_on(&team.authority);
    let id = authority.draft_suggestion(wp, req_id).unwrap().polish.suggestions[0].suggestion_id;
    authority.decide_suggestion(wp, id, true, "The draft names no certificate").unwrap();
    authority.set_organisation_names_view(Vec::new(), vec!["Okpai Power".to_owned()]).unwrap();
    let lost = |team: &Team| team.authority.app().final_polish(wp).unwrap().suggestions[0].lost_proof;
    assert_eq!(lost(&team), Some("offer_held_back"));

    let old = team.bid_manager.app().device_id();
    for entry in team.listed.devices.iter_mut().filter(|entry| entry.device.device_id == old) {
        entry.status = DeviceStatus::Inactive;
    }
    sign_next(team.authority.app(), &mut team.listed);
    assert_eq!(team.authority.app().offers(wp).unwrap().offers, []);
    assert_eq!(lost(&team), Some("offer_held_back"));
}

/// A client that never had a tender on this PC is known only from the list that the Authority entered.
#[test]
fn fr_34_a_draft_that_names_an_entered_client_fails_the_confidentiality_check() {
    if !loopback_is_up() {
        return;
    }
    let team = Team::enrolled();
    let (wp, req_id) = tender_with_the_certificate(&team);
    let authority = team.authority.app();
    let answer = format!("{ANSWER} We used it for Okpai Power.");
    let _model = ScriptedModel::says(&answer, &["S1"]).runs_on(&team.authority);
    authority.set_organisation_names_view(Vec::new(), vec!["Okpai Power".to_owned()]).unwrap();
    let (reason, findings) = gap(authority.draft_suggestion(wp, req_id).unwrap().outcome);
    assert_eq!(reason, "failed_checks");
    assert!(findings.iter().any(|finding| format!("{finding:?}").contains("Okpai Power")), "{findings:?}");
}

/// The Authority cannot allow a file that only the Bid Manager has, so the reply names it apart from the own ones.
#[test]
fn fr_16_a_draft_without_the_offer_that_names_a_client_says_that_the_bid_manager_decides() {
    if !loopback_is_up() {
        return;
    }
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let req_id = gate(&team.hse_lead, hse_section());
    index_files(&team.bid_manager, &team.root.path().join("bid-manager"), &[("iso.txt", CERTIFICATE)]);
    offer(&team, wp, req_id, "ISO 45001 certificate").unwrap();
    let authority = team.authority.app();
    authority.offers(wp).unwrap();
    authority.set_organisation_names_view(Vec::new(), vec!["Bureau Veritas".to_owned()]).unwrap();
    let model = ScriptedModel::says(ANSWER, &["S1"]).runs_on(&team.authority);
    let drafted = authority.draft_suggestion(wp, req_id).unwrap();
    assert_eq!(gap(drafted.outcome), ("only_held_offers", Vec::new()));
    assert_eq!((drafted.held_offers, drafted.held_back), (["iso.txt".to_owned()].into(), BTreeSet::new()));
    assert_eq!(model.asked().len(), 0);
}

/// A suggestion can be older than the names.
#[test]
fn fr_106_a_suggestion_from_a_file_of_others_cannot_be_accepted_once_the_names_are_known() {
    if !loopback_is_up() {
        return;
    }
    let team = Team::enrolled();
    let (wp, req_id) = tender_with_the_certificate(&team);
    let authority = team.authority.app();
    let _model = ScriptedModel::says(ANSWER, &["S1"]).runs_on(&team.authority);
    let drafted = authority.draft_suggestion(wp, req_id).unwrap().polish;
    let [suggestion] = drafted.suggestions.as_slice() else { panic!("one suggestion") };
    let id = suggestion.suggestion_id;
    assert_eq!((suggestion.state, suggestion.sources[0].ownership), ("passed_checks", Some("unknown")));
    assert!(!drafted.organisation_named);

    authority.set_organisation_names_view(vec!["Kestrel Marine".to_owned()], Vec::new()).unwrap();
    let shown = authority.final_polish(wp).unwrap();
    assert!(shown.organisation_named);
    assert_eq!(shown.suggestions[0].state, "source_not_ours");
    assert_eq!(
        authority.decide_suggestion(wp, id, true, "The draft names no certificate").unwrap_err().code,
        ErrorCode::Refused
    );
    assert_eq!(authority.decide_suggestion(wp, id, false, "").unwrap().suggestions[0].state, "rejected");
}

/// A file that changed or left the index since the draft cannot be told from one of a partner, whose removal from
/// the folder is what a person tries after the refusal.
#[test]
fn fr_106_a_suggestion_whose_file_left_the_index_cannot_be_accepted_once_the_names_are_known() {
    if !loopback_is_up() {
        return;
    }
    for (client, while_known) in
        [("Saipem", ("source_not_ours", Some("not_ours"))), ("Kestrel Marine", ("passed_checks", Some("ours")))]
    {
        let content = format!("Issued to {client}. {CERTIFICATE}");
        let team = Team::enrolled();
        let wp = open_tender(&team);
        let req_id = gate(&team.hse_lead, hse_section());
        own_files(&team, &[("iso.txt", &content)]);
        let authority = team.authority.app();
        let _model = ScriptedModel::says(ANSWER, &["S1"]).runs_on(&team.authority);
        let drafted = authority.draft_suggestion(wp, req_id).unwrap().polish;
        let id = drafted.suggestions[0].suggestion_id;
        let shown = || {
            let polish = authority.final_polish(wp).unwrap();
            let [suggestion] = polish.suggestions.as_slice() else { panic!("one suggestion") };
            (suggestion.state, suggestion.sources[0].ownership)
        };
        assert_eq!(shown(), ("passed_checks", Some("unknown")), "nobody entered a name yet");
        authority.set_organisation_names_view(vec!["Kestrel Marine".to_owned()], Vec::new()).unwrap();
        own_files(&team, &[("iso.txt", &content)]);
        assert_eq!(shown(), while_known, "a file that was saved again unchanged is the same file");

        own_files(&team, &[("iso.txt", &format!("{content} Copy for the bid."))]);
        assert_eq!(shown(), ("source_gone", Some("unknown")));
        assert_eq!(
            authority.decide_suggestion(wp, id, true, "The draft names no certificate").unwrap_err().code,
            ErrorCode::Refused
        );
        authority.set_organisation_names_view(Vec::new(), Vec::new()).unwrap();
        assert_eq!(shown(), ("source_gone", Some("unknown")), "taking the names back proves nothing");
        assert_eq!(
            authority.decide_suggestion(wp, id, true, "The draft names no certificate").unwrap_err().code,
            ErrorCode::Refused
        );
        authority.wipe_heritage_index().unwrap();
        assert_eq!(
            authority.decide_suggestion(wp, id, true, "The draft names no certificate").unwrap_err().code,
            ErrorCode::Refused
        );
        assert_eq!(authority.decide_suggestion(wp, id, false, "").unwrap().suggestions[0].state, "rejected");
    }
}

/// A manual of a partner has more matching pages than a search lists, and so can the old tenders.
#[test]
fn fr_106_an_own_file_is_found_behind_a_thick_file_of_others() {
    if !loopback_is_up() {
        return;
    }
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let req_id = gate(&team.hse_lead, hse_section());
    let manual = vec![format!("Saipem holds a valid ISO 45001 certificate. {CERTIFICATE}"); 150].join("\u{c}");
    let own = format!("Issued to Kestrel Marine. {CERTIFICATE}");
    own_files(&team, &[("saipem-manual.txt", &manual), ("own-iso.txt", &own)]);
    let authority = team.authority.app();
    authority.set_organisation_names_view(vec!["Kestrel Marine".to_owned()], Vec::new()).unwrap();
    let model = ScriptedModel::says(ANSWER, &["S1"]).runs_on(&team.authority);
    let drafted = authority.draft_suggestion(wp, req_id).unwrap();
    assert!(matches!(drafted.outcome, DraftOutcome::Suggested { .. }), "{:?}", drafted.outcome);
    assert!(!model.asked()[0].contains("Saipem"));
    assert_eq!(drafted.polish.suggestions[0].sources[0].title.as_str(), "own-iso.txt");
}

/// A departing key holder wipes the index, and a draft that is still running must not put a part of it back.
#[test]
fn uc_08_a_suggestion_from_an_index_that_was_wiped_meanwhile_is_not_kept() {
    if !loopback_is_up() {
        return;
    }
    let team = Team::enrolled();
    let (wp, req_id) = tender_with_the_certificate(&team);
    let app = team.authority.app_arc();
    let reply = json!({ "answered": true, "text": ANSWER, "sources": ["S1"] }).to_string();
    let _model = ScriptedModel::start(move || {
        app.wipe_heritage_index().unwrap();
        reply.clone()
    })
    .runs_on(&team.authority);
    let drafted = team.authority.app().draft_suggestion(wp, req_id).unwrap();
    assert_eq!(gap(drafted.outcome), ("no_matching_files", Vec::new()));
    assert_eq!(drafted.polish.suggestions, []);
}

/// The index run that takes place while the PC is idle may read the file again during a draft of some minutes.
#[test]
fn uc_08_a_file_that_is_read_again_unchanged_meanwhile_does_not_cost_the_draft() {
    if !loopback_is_up() {
        return;
    }
    let team = Team::enrolled();
    let (wp, req_id) = tender_with_the_certificate(&team);
    let file = team.root.path().join("our-files/iso-45001.txt");
    let app = team.authority.app_arc();
    let reply = json!({ "answered": true, "text": ANSWER, "sources": ["S1"] }).to_string();
    let _model = ScriptedModel::start(move || {
        std::fs::File::options()
            .append(true)
            .open(&file)
            .unwrap()
            .set_modified(std::time::SystemTime::now() + Duration::from_hours(1))
            .unwrap();
        assert_eq!(app.run_heritage_index_view().unwrap().files_indexed, 1);
        reply.clone()
    })
    .runs_on(&team.authority);
    let drafted = team.authority.app().draft_suggestion(wp, req_id).unwrap();
    assert!(matches!(drafted.outcome, DraftOutcome::Suggested { .. }), "{:?}", drafted.outcome);
}

/// An addendum replaces a clause, and the bid takes one text for each clause that stands.
#[test]
fn uc_08_a_text_for_a_clause_that_an_addendum_replaced_is_not_in_the_bid() {
    if !loopback_is_up() {
        return;
    }
    let team = Team::enrolled();
    let wp = open_tender(&team);
    own_files(&team, &[("iso-45001.txt", CERTIFICATE)]);
    let _model = ScriptedModel::says(ANSWER, &["S1"]).runs_on(&team.authority);
    let authority = team.authority.app();
    let clause = |text: &str, replaces: Option<DocId>| {
        let doc = authority.ingest_document_text_view(wp, "ITT_Additional.md", replaces, text).unwrap().doc_id;
        let desk = authority.authority_desk(wp).unwrap();
        (doc, desk.requirements.iter().find(|r| r.doc_id == doc && r.is_live()).unwrap().req_id)
    };
    let accept = |req_id| {
        let DraftOutcome::Suggested { suggestion_id } = authority.draft_suggestion(wp, req_id).unwrap().outcome else {
            panic!("expected a suggestion")
        };
        authority.decide_suggestion(wp, suggestion_id, true, "The draft names no certificate").unwrap();
        suggestion_id
    };
    let (doc, old) = clause("4.1 The contractor shall submit a valid ISO 45001 certificate.", None);
    let replaced = accept(old);
    let (_, new) = clause(
        "Clause 4.1 is amended to read: The contractor shall submit a valid ISO 45001:2018 certificate.",
        Some(doc),
    );
    let view = authority.final_polish(wp).unwrap();
    assert_eq!(view.suggestions[0].state, "clause_replaced");
    assert_eq!(authority.take_back_suggestion(wp, replaced).unwrap_err().code, ErrorCode::Refused);

    accept(new);
    make_ready(&team, wp);
    let released = authority.release_bid(wp).unwrap();
    assert_eq!(released.suggestions.iter().map(|s| s.state).collect::<Vec<_>>(), ["clause_replaced", "released"]);
    assert_eq!(released_text(authority, wp).matches(ANSWER).count(), 1);
}

/// Somebody rules that the clause is no part of this bid, after its text was accepted.
#[test]
fn uc_08_a_text_for_a_clause_that_does_not_apply_is_not_in_the_bid() {
    if !loopback_is_up() {
        return;
    }
    let team = Team::enrolled();
    let wp = open_tender(&team);
    own_files(&team, &[("iso-45001.txt", CERTIFICATE)]);
    let _model = ScriptedModel::says(ANSWER, &["S1"]).runs_on(&team.authority);
    let authority = team.authority.app();
    let req_id = gate(&team.hse_lead, hse_section());
    let DraftOutcome::Suggested { suggestion_id } = authority.draft_suggestion(wp, req_id).unwrap().outcome else {
        panic!("expected a suggestion")
    };
    let state = |applies| {
        let counting = Counting { importance: Importance::Normal, needs_document: true, applies };
        authority.rule_on_counting(wp, req_id, counting, text("The buyer answered question 7")).unwrap();
        authority.final_polish(wp).unwrap().suggestions[0].state
    };
    assert_eq!(state(false), "clause_replaced");
    let refused = authority.decide_suggestion(wp, suggestion_id, true, "The draft names no certificate").unwrap_err();
    assert_eq!(refused.code, ErrorCode::Refused);
    assert_eq!(authority.draft_suggestion(wp, req_id).unwrap_err().code, ErrorCode::NotFound);

    assert_eq!(state(true), "passed_checks", "it is part of the bid again");
    authority.decide_suggestion(wp, suggestion_id, true, "The draft names no certificate").unwrap();
    assert_eq!(state(false), "clause_replaced");
    make_ready(&team, wp);
    let released = authority.release_bid(wp).unwrap();
    assert_eq!(released.suggestions[0].state, "clause_replaced");
    assert_eq!(released_text(authority, wp).matches(ANSWER).count(), 0);
}

/// The Word file takes a while, and Final Polish is open in two windows.
#[test]
fn uc_08_what_is_decided_while_the_bid_is_released_agrees_with_the_bid() {
    if !loopback_is_up() {
        return;
    }
    let release_after = |millis: u64, accepted_before: bool| {
        let team = Team::enrolled();
        let (wp, req_id) = tender_with_the_certificate(&team);
        let _model = ScriptedModel::says(ANSWER, &["S1"]).runs_on(&team.authority);
        make_ready(&team, wp);
        let authority = team.authority.app();
        let outcome = authority.draft_suggestion(wp, req_id).unwrap().outcome;
        let DraftOutcome::Suggested { suggestion_id } = outcome else { panic!("expected a suggestion") };
        if accepted_before {
            authority.decide_suggestion(wp, suggestion_id, true, "The draft names no certificate").unwrap();
        }
        let app = team.authority.app_arc();
        let release = thread::spawn(move || app.release_bid(wp).unwrap());
        thread::sleep(Duration::from_millis(millis));
        let changed = if accepted_before {
            authority.take_back_suggestion(wp, suggestion_id).is_ok()
        } else {
            authority.decide_suggestion(wp, suggestion_id, true, "The draft names no certificate").is_ok()
        };
        release.join().unwrap();
        let in_the_bid = released_text(authority, wp).contains(ANSWER);
        assert_eq!(in_the_bid, accepted_before != changed, "{millis} ms, accepted before: {accepted_before}");
    };
    thread::scope(|scope| {
        for millis in [10, 30] {
            for accepted_before in [false, true] {
                scope.spawn(move || release_after(millis, accepted_before));
            }
        }
    });
}

/// The Authority holds a file back in one window while the bid goes out in the other. The answer comes after the release,
/// or it stops the release. A bid that still went out after it would hold words that somebody had just held back.
#[test]
fn fr_16_no_bid_goes_out_after_its_source_was_held_back() {
    if !loopback_is_up() {
        return;
    }
    let hold_after = |millis: u64| {
        let team = Team::enrolled();
        let wp = open_tender(&team);
        own_files(&team, &[("iso.txt", &format!("STRICTLY CONFIDENTIAL. {CERTIFICATE}"))]);
        let req_id = gate(&team.hse_lead, hse_section());
        let authority = team.authority.app();
        let hit = authority.heritage_search(wp, "ISO 45001 certificate").unwrap().hits.remove(0);
        allow(authority, &hit);
        let _model = ScriptedModel::says(ANSWER, &["S1"]).runs_on(&team.authority);
        make_ready(&team, wp);
        let outcome = authority.draft_suggestion(wp, req_id).unwrap().outcome;
        let DraftOutcome::Suggested { suggestion_id } = outcome else { panic!("expected a suggestion") };
        authority.decide_suggestion(wp, suggestion_id, true, "The draft names no certificate").unwrap();

        let app = team.authority.app_arc();
        let release = thread::spawn(move || app.release_bid(wp).map(|_| ()));
        thread::sleep(Duration::from_millis(millis));
        authority.allow_reuse(hit.content_hash, None).unwrap();
        let was_released = authority.final_polish(wp).unwrap().tender_status == TenderStatus::Approved;
        assert_eq!(release.join().unwrap().is_ok(), was_released, "{millis} ms");
    };
    thread::scope(|scope| {
        for millis in [40, 120, 160, 200, 300] {
            scope.spawn(move || hold_after(millis));
        }
    });
}

/// The person who asked can walk away for as long as the model writes.
#[test]
fn fr_74_a_suggestion_that_comes_after_the_app_locked_is_neither_shown_nor_kept() {
    if !loopback_is_up() {
        return;
    }
    let team = Team::enrolled();
    let (wp, req_id) = tender_with_the_certificate(&team);
    let app = team.authority.app_arc();
    app.configure_app_lock("correct horse battery", 15).unwrap();
    let reply = json!({ "answered": true, "text": ANSWER, "sources": ["S1"] }).to_string();
    let _model = ScriptedModel::start(move || {
        app.lock_app_now().unwrap();
        reply.clone()
    })
    .runs_on(&team.authority);
    let authority = team.authority.app();
    assert_eq!(refused(authority, wp, req_id), ErrorCode::Denied);
    assert!(authority.unlock_app("correct horse battery").unwrap());
    assert_eq!(authority.final_polish(wp).unwrap().suggestions, []);
}

#[test]
fn uc_08_a_draft_that_the_consistency_check_cannot_read_is_named() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let lead = team.hse_lead.app();
    lead.set_section_publishable(hse_section(), true).unwrap();
    lead.publish_version(wp, hse_section(), b"%PDF-1.7\n\xff\xfe\x00\x01 a scanned plan").unwrap();
    team.sync_all();
    assert_eq!(team.authority.app().final_polish(wp).unwrap().unread_drafts, [Department::Hse]);
}

#[test]
fn uc_08_a_whole_passage_of_the_index_reaches_the_model() {
    const { assert!(kotev_polish::pipeline::MAX_SOURCE_CHARS >= kotev_heritage::chunking::MAX_CHUNK_CHARS) };
}

/// Runs the pinned model on this PC and prints what it writes. It needs about 9 GiB of memory and some minutes:
/// `KOTEV_LIVE_MODEL=http://127.0.0.1:<port>/ KOTEV_LIVE_KEY=<key> cargo test --test suggestion_drafts the_real -- --nocapture`
#[test]
fn the_real_model_drafts_from_an_own_file_when_one_is_named() {
    let (Ok(url), Ok(key)) = (std::env::var("KOTEV_LIVE_MODEL"), std::env::var("KOTEV_LIVE_KEY")) else { return };
    let team = Team::enrolled();
    let (wp, req_id) = tender_with_the_certificate(&team);
    let authority = team.authority.app();
    authority.attach_mode_a(Some(url), None, None, key);
    let started = std::time::Instant::now();
    let drafted = authority.draft_suggestion(wp, req_id).unwrap();
    println!("{:.1} s: {:#?}", started.elapsed().as_secs_f32(), drafted.outcome);
    println!("{:#?}", drafted.polish.suggestions);
    assert!(matches!(drafted.outcome, DraftOutcome::Suggested { .. }));
}

/// Another tender on every PC of the team, with one document.
fn second_tender(team: &Team, buyer: &str, document: &str) {
    let bm = team.bid_manager.app();
    let created = TenderCreated {
        title: text("Another tender"),
        buyer: Some(buyer.to_owned()),
        reference_no: None,
        ..common::tender(team.authority.app().device_id())
    };
    let wp = bm.open_work_pack(created).unwrap();
    let added = DocumentAdded {
        doc_id: id(12),
        file_name: text("Old tender.txt"),
        sha256: Sha256Hex::parse(&hex::encode(Sha256::digest(document.as_bytes()))).unwrap(),
        pages: Some(1),
        kind: DocKind::Main,
        readability: ReadabilityReport::default(),
    };
    bm.execute(wp, EventBody::DocumentAdded(added)).unwrap();
    team.sync_all();
}
