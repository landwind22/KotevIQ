//! What a search warns of before the words of a file are used again, and the decision of a person that lifts a warning
//! (UC-04, FR-13, FR-16, ADR-0092).
#![allow(clippy::unwrap_used, clippy::panic, reason = "a panic in a test is a failed assertion")]

mod common;

use std::path::Path;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use common::{NextTime, Pc, Team, gate, hse_section, index_files, make_ready, offer, open_tender, started_with};
use kotev_app::ports::{IdGenerator, PortResult};
use kotev_desktop::offers::Withheld;
use kotev_desktop::reminders::Addresses;
use kotev_desktop::reuse::Warnings;
use kotev_desktop::views::{AttachEvidenceInput, HeritageHitView};
use kotev_desktop::{App, ErrorCode, Platform};
use kotev_domain::ids::{Salt, Uuid7, WorkpackId};
use kotev_domain::tender::{EvidenceForm, TenderStatus};
use kotev_store::{NewChunk, Offer, OfferList, SourceFile};
use kotev_testkit::fakes::SeqIds;
use kotev_testkit::fixtures::{id, sha, text, ts};

fn past_bids(team: &Team, pc: &Pc, files: &[(&str, &str)]) {
    index_files(pc, &team.root.path().join("past-bids"), files);
}

fn hit(pc: &Pc, wp: WorkpackId, words: &str, file: &str) -> HeritageHitView {
    let hits = pc.app().heritage_search(wp, words).unwrap().hits;
    hits.into_iter().find(|hit| hit.title.as_str() == file).unwrap()
}

/// What a person sees: the warnings and whether the passage is held back.
fn warned(hit: &HeritageHitView) -> (Vec<String>, bool) {
    let flags = hit.flags.iter().map(|flag| format!("{flag:?}"));
    (flags.chain(hit.other_clients.iter().cloned()).collect(), hit.is_held)
}

fn told(warnings: &[&str], is_held: bool) -> (Vec<String>, bool) {
    (warnings.iter().map(|&warning| warning.to_owned()).collect(), is_held)
}

/// Allows the file of a passage with the warnings that the search shows.
fn allow(pc: &Pc, hit: &HeritageHitView) {
    let shown = Warnings { flags: hit.flags.clone(), clients: hit.other_clients.clone() };
    let reuse = pc.app().allow_reuse(hit.content_hash.clone(), Some(&shown)).unwrap();
    assert!(reuse.allowed.flags.is_superset(&shown.flags) && reuse.allowed.clients.is_superset(&shown.clients));
}

fn enter(team: &Team, names: &[&str], clients: &[&str]) {
    let list = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
    team.authority.app().set_organisation_names_view(list(names), list(clients)).unwrap();
}

/// The pass that each PC makes every minute.
fn pass(pc: &Pc) {
    pc.app().deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:00:00Z")).unwrap();
}

#[test]
fn fr_13_a_search_says_what_has_run_out_by_the_dates_that_the_passage_states() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    past_bids(
        &team,
        &team.hse_lead,
        &[
            ("ended.txt", "Fire training record, valid until 31 December 2026."),
            ("current.txt", "Fire training record, valid until 31 December 2027."),
            ("Fire certificate.txt", "Fire training record of the yard."),
            (
                "Yard certificate.txt",
                "Fire training record, issued on 12 March 2024, will not expire before March 2027.",
            ),
            (
                "Gate certificate.txt",
                "Fire training record, issued on 12 March 2024, will not expire before March 2026.",
            ),
            ("prices.txt", "Fire training costs USD 400 for each person."),
            ("plan.txt", "Fire training takes place in the yard. The last one was finished on 4 March 2021."),
            ("unreadable.txt", "Fire training record, valid until 05/06/2028."),
            ("year.txt", "Fire training record, valid until 2027."),
            ("over.txt", "Fire training record, valid until 30 June 2026. The insurance expired on 31 December 2026."),
            ("two.txt", "Fire training record, valid until 31 December 2026. The insurance expires on 30 June 2027."),
        ],
    );
    let told = |file: &str| {
        let hit = hit(&team.hse_lead, wp, "fire training", file);
        (hit.age, hit.expires_on.map(|day| day.to_string()))
    };
    assert_eq!(told("ended.txt"), (vec!["expired"], Some("2026-12-31".to_owned())));
    assert_eq!(told("current.txt"), (vec![], Some("2027-12-31".to_owned())));
    assert_eq!(told("Fire certificate.txt"), (vec!["old_certificate"], None), "it states no date");
    assert_eq!(told("Yard certificate.txt"), (vec![], None), "it holds, and nobody knows when it ends");
    assert_eq!(told("Gate certificate.txt"), (vec!["old_certificate"], None), "what it promised is over");
    assert_eq!(told("prices.txt"), (vec!["old_price"], None));
    assert_eq!(told("plan.txt"), (vec![], None), "a plan does not run out");
    assert_eq!(told("unreadable.txt"), (vec![], None), "nobody knows which month it is");
    assert_eq!(told("year.txt"), (vec![], Some("2027-12-31".to_owned())), "2027 ends with its last day");
    assert_eq!(
        told("two.txt"),
        (vec!["partly_expired"], Some("2027-06-30".to_owned())),
        "the next day that something ends"
    );
    assert_eq!(told("over.txt"), (vec!["expired"], Some("2026-12-31".to_owned())), "all of it is over");
}

