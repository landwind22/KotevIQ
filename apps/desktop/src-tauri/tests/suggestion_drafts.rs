//! Final Polish asks the local model for a suggestion from the Authority's own files, and the Authority can take
//! a decision back until the release (UC-08, FR-34, C-09, C-10, ADR-0070).
//!
//! The model is a scripted server on 127.0.0.1. `the_real_model_…` runs the pinned one, by hand.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a panic in a test is a failed assertion")]

mod common;

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use common::{
    Pc, Team, answer, finance_section, gate, hse_section, open_tender, released_text, requirements_of,
    unblock_all_gates,
};
use kotev_desktop::polish_drafts::{DraftFinding, DraftOutcome};
use kotev_desktop::{App, ErrorCode};
use kotev_domain::event::{DocumentAdded, EventBody, TenderCreated};
use kotev_domain::ids::{DocId, ReqId, WorkpackId};
use kotev_domain::org::Department;
use kotev_domain::tender::{DocKind, ReadabilityReport, Sha256Hex};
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
        pc.app().attach_mode_a(Some(self.url.clone()), None, SESSION_KEY.to_owned());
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

/// Indexes a folder with these files on the Authority's PC.
fn own_files(team: &Team, files: &[(&str, &str)]) {
    let folder = team.root.path().join("our-files");
    std::fs::create_dir_all(&folder).unwrap();
    for (name, content) in files {
        std::fs::write(folder.join(name), content).unwrap();
    }
    let authority = team.authority.app();
    authority.save_heritage_folder_view(folder.to_str().unwrap(), true).unwrap();
    authority.run_heritage_index_view().unwrap();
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
    authority.decide_suggestion(wp, suggestion_id, true).unwrap();
    assert_eq!(refused(authority, wp, req_id), ErrorCode::Refused);
    let back = authority.take_back_suggestion(wp, suggestion_id).unwrap();
    assert_eq!(
        serde_json::to_value(&back.suggestions[0]).unwrap()["state"],
        "passed_checks",
        "it waits for a decision"
    );
    assert_eq!(authority.take_back_suggestion(wp, suggestion_id).unwrap_err().code, ErrorCode::Refused);
    authority.decide_suggestion(wp, suggestion_id, true).unwrap();
    let audit = authority.export_audit_log_json().unwrap();
    assert!(audit.contains("SuggestionDrafted") && audit.contains("SuggestionDecisionTakenBack"));

    unblock_all_gates(&team, wp);
    authority.release_bid(wp).unwrap();
    assert!(released_text(authority, wp).contains(ANSWER));
    // The bid pack is made. A later decision would describe a text that it does not hold.
    assert_eq!(authority.take_back_suggestion(wp, suggestion_id).unwrap_err().code, ErrorCode::Refused);
    assert_eq!(authority.decide_suggestion(wp, suggestion_id, false).unwrap_err().code, ErrorCode::Refused);
    let other = requirements_of(&team.hse_lead, hse_section()).iter().find(|r| r.req_id != req_id).unwrap().req_id;
    assert_eq!(refused(authority, wp, other), ErrorCode::Refused);
    assert_eq!(model.asked().len(), 1, "a refusal costs no minute of the model's time");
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
    own_files(&team, &[("iso-45001.txt", &format!("{CERTIFICATE} Accepted by Harbour Authority."))]);
    let _model =
        ScriptedModel::says(&format!("{ANSWER} Harbour Authority accepted it."), &["S1"]).runs_on(&team.authority);
    let drafted = team.authority.app().draft_suggestion(wp, req_id).unwrap();
    let (reason, findings) = gap(drafted.outcome);
    assert_eq!(reason, "failed_checks");
    let named = DraftFinding { kind: "names_other_client", words: Some("Harbour Authority".to_owned()) };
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
    unblock_all_gates(&team, wp);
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
        authority.decide_suggestion(wp, suggestion_id, true).unwrap();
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
    unblock_all_gates(&team, wp);
    let released = authority.release_bid(wp).unwrap();
    assert_eq!(released.suggestions.iter().map(|s| s.state).collect::<Vec<_>>(), ["clause_replaced", "released"]);
    assert_eq!(released_text(authority, wp).matches(ANSWER).count(), 1);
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
        unblock_all_gates(&team, wp);
        let authority = team.authority.app();
        let outcome = authority.draft_suggestion(wp, req_id).unwrap().outcome;
        let DraftOutcome::Suggested { suggestion_id } = outcome else { panic!("expected a suggestion") };
        if accepted_before {
            authority.decide_suggestion(wp, suggestion_id, true).unwrap();
        }
        let app = team.authority.app_arc();
        let release = thread::spawn(move || app.release_bid(wp).unwrap());
        thread::sleep(Duration::from_millis(millis));
        let changed = if accepted_before {
            authority.take_back_suggestion(wp, suggestion_id).is_ok()
        } else {
            authority.decide_suggestion(wp, suggestion_id, true).is_ok()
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
    authority.attach_mode_a(Some(url), None, key);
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