/// An agreement says on its first page that it is confidential, and a search finds its last one.
#[test]
fn fr_16_a_file_with_a_privacy_flag_is_used_again_only_after_a_person_allowed_it() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let agreement = "This Non-Disclosure Agreement is made with Okpai Power.\u{c}ISO 45001 certificate HS-4471.";
    past_bids(&team, &team.bid_manager, &[("agreement.txt", agreement)]);
    let bid_manager = team.bid_manager.app();
    let req_id = gate(&team.hse_lead, hse_section());
    let found = || hit(&team.bid_manager, wp, "ISO 45001 certificate", "agreement.txt");
    let refused = || offer(&team, wp, req_id, "ISO 45001 certificate").unwrap_err().code;

    let content = found().content_hash;
    assert_eq!(warned(&found()), told(&["Confidential"], true));
    assert_eq!(refused(), ErrorCode::HeldBack);

    allow(&team.bid_manager, &found());
    assert_eq!(warned(&found()), told(&["Confidential"], false), "the flag stays in sight");
    assert_eq!(offer(&team, wp, req_id, "ISO 45001 certificate").unwrap().offers.len(), 1);

    assert_eq!(bid_manager.allow_reuse(content, None).unwrap().allowed, Warnings::default());
    assert_eq!(warned(&found()), told(&["Confidential"], true));
    let log = bid_manager.export_audit_log_json().unwrap();
    assert_eq!((log.matches("ReuseAllowed").count(), log.matches("ReuseHeldBack").count()), (1, 1));

    // The answer was about this content. Nobody read the next one.
    allow(&team.bid_manager, &found());
    past_bids(&team, &team.bid_manager, &[("agreement.txt", &format!("{agreement} Renewed."))]);
    assert_eq!(warned(&found()), told(&["Confidential"], true));
    let unknown = bid_manager.allow_reuse(kotev_testkit::fixtures::sha(9), Some(&Warnings::default())).unwrap_err();
    assert_eq!(unknown.code, ErrorCode::NotFound);
}

/// The Bid Manager offers a passage that names Okpai Power, which nobody entered as a client yet.
fn with_an_offer() -> (Team, WorkpackId) {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    past_bids(&team, &team.bid_manager, &[("plan.txt", "ISO 45001 certificate, used for Okpai Power.")]);
    offer(&team, wp, gate(&team.hse_lead, hse_section()), "ISO 45001 certificate").unwrap();
    (team, wp)
}

/// The Authority gets no passage of a file that was held back after it was offered, and gets it again with the file.
#[test]
fn fr_16_a_passage_that_was_offered_goes_and_comes_back_with_its_file() {
    let (team, wp) = with_an_offer();
    let offered = || {
        pass(&team.bid_manager);
        let own = team.bid_manager.app().offers(wp).unwrap().offers;
        let [own] = own.as_slice() else { panic!("one offer") };
        (own.withheld.is_some(), team.authority.app().offers(wp).unwrap().offers.len())
    };
    assert_eq!(offered(), (false, 1));
    enter(&team, &[], &["Okpai Power"]);
    assert_eq!(offered(), (true, 0), "the Authority entered a client after the offer");

    let found = hit(&team.bid_manager, wp, "ISO 45001 certificate", "plan.txt");
    assert_eq!(warned(&found), told(&["Okpai Power"], true));
    allow(&team.bid_manager, &found);
    assert_eq!(team.authority.app().offers(wp).unwrap().offers.len(), 1, "at once, and not at the next pass");
    team.bid_manager.app().allow_reuse(found.content_hash, None).unwrap();
    assert_eq!(team.authority.app().offers(wp).unwrap().offers.len(), 0);
}

/// The Bid Manager's PC is off, so only the Authority's knows the new client. The Bid Manager holds the file and decides.
#[test]
fn fr_16_the_authoritys_pc_also_holds_back_an_offered_passage_that_names_a_client() {
    let (team, wp) = with_an_offer();
    let withheld = || {
        let offers = team.authority.app().offers(wp).unwrap().offers;
        offers.into_iter().map(|offer| offer.withheld).collect::<Vec<_>>()
    };
    assert_eq!(withheld(), [None]);
    enter(&team, &[], &["Okpai Power"]);
    assert_eq!(withheld(), [Some(Withheld::NamesClient)]);
    pass(&team.bid_manager);
    assert_eq!(withheld(), [], "the Bid Manager's PC took it back");
    allow(&team.bid_manager, &hit(&team.bid_manager, wp, "ISO 45001 certificate", "plan.txt"));
    assert_eq!(withheld(), [None], "the Bid Manager was told of this client");
}

/// The Bid Manager's PC has the passage and no longer its document, so nobody can look at the file again.
#[test]
fn fr_16_an_offered_passage_whose_file_left_the_index_goes_back_when_it_names_a_client_entered_since() {
    let (team, wp) = with_an_offer();
    let bid_manager = team.bid_manager.app();
    bid_manager.wipe_heritage_index().unwrap();
    let shown = || (bid_manager.offers(wp).unwrap().offers, team.authority.app().offers(wp).unwrap().offers.len());
    pass(&team.bid_manager);
    let (own, sent) = shown();
    assert_eq!((own[0].withheld, sent), (None, 1));
    enter(&team, &[], &["Okpai Power"]);
    pass(&team.bid_manager);
    let (own, sent) = shown();
    assert_eq!((own[0].withheld, sent), (Some(Withheld::HeldHere), 0));
}

/// The Authority has the same document under a name that says more, and this PC asks its own person.
#[test]
fn fr_16_an_offered_passage_waits_while_the_authoritys_pc_holds_the_same_document_back() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let words = "ISO 45001 certificate of the yard.";
    past_bids(&team, &team.bid_manager, &[("scan.txt", words)]);
    offer(&team, wp, gate(&team.hse_lead, hse_section()), "ISO 45001 certificate").unwrap();
    let withheld = || team.authority.app().offers(wp).unwrap().offers[0].withheld;
    assert_eq!(withheld(), None);
    index_files(&team.authority, &team.root.path().join("contracts"), &[("Contract with the yard.txt", words)]);
    assert_eq!(withheld(), Some(Withheld::HeldHere));
    allow(&team.authority, &hit(&team.authority, wp, "ISO 45001 certificate", "Contract with the yard.txt"));
    assert_eq!(withheld(), None);
}

/// The Bid Manager holds a file back away from the office. The window has to say that the Authority still has the words.
#[test]
fn fr_16_a_file_that_is_held_back_without_the_shared_folder_says_that_the_authority_does_not_know() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    past_bids(&team, &team.bid_manager, &[("agreement.txt", "Non-Disclosure Agreement. ISO 45001 certificate.")]);
    let found = || hit(&team.bid_manager, wp, "ISO 45001 certificate", "agreement.txt");
    allow(&team.bid_manager, &found());
    offer(&team, wp, gate(&team.hse_lead, hse_section()), "ISO 45001 certificate").unwrap();
    let away = team.root.path().join("away");
    std::fs::rename(&team.workpack_dir, &away).unwrap();
    team.bid_manager.app().allow_reuse(found().content_hash, None).unwrap();
    let view = || team.bid_manager.app().offers(wp).unwrap();
    assert_eq!((view().unsent, view().offers[0].withheld), (true, Some(Withheld::HeldHere)));
    std::fs::rename(&away, &team.workpack_dir).unwrap();
    pass(&team.bid_manager);
    assert_eq!((view().unsent, view().offers[0].withheld), (false, Some(Withheld::HeldHere)));
    assert_eq!(team.authority.app().offers(wp).unwrap().offers, Vec::new());
}

/// A copy under another name is the same text. A person who allows one of them allows the content.
#[test]
fn fr_16_copies_of_one_file_are_judged_alike_whatever_their_names_are() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let words = "ISO 45001 certificate of the yard.";
    past_bids(&team, &team.bid_manager, &[("scan.txt", words), ("Contract with the yard.txt", words)]);
    let found = |file: &str| hit(&team.bid_manager, wp, "ISO 45001 certificate", file);
    let both = || ["scan.txt", "Contract with the yard.txt"].map(|file| warned(&found(file)));
    assert_eq!(both(), [told(&["PastClientMaterial"], true), told(&["PastClientMaterial"], true)]);
    let req_id = gate(&team.hse_lead, hse_section());
    assert_eq!(offer(&team, wp, req_id, "ISO 45001 certificate").unwrap_err().code, ErrorCode::HeldBack);
    allow(&team.bid_manager, &found("scan.txt"));
    assert_eq!(both(), [told(&["PastClientMaterial"], false), told(&["PastClientMaterial"], false)]);
}

/// The name of the ZIP file says nothing of the contract in it.
#[test]
fn fr_16_a_contract_in_a_zip_file_is_material_of_a_client() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let index = |n: u64, inside: &str| {
        let content = sha(u8::try_from(n).unwrap());
        let file = SourceFile {
            file_id: id(n),
            folder_id: id(991),
            path: Path::new("/past-bids/2024.zip"),
            sha256: &content,
            size: 1,
            modified_at: ts("2027-02-01T08:00:00Z"),
            margins: "",
        };
        let [plan, inside] = ["Plan.docx", inside].map(|name| [name.to_owned()]);
        let passage = |heading_path, text| NewChunk {
            page: None,
            heading_path,
            text,
            goes_on: false,
            ocr_used: false,
            ocr_confidence: None,
            embedding: None,
        };
        let passages = [passage(&plan, "Hot work permits."), passage(&inside, "The rates of the yard.")];
        team.hse_lead.app().index_local_file(&file, &passages).unwrap();
        warned(&hit(&team.hse_lead, wp, "hot work permits", "2024.zip"))
    };
    assert_eq!(index(41, "Rates.docx"), told(&[], false));
    assert_eq!(index(42, "Contract with Okpai.docx"), told(&["PastClientMaterial"], true));
    assert_eq!(index(43, "Contract documents/HSE plan.docx"), told(&[], false), "a folder is no document");
}

/// "Okpai Power Ltd" and "Okpai Power" are one client, and French writes "d'avis" where nobody means "Davis".
#[test]
fn fr_16_a_client_is_one_client_in_every_spelling_and_no_word_with_an_elision() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let words = "Hot work permits for Okpai Power Ltd. Sauf erreur d'avis, tout est en ordre.";
    past_bids(&team, &team.hse_lead, &[("permits.txt", words)]);
    let found = || {
        pass(&team.hse_lead);
        hit(&team.hse_lead, wp, "hot work permits", "permits.txt")
    };
    enter(&team, &["Kestrel Marine"], &["Davis"]);
    assert_eq!(warned(&found()), told(&[], false));
    enter(&team, &["Kestrel Marine"], &["Okpai Power Ltd"]);
    allow(&team.hse_lead, &found());
    enter(&team, &["Kestrel Marine"], &["Okpai Power"]);
    assert_eq!(warned(&found()), told(&["Okpai Power Ltd"], false), "in the words that the person was told");
}

/// Both spellings can be on the list. A person who allows one passage of the file has answered for the other one too.
#[test]
fn fr_16_two_spellings_of_a_client_on_the_list_are_one_question() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let filler = "The crew keeps the records of the yard. ".repeat(29);
    let words = format!("Hot work permits for Loreal.\n\n{filler}\n\nCrane permits for l'oreal.");
    past_bids(&team, &team.hse_lead, &[("permits.txt", &words)]);
    enter(&team, &["Kestrel Marine"], &["Loreal", "L'Oreal"]);
    pass(&team.hse_lead);
    let both = || {
        let hits = team.hse_lead.app().heritage_search(wp, "permits").unwrap().hits;
        hits.iter().map(warned).collect::<Vec<_>>()
    };
    assert_eq!(both(), [told(&["Loreal"], true), told(&["Loreal"], true)]);
    allow(&team.hse_lead, &hit(&team.hse_lead, wp, "permits", "permits.txt"));
    assert_eq!(both(), [told(&["Loreal"], false), told(&["Loreal"], false)]);
}

/// A copy that was indexed since the offer says in its name that the text is a contract. The Bid Manager takes the offer
/// back before the next pass has looked at it again.
#[test]
fn fr_16_an_offer_that_is_taken_back_is_looked_at_once_more() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let words = "ISO 45001 certificate of the yard.";
    past_bids(&team, &team.bid_manager, &[("scan.txt", words)]);
    offer(&team, wp, gate(&team.hse_lead, hse_section()), "ISO 45001 certificate").unwrap();
    let bid_manager = team.bid_manager.app();
    let offer_id = bid_manager.offers(wp).unwrap().offers[0].offer_id;
    past_bids(&team, &team.bid_manager, &[("scan.txt", words), ("Contract with the yard.txt", words)]);
    bid_manager.withdraw_offer(wp, offer_id).unwrap();
    assert_eq!(bid_manager.offers(wp).unwrap().offers, []);
    let told = || {
        pass(&team.authority);
        let list = team.authority.store().offers_for_tender(wp).unwrap().remove(0);
        (list.offers.len(), list.held)
    };
    assert_eq!(told(), (0, [offer_id].into()), "nobody allowed these words");
    // The Authority can have accepted a text from it. That one is free again with the file.
    allow(&team.bid_manager, &hit(&team.bid_manager, wp, "ISO 45001 certificate", "scan.txt"));
    assert_eq!(told(), (0, [].into()));
    assert_eq!(bid_manager.offers(wp).unwrap().offers, []);
    let content = hit(&team.bid_manager, wp, "ISO 45001 certificate", "scan.txt").content_hash;
    bid_manager.allow_reuse(content, None).unwrap();
    assert_eq!(told(), (0, [offer_id].into()), "a person holds the file back after the offer was taken back");
}

/// The same words stand in a second file that nobody holds back. The list has its hundred offers, and the Authority's PC
/// takes no longer one.
#[test]
fn fr_16_an_offer_that_was_taken_back_is_offered_again_from_another_file_when_the_list_has_room() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let words = "ISO 45001 certificate of the yard.";
    let (scan, copy) = (format!("{words}\u{c}The first scan."), format!("{words}\u{c}The second scan."));
    past_bids(&team, &team.bid_manager, &[("scan.txt", &scan)]);
    let req_id = gate(&team.hse_lead, hse_section());
    offer(&team, wp, req_id, "ISO 45001 certificate").unwrap();
    let (bid_manager, store) = (team.bid_manager.app(), team.bid_manager.store());
    let offer_id = bid_manager.offers(wp).unwrap().offers[0].offer_id;
    let files = [("scan.txt", scan.as_str()), ("Contract with the yard.txt", &scan), ("copy.txt", &copy)];
    past_bids(&team, &team.bid_manager, &files);
    bid_manager.withdraw_offer(wp, offer_id).unwrap();
    let mut list = store.offers_for_tender(wp).unwrap().remove(0);
    let with_room = list.clone();
    assert_eq!((list.offers.len(), list.offers[0].is_withdrawn), (1, true));
    let other = |n: u64| Offer {
        offer_id: id(8_000 + n),
        is_withdrawn: false,
        passage: text(&format!("Page {n}")),
        ..with_room.offers[0].clone()
    };
    list.offers.extend((0..100).map(other));
    list.written_at = ts("2027-06-01T00:00:00Z");
    store.keep_offers(&list).unwrap();
    let found = hit(&team.bid_manager, wp, "ISO 45001 certificate", "copy.txt");
    let again = || bid_manager.offer_passage(wp, req_id, &found.content_hash, &found.passage_hash, None);
    assert_eq!(again().unwrap_err().code, ErrorCode::Refused);

    store.keep_offers(&OfferList { written_at: ts("2027-06-02T00:00:00Z"), ..with_room }).unwrap();
    let offers = again().unwrap().offers;
    let [offer] = offers.as_slice() else { panic!("{offers:?}") };
    assert_eq!((offer.offer_id, &offer.note), (offer_id, &None), "the text that was accepted from it is free again");
}

/// A person holds the file back in the middle of an offer, after the file was looked at.
#[test]
fn fr_16_no_passage_is_offered_from_a_file_that_is_held_back_meanwhile() {
    let mut team = Team::enrolled();
    let wp = open_tender(&team);
    past_bids(&team, &team.bid_manager, &[("Contract with the yard.txt", "ISO 45001 certificate of the yard.")]);
    let req_id = gate(&team.hse_lead, hse_section());
    let found = hit(&team.bid_manager, wp, "ISO 45001 certificate", "Contract with the yard.txt");
    allow(&team.bid_manager, &found);
    team.bid_manager.app = None;
    let clock = NextTime::at("2027-02-01T12:00:00Z");
    let app = started_with(&team.bid_manager, &clock);
    let (window, content) = (app.clone(), found.content_hash.clone());
    clock.then(move || _ = window.allow_reuse(content, None).unwrap());
    let refused = app.offer_passage(wp, req_id, &found.content_hash, &found.passage_hash, None);
    assert!(clock.is_done());
    assert_eq!(refused.unwrap_err().code, ErrorCode::HeldBack);
    assert_eq!(app.offers(wp).unwrap().offers, []);
}

/// The list has room for so many offers that were taken back. None is dropped while its file is held back: a bid could be
/// released with words that nobody allowed.
#[test]
fn fr_16_a_list_that_is_full_of_held_offers_refuses_to_take_one_more_back() {
    let (team, wp) = with_an_offer();
    let (bid_manager, store) = (team.bid_manager.app(), team.bid_manager.store());
    enter(&team, &[], &["Okpai Power"]);
    pass(&team.bid_manager);
    let mut list = store.offers_for_tender(wp).unwrap().remove(0);
    let offered = list.offers[0].clone();
    let withdrawn = (0..900).map(|n| Offer { offer_id: id(7_000 + n), is_withdrawn: true, ..offered.clone() });
    list.offers.extend(withdrawn);
    list.written_at = ts("2027-06-01T00:00:00Z");
    store.keep_offers(&list).unwrap();
    let offer_id = offered.offer_id;
    assert_eq!(bid_manager.withdraw_offer(wp, offer_id).unwrap_err().code, ErrorCode::Refused);
    let kept = store.offers_for_tender(wp).unwrap().remove(0);
    assert_eq!((kept.offers.len(), kept.offers[0].is_withdrawn), (901, false));
    allow(&team.bid_manager, &hit(&team.bid_manager, wp, "ISO 45001 certificate", "plan.txt"));
    assert_eq!(bid_manager.withdraw_offer(wp, offer_id).unwrap().offers, []);
    let kept = store.offers_for_tender(wp).unwrap().remove(0).offers;
    let ends = (kept.first().unwrap().offer_id, kept.last().unwrap().offer_id);
    assert_eq!((kept.len(), ends), (900, (id(7_001), offer_id)), "the first one that was taken back goes");
}

#[test]
fn fr_16_a_file_that_is_held_back_is_no_evidence() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    past_bids(&team, &team.hse_lead, &[("team.txt", "ISO 45001 lead auditor. Passport No.: A01234567")]);
    let lead = team.hse_lead.app();
    lead.set_section_publishable_view(wp, hse_section(), true).unwrap();
    let found = hit(&team.hse_lead, wp, "ISO 45001", "team.txt");
    assert_eq!(warned(&found), told(&["IdentityDocument"], true));
    let attach = || {
        lead.attach_evidence(AttachEvidenceInput {
            tender_id: wp,
            req_id: gate(&team.hse_lead, hse_section()),
            content_hash: found.content_hash.clone(),
            form: EvidenceForm::WholeFile,
            doc_date: None,
            expires_on: None,
        })
    };
    assert_eq!(attach().unwrap_err().code, ErrorCode::HeldBack);
    allow(&team.hse_lead, &found);
    attach().unwrap();
}

/// A person holds the file back in the middle of the attachment. The answer comes once the evidence is in the tender, and
/// not between the look at the file and the attachment.
#[test]
fn fr_16_a_file_is_held_back_before_or_after_it_becomes_evidence_and_not_meanwhile() {
    let mut team = Team::enrolled();
    let wp = open_tender(&team);
    past_bids(&team, &team.hse_lead, &[("team.txt", "ISO 45001 lead auditor. Passport No.: A01234567")]);
    team.hse_lead.app().set_section_publishable_view(wp, hse_section(), true).unwrap();
    let found = hit(&team.hse_lead, wp, "ISO 45001", "team.txt");
    allow(&team.hse_lead, &found);
    let input = AttachEvidenceInput {
        tender_id: wp,
        req_id: gate(&team.hse_lead, hse_section()),
        content_hash: found.content_hash.clone(),
        form: EvidenceForm::WholeFile,
        doc_date: None,
        expires_on: None,
    };
    team.hse_lead.app = None;
    let clock = NextTime::at("2027-02-01T12:00:00Z");
    let lead = started_with(&team.hse_lead, &clock);
    let (tell, held) = mpsc::channel();
    let (hand_out, later) = mpsc::channel();
    let window = lead.clone();
    clock.then(move || {
        std::thread::spawn(move || tell.send(window.allow_reuse(found.content_hash, None).map(drop)));
        let at_once = held.recv_timeout(Duration::from_secs(1)).ok();
        hand_out.send((at_once, held)).unwrap();
    });
    lead.attach_evidence(input).unwrap();
    let (at_once, held) = later.recv().unwrap();
    assert_eq!(at_once, None);
    held.recv().unwrap().unwrap();
}

type Step = Box<dyn FnOnce() + Send>;

/// Takes the next step each time that an event asks for its salt. The event has passed its last check by then and is not
/// written yet.
struct BeforeEachEvent {
    ids: SeqIds,
    steps: Mutex<Vec<Step>>,
}

impl IdGenerator for BeforeEachEvent {
    fn next(&self) -> Uuid7 {
        self.ids.next()
    }

    fn salt(&self) -> PortResult<Salt> {
        let step = self.steps.lock().unwrap().pop();
        if let Some(does) = step {
            does();
        }
        self.ids.salt()
    }
}

/// The Authority enters a client in the window, or a pass takes in what the Bid Manager holds back. Whoever reads that
/// it is saved must not find a text released that it should have stopped.
#[test]
fn fr_16_what_holds_a_text_back_waits_for_an_approval_that_passed_its_last_look() {
    let enter_a_client: fn(&App, WorkpackId) =
        |app, _| drop(app.set_organisation_names_view(Vec::new(), vec!["Okpai Power".to_owned()]).unwrap());
    let take_in_the_offers: fn(&App, WorkpackId) = |app, wp| drop(app.offers(wp).unwrap());
    for (what, changes) in [("a client", enter_a_client), ("the offers", take_in_the_offers)] {
        let (mut team, wp) = with_an_offer();
        team.sync_all();
        make_ready(&team, wp);
        team.sync_all();
        team.authority.app = None;
        let ids = Arc::new(BeforeEachEvent { ids: SeqIds::from(9_000_000), steps: Mutex::default() });
        let platform = Platform { ids: ids.clone(), ..team.authority.platform() };
        let authority = Arc::new(App::open(&team.authority.config(), platform).unwrap());
        let (tell, done) = mpsc::channel();
        let (hand_out, later) = mpsc::channel();
        let window = authority.clone();
        let at_the_approval = move || {
            std::thread::spawn(move || {
                changes(&window, wp);
                tell.send(()).unwrap();
            });
            let at_once = done.recv_timeout(Duration::from_secs(1)).is_ok();
            hand_out.send((at_once, done)).unwrap();
        };
        // The round begins with an event of its own, and the approval is the next one.
        *ids.steps.lock().unwrap() = vec![Box::new(at_the_approval), Box::new(|| ())];
        assert_eq!(authority.release_bid(wp).unwrap().tender_status, TenderStatus::Approved);
        let (at_once, done) = later.recv().unwrap();
        assert!(!at_once, "{what}");
        done.recv_timeout(Duration::from_secs(60)).unwrap();
    }
}

/// Whoever attaches a list of references means to show the clients on it. No suggestion is drafted from it before.
#[test]
fn fr_16_a_list_of_references_is_evidence_although_it_names_a_client() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    past_bids(&team, &team.hse_lead, &[("references.txt", "Hot work permits for Okpai Power.")]);
    enter(&team, &["Kestrel Marine"], &["Okpai Power"]);
    pass(&team.hse_lead);
    let lead = team.hse_lead.app();
    lead.set_section_publishable_view(wp, hse_section(), true).unwrap();
    let found = hit(&team.hse_lead, wp, "hot work permits", "references.txt");
    assert_eq!((found.is_held, found.is_file_held), (true, false));
    let input = AttachEvidenceInput {
        tender_id: wp,
        req_id: gate(&team.hse_lead, hse_section()),
        content_hash: found.content_hash,
        form: EvidenceForm::WholeFile,
        doc_date: None,
        expires_on: None,
    };
    lead.attach_evidence(input).unwrap();
}

/// A list of references names every client, and its other pages say nothing about them.
#[test]
fn fr_16_a_passage_that_names_another_client_is_held_back_and_the_rest_of_its_file_is_not() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let references =
        "Kestrel Marine: hot work permits for Okpai Power.\u{c}Kestrel Marine: hot work permits in the yard.";
    past_bids(&team, &team.hse_lead, &[("references.txt", references)]);
    let hits = || {
        pass(&team.hse_lead);
        team.hse_lead.app().heritage_search(wp, "hot work permits").unwrap().hits
    };
    let page = |n| hits().into_iter().find(|hit| hit.page.unwrap().get() == n).unwrap();
    let warned = || [1, 2].map(|n| (n, warned(&page(n))));
    enter(&team, &["Kestrel Marine"], &[]);
    assert_eq!(warned(), [(1, told(&[], false)), (2, told(&[], false))]);
    enter(&team, &["Kestrel Marine"], &["Okpai Power"]);
    assert_eq!(warned(), [(1, told(&["Okpai Power"], true)), (2, told(&[], false))]);
    allow(&team.hse_lead, &page(1));
    assert_eq!(warned(), [(1, told(&["Okpai Power"], false)), (2, told(&[], false))]);

    // Whoever allowed it was told of one client. The next one is another question.
    enter(&team, &["Kestrel Marine"], &["Okpai Power", "The Yard"]);
    assert_eq!(warned(), [(1, told(&["Okpai Power"], false)), (2, told(&["The Yard"], true))]);
    allow(&team.hse_lead, &page(2));
    assert_eq!(warned(), [(1, told(&["Okpai Power"], false)), (2, told(&["The Yard"], false))]);
}

#[test]
fn fr_16_the_buyer_of_a_tender_is_not_another_client_in_that_tender() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let permits = "Hot work permits for the National Energy Authority. The NEA renewed them.";
    past_bids(&team, &team.hse_lead, &[("permits.txt", permits)]);
    enter(&team, &["Kestrel Marine"], &["National Energy Authority", "NEA"]);
    pass(&team.hse_lead);
    assert_eq!(warned(&hit(&team.hse_lead, wp, "hot work permits", "permits.txt")), told(&[], false));
}

#[test]
fn fr_13_heritage_search_marks_older_policy_version_as_superseded() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let root = team.root.path().join("past-bids");
    for sub in ["2023", "2025", "other"] {
        std::fs::create_dir_all(root.join(sub)).unwrap();
    }
    index_files(
        &team.hse_lead,
        &root,
        &[
            (
                "2023/HSE Policy.txt",
                "Kestrel Marine HSE Policy dated 10 January 2023. Legacy fire drill rules and hot work permits.",
            ),
            ("2025/HSE Policy.txt", "Kestrel Marine HSE Policy dated 15 March 2025. Updated hot work permits."),
            ("HSE Policy 2022.txt", "Kestrel Marine hot work permits procedure."),
            ("other/HSE Policy 2026.txt", "Partner Co hot work permits policy dated 1 April 2026."),
            ("Drug and Alcohol Policy 2020.txt", "Kestrel Marine hot work permits fitness rule."),
        ],
    );
    enter(&team, &["Kestrel Marine"], &[]);
    pass(&team.hse_lead);

    let search = team.hse_lead.app().heritage_search(wp, "hot work permits").unwrap();
    let encoded = serde_json::to_string(&search).unwrap();
    assert!(!encoded.contains(&root.to_string_lossy().into_owned()), "C-19: paths must never leak in search view");

    let age_of = |file: &str| -> Vec<&'static str> {
        search.hits.iter().find(|hit| hit.title.as_str() == file).unwrap().age.clone()
    };
    let ages: Vec<_> = search.hits.iter().map(|hit| (hit.title.as_str(), hit.age.as_slice())).collect();
    assert!(
        search.hits.iter().any(|hit| {
            hit.title.as_str() == "HSE Policy.txt"
                && hit.excerpt.as_str().contains("Legacy fire drill")
                && hit.age.contains(&"superseded_policy")
        }),
        "2023 HSE Policy.txt should be flagged superseded: {ages:?}"
    );
    assert!(
        search.hits.iter().any(|hit| {
            hit.title.as_str() == "HSE Policy.txt"
                && hit.excerpt.as_str().contains("Updated hot work permits")
                && !hit.age.contains(&"superseded_policy")
        }),
        "2025 HSE Policy.txt must not be flagged superseded by Partner Co 2026: {ages:?}"
    );
    assert!(age_of("HSE Policy 2022.txt").contains(&"superseded_policy"), "{ages:?}");
    assert!(!age_of("Drug and Alcohol Policy 2020.txt").contains(&"superseded_policy"), "{ages:?}");

    let only_old = team.hse_lead.app().heritage_search(wp, "legacy fire drill").unwrap();
    assert_eq!(only_old.hits.len(), 1);
    assert!(only_old.hits[0].age.contains(&"superseded_policy"));
}
