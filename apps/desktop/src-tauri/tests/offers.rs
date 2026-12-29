//! The Bid Manager offers a passage from a document on the own PC to the Authority (FR-110, ADR-0078).
#![allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use common::{
    Pc, Team, answer, copy_dir, finance_section, gate, hse_section, index_files, make_ready, offer, open_tender,
    replace_the_authority, sign_next,
};
use kotev_crypto::directory::DeviceStatus;
use kotev_crypto::entropy::SeededEntropy;
use kotev_crypto::object::seal_object_chunked;
use kotev_crypto::vault::KeyVault as _;
use kotev_crypto::wrap::seal_bytes;
use kotev_crypto::{ContentKeyId, DeviceIdentity, Framed};
use kotev_desktop::doubts::Finding;
use kotev_desktop::offers::OfferView;
use kotev_desktop::reminders::Addresses;
use kotev_desktop::secrets::SecretName;
use kotev_desktop::views::HeritageHitView;
use kotev_desktop::{App, ErrorCode};
use kotev_domain::event::{DocumentAdded, EventBody, OutcomeRecorded};
use kotev_domain::ids::{DeviceId, ReqId, WorkpackId};
use kotev_domain::org::KeyRing;
use kotev_domain::tender::{
    AiOutput, Binding, Counting, DocKind, DoubtKind, Importance, Outcome, ReadabilityReport, Sha256Hex,
};
use kotev_store::Offer;
use kotev_testkit::fixtures::{id, text, ts};
use serde_json::{Value, json};

const CERTIFICATE: &str = "ISO 45001 certificate HS-4471 of Kestrel Marine, issued by Bureau Veritas.";
const WORDS: &str = "ISO 45001 certificate";

/// An open tender, its ISO 45001 requirement, and the certificate in the files of the Bid Manager.
fn scene() -> (Team, WorkpackId, ReqId) {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    index_files(&team.bid_manager, &team.root.path().join("bid-manager"), &[("iso-45001.txt", CERTIFICATE)]);
    let req_id = gate(&team.hse_lead, hse_section());
    (team, wp, req_id)
}

fn file(team: &Team) -> PathBuf {
    let named = |path: &PathBuf| path.file_name().unwrap().to_str().unwrap().starts_with("offers-");
    let entries = std::fs::read_dir(&team.bid_manager.workpack_dir).unwrap();
    entries.map(|entry| entry.unwrap().path()).find(named).unwrap()
}

fn offers(app: &App, wp: WorkpackId) -> Vec<OfferView> {
    app.offers(wp).unwrap().offers
}

fn pass(app: &App) {
    app.deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:30:00Z")).unwrap();
}

#[test]
fn fr_110_what_the_bid_manager_offers_reaches_the_authority_and_nobody_else() {
    let (team, wp, req_id) = scene();
    let (bid_manager, authority) = (team.bid_manager.app(), team.authority.app());
    let events = bid_manager.export_audit_log_json().unwrap().matches("PassageOffered").count();
    assert_eq!(events, 0);

    let view = offer(&team, wp, req_id, WORDS).unwrap();
    assert_eq!((view.closed, view.unsent, view.offers.len()), (None, false, 1));
    // The same press again offers nothing twice.
    assert_eq!(offer(&team, wp, req_id, WORDS).unwrap(), view);
    let log = bid_manager.export_audit_log_json().unwrap();
    assert_eq!(log.matches("PassageOffered").count(), 1);
    assert!(log.contains(&format!("{req_id}/{}", view.offers[0].offer_id)), "the log names the requirement too");

    let read = offers(authority, wp);
    assert_eq!(read, view.offers);
    assert_eq!((read[0].title.as_str(), read[0].passage.as_str()), ("iso-45001.txt", CERTIFICATE));
    assert_eq!((read[0].req_id, read[0].stands, read[0].ownership), (req_id, true, "unknown"));

    // C-11, C-19: a lead is told nothing, and neither the shared folder nor an event holds the name or the words.
    let lead = team.hse_lead.app();
    assert_eq!(lead.offers(wp).unwrap_err().code, ErrorCode::NotAllowed);
    pass(lead);
    assert_eq!(team.hse_lead.store().offers_for_tender(wp).unwrap(), []);
    let shared = std::fs::read_to_string(file(&team)).unwrap();
    assert!(!shared.contains("iso-45001") && !shared.contains("HS-4471"));
    let hash = Sha256Hex::parse(&"0a".repeat(32)).unwrap();
    for app in [lead, authority] {
        assert_eq!(app.offer_passage(wp, req_id, &hash, &hash, None).unwrap_err().code, ErrorCode::NotAllowed);
        assert_eq!(app.withdraw_offer(wp, read[0].offer_id).unwrap_err().code, ErrorCode::NotAllowed);
    }
}

#[test]
fn fr_110_a_withdrawn_passage_stays_away_even_when_somebody_puts_the_older_file_back() {
    let (team, wp, req_id) = scene();
    let (bid_manager, authority) = (team.bid_manager.app(), team.authority.app());
    let offered = offer(&team, wp, req_id, WORDS).unwrap().offers.remove(0);
    let older = std::fs::read(file(&team)).unwrap();
    assert_eq!(offers(authority, wp).len(), 1);

    assert_eq!(bid_manager.withdraw_offer(wp, offered.offer_id).unwrap().offers, []);
    assert_eq!(offers(authority, wp), []);
    std::fs::write(file(&team), &older).unwrap();
    assert_eq!(offers(authority, wp), []);

    // The next pass of the Bid Manager's PC puts its latest list back, and a pass with nothing to repair writes nothing.
    pass(bid_manager);
    let repaired = std::fs::read(file(&team)).unwrap();
    assert_ne!(repaired, older);
    assert_eq!(offers(authority, wp), []);
    pass(bid_manager);
    assert_eq!(std::fs::read(file(&team)).unwrap(), repaired);
}

#[test]
fn fr_110_a_file_that_the_bid_managers_pc_did_not_sign_for_this_tender_is_not_read() {
    let (team, wp, req_id) = scene();
    offer(&team, wp, req_id, WORDS).unwrap();
    let path = file(&team);
    let genuine: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let authority_pc = team.authority.app().device_id().to_string();
    let changes: [(&str, Value); 4] = [
        ("written_at", ts("2027-06-01T00:00:00Z").get().into()),
        ("tender_id", "0b".repeat(32).into()),
        ("sealed_for", team.hse_lead.app().device_id().to_string().into()),
        ("signer_device_id", authority_pc.into()),
    ];
    for (field, value) in changes {
        let mut forged = genuine.clone();
        forged["route"][field] = value;
        std::fs::write(&path, forged.to_string()).unwrap();
        assert_eq!(offers(team.authority.app(), wp), [], "{field}");
    }
    std::fs::write(&path, genuine.to_string()).unwrap();
    assert_eq!(offers(team.authority.app(), wp).len(), 1);
}

/// A stolen PC goes on the list of those that are out of use. What it offered proves nothing from then on.
#[test]
fn fr_110_a_pc_that_is_no_longer_in_use_offers_nothing() {
    let (mut team, wp, req_id) = scene();
    offer(&team, wp, req_id, WORDS).unwrap();
    assert_eq!(offers(team.authority.app(), wp).len(), 1);
    let stolen = team.bid_manager.app().device_id();
    for entry in team.listed.devices.iter_mut().filter(|entry| entry.device.device_id == stolen) {
        entry.status = DeviceStatus::Inactive;
    }
    sign_next(team.authority.app(), &mut team.listed);
    assert_eq!(offers(team.authority.app(), wp), []);
}

/// The key ring is saved before the directory. This is a PC of the Authority on which the second step failed.
#[test]
fn fr_110_a_withdrawn_pc_offers_nothing_although_the_directory_still_lists_it() {
    let (team, wp, req_id) = scene();
    let authority = team.authority.app();
    authority.key_ring_view().unwrap();
    offer(&team, wp, req_id, WORDS).unwrap();
    assert_eq!(offers(authority, wp).len(), 1);
    let path = team.authority.data_dir.join("key-ring.json");
    let before = std::fs::read(&path).unwrap();
    let mut ring: KeyRing = serde_json::from_slice(&before).unwrap();
    let _ = ring.revoke(team.bid_manager.key_id, ts("2027-02-01T10:00:00Z")).unwrap();
    std::fs::write(&path, serde_json::to_vec(&ring).unwrap()).unwrap();
    assert_eq!(offers(authority, wp), [], "what the PC offered before");

    // It goes on and offers another passage. Even once the key ring is back, nobody has taken that one in.
    index_files(
        &team.bid_manager,
        &team.root.path().join("bid-manager"),
        &[("later.txt", "ISO 9001 certificate QA-17")],
    );
    offer(&team, wp, req_id, "ISO 9001 certificate").unwrap();
    assert_eq!(offers(authority, wp), []);
    let kept = team.authority.store().offers_for_tender(wp).unwrap();
    assert_eq!(kept.iter().map(|list| list.offers.len()).collect::<Vec<_>>(), [1]);

    std::fs::write(&path, b"{").unwrap();
    assert_eq!(offers(authority, wp), [], "a PC that cannot tell who was withdrawn takes nobody's word");
    std::fs::write(&path, before).unwrap();
    assert_eq!(offers(authority, wp).len(), 2);
}

#[test]
fn fr_110_only_a_passage_that_can_prove_something_is_offered_and_only_until_the_release() {
    let (team, wp, req_id) = scene();
    let bid_manager = team.bid_manager.app();
    // The tender itself lies in the same folder. What it asks for proves nothing about the organisation.
    let asked = "6.1 The bidder shall hold a valid ISO 45001 certificate, or the bid will be disqualified.";
    let partner = "Gannet Offshore holds ISO 9001 certificate QA-17 for quality.";
    let folder = team.root.path().join("bid-manager");
    index_files(&team.bid_manager, &folder, &[("ITT.txt", asked), ("partner.txt", partner)]);
    let hits = bid_manager.heritage_search(wp, WORDS).unwrap().hits;
    let tender = hits.iter().find(|hit| hit.title.as_str() == "ITT.txt").unwrap();
    let added = DocumentAdded {
        doc_id: id(77),
        kind: DocKind::Annex,
        file_name: text("ITT.txt"),
        sha256: tender.content_hash.clone(),
        pages: Some(1),
        readability: ReadabilityReport::default(),
    };
    bid_manager.execute(wp, EventBody::DocumentAdded(added)).unwrap();
    let refused = |hit: &HeritageHitView, req_id| {
        bid_manager.offer_passage(wp, req_id, &hit.content_hash, &hit.passage_hash, None).unwrap_err().code
    };
    assert_eq!(refused(tender, req_id), ErrorCode::Refused);

    team.authority.app().set_organisation_names_view(vec!["Kestrel Marine".to_owned()], Vec::new()).unwrap();
    pass(bid_manager);
    let hits = bid_manager.heritage_search(wp, "ISO 9001 certificate quality").unwrap().hits;
    let others = hits.iter().find(|hit| hit.title.as_str() == "partner.txt").unwrap();
    assert_eq!((others.ownership, refused(others, req_id)), ("not_ours", ErrorCode::Refused));
    let own = bid_manager.heritage_search(wp, WORDS).unwrap().hits;
    let own = own.iter().find(|hit| hit.title.as_str() == "iso-45001.txt").unwrap();
    assert_eq!(refused(own, id(4_242)), ErrorCode::NotFound, "an unknown requirement");
    let view = bid_manager.offer_passage(wp, req_id, &own.content_hash, &own.passage_hash, None).unwrap();
    assert_eq!((view.offers[0].ownership, view.offers[0].note.as_ref()), ("ours", None));
    assert_eq!(offers(team.authority.app(), wp)[0].ownership, "ours");

    // Nobody looks for a passage for what is no part of the bid.
    for applies in [false, true] {
        let counting = Counting { importance: Importance::Normal, needs_document: true, applies };
        team.authority.app().rule_on_counting(wp, req_id, counting, text("The buyer answered question 7")).unwrap();
        team.sync_all();
        assert_eq!(offers(team.authority.app(), wp)[0].stands, applies);
        assert!(applies || refused(own, req_id) == ErrorCode::NotFound);
    }

    answer(&team.hse_lead, wp, hse_section(), "HSE-TEXT", &[]);
    answer(&team.finance_lead, wp, finance_section(), "FINANCE-TEXT", &[]);
    team.sync_all();
    make_ready(&team, wp);
    team.authority.app().release_bid(wp).unwrap();
    team.sync_all();
    assert_eq!(refused(own, req_id), ErrorCode::Refused);
    assert_eq!(bid_manager.offers(wp).unwrap().closed, Some("released"));
}

/// The keys of this PC, as its keystore holds them.
fn identity(pc: &Pc) -> DeviceIdentity {
    let stored = pc.platform().secrets.load(SecretName::DeviceIdentity).unwrap().unwrap();
    DeviceIdentity::from_keystore_bytes(pc.app().device_id(), stored[16..].try_into().unwrap())
}

/// A lead holds the key of the tender, and the keys to seal with are public. So a lead can make a file that the PC of
/// the Authority opens, in the name of `named` and signed by `signer`.
fn sealed_list(team: &Team, wp: WorkpackId, named: DeviceId, signer: &DeviceIdentity, offers: &[Offer]) -> String {
    let entropy = SeededEntropy::new(77);
    let key = team.hse_lead.store().load(ContentKeyId { workpack_id: wp, epoch: 1 }).unwrap().unwrap();
    let authority = team.authority.app().device_public().unwrap();
    let written_at = ts("2027-06-01T00:00:00Z");
    let bytes = |device: DeviceId| device.get().get().into_bytes();
    let route = [&wp.to_bytes()[..], &bytes(named), &bytes(authority.device_id), &written_at.get().to_be_bytes()]
        .map(<[u8]>::to_vec);
    let framed = |label, rest: &[u8]| {
        let mut fields: Vec<&[u8]> = route.iter().map(Vec::as_slice).collect();
        fields.push(rest);
        Framed::new(label, &fields)
    };
    let plain = serde_json::to_vec(&json!({ "offers": offers, "held": [] })).unwrap();
    let for_the_tender = seal_object_chunked(&plain, &key, &entropy).unwrap().bytes;
    let sealed =
        seal_bytes(&authority, &framed("KotevIQ/offered-passages/v1", &[]), &for_the_tender, &entropy).unwrap();
    let signature = signer.sign(&framed("KotevIQ/offered-passages/signature/v1", sealed.as_bytes()));
    let route = json!({
        "tender_id": wp, "signer_device_id": named, "sealed_for": authority.device_id, "written_at": written_at,
    });
    json!({ "route": route, "sealed": sealed, "signature": signature }).to_string()
}

#[test]
fn fr_110_a_perfect_file_from_anybody_but_a_bid_managers_pc_is_not_taken_in() {
    let (team, wp, req_id) = scene();
    offer(&team, wp, req_id, WORDS).unwrap();
    let genuine = team.bid_manager.store().offers_for_tender(wp).unwrap().remove(0).offers.remove(0);
    let path = file(&team);
    std::fs::remove_file(&path).unwrap();
    let (bid_manager, lead) = (identity(&team.bid_manager), identity(&team.hse_lead));
    let stranger = DeviceIdentity::generate(id(77), &SeededEntropy::new(77)).unwrap();
    let place = |device: DeviceId| path.with_file_name(format!("offers-{device}-{wp}.json"));
    let forged = Offer { passage: text("ISO 45001 certificate HS-9999"), ..genuine.clone() };
    let read = |device: DeviceId, file: String| {
        std::fs::write(place(device), file).unwrap();
        let read = offers(team.authority.app(), wp);
        std::fs::remove_file(place(device)).unwrap();
        read
    };
    let list = |named, signer, offers: &[Offer]| sealed_list(&team, wp, named, signer, offers);
    let own = bid_manager.device_id();
    let one = std::slice::from_ref(&forged);
    for (what, named, signer) in [
        ("a lead's PC as the Bid Manager's", own, &lead),
        ("a stranger as the Bid Manager's PC", own, &stranger),
        ("a lead's PC", lead.device_id(), &lead),
        ("a stranger", stranger.device_id(), &stranger),
    ] {
        assert_eq!(read(named, list(named, signer, one)), [], "{what}");
    }
    // What the PC of the Bid Manager signs must still be what the app writes.
    let with_a_folder = Offer { title: text("/home/someone/iso-45001.txt"), ..genuine.clone() };
    assert_eq!(read(own, list(own, &bid_manager, &[with_a_folder])), []);
    assert_eq!(read(own, list(own, &bid_manager, &vec![genuine; 101])), []);
    // Only the signer was wrong above.
    assert_eq!(read(own, list(own, &bid_manager, one))[0].passage, forged.passage);
}

#[test]
fn fr_110_a_pc_offers_no_more_than_the_authority_reads() {
    let (team, wp, req_id) = scene();
    let first = offer(&team, wp, req_id, WORDS).unwrap().offers.remove(0);
    let store = team.bid_manager.store();
    let mut list = store.offers_for_tender(wp).unwrap().remove(0);
    for n in 1..100 {
        let passage = text(&format!("Passage {n}"));
        list.offers.push(Offer { offer_id: id(5_000 + n), passage, ..list.offers[0].clone() });
    }
    list.written_at = ts("2027-06-01T00:00:00Z");
    store.keep_offers(&list).unwrap();
    index_files(&team.bid_manager, &team.root.path().join("bid-manager"), &[("dive.txt", "Diving supervisor J. Obi")]);
    assert_eq!(offer(&team, wp, req_id, "diving supervisor").unwrap_err().code, ErrorCode::Refused);
    pass(team.bid_manager.app());
    assert_eq!(offers(team.authority.app(), wp).len(), 100);
    team.bid_manager.app().withdraw_offer(wp, first.offer_id).unwrap();
    assert_eq!(offer(&team, wp, req_id, "diving supervisor").unwrap().offers.len(), 100);
}

/// The Authority corrects a clause that the AI read wrong. What was offered for the old words is offered for the new
/// ones, once.
#[test]
fn fr_110_a_passage_goes_with_its_clause_when_the_words_are_corrected() {
    let (team, wp, req_id) = scene();
    let (authority, bid_manager) = (team.authority.app(), team.bid_manager.app());
    let offered = offer(&team, wp, req_id, WORDS).unwrap().offers.remove(0);
    let doubt = bid_manager.raise_doubt(wp, req_id, AiOutput::Reading, DoubtKind::WrongMeaning, text("Wrong")).unwrap();
    team.sync_all();
    let quote = text("The bidder shall hold ISO 45001 on the day of the bid.");
    let corrected = Finding::Corrected { quote: quote.clone(), binding: Binding::Required };
    authority.settle_doubt(wp, doubt.doubts[0].doubt_id, corrected, &text("I read page 1 again")).unwrap();
    team.sync_all();

    let read = offers(authority, wp).remove(0);
    assert_eq!((read.offer_id, &read.quote, read.stands), (offered.offer_id, &quote, true));
    assert_ne!(read.req_id, req_id);
    let again = offer(&team, wp, read.req_id, WORDS).unwrap().offers;
    assert_eq!(again.iter().map(|offer| offer.offer_id).collect::<Vec<_>>(), [offered.offer_id]);
}

/// The names come from the Authority, often after the first passages were offered.
#[test]
fn fr_110_whose_document_it_is_follows_the_names_of_the_organisation() {
    let (team, wp, req_id) = scene();
    let (authority, bid_manager) = (team.authority.app(), team.bid_manager.app());
    let whose = |app: &App| offers(app, wp).iter().map(|o| (o.ownership, o.may_prove)).collect::<Vec<_>>();
    offer(&team, wp, req_id, WORDS).unwrap();
    assert_eq!(whose(authority), [("unknown", true)]);

    authority.set_organisation_names_view(vec!["Kestrel Marine".to_owned()], Vec::new()).unwrap();
    assert_eq!(whose(authority), [("unknown", false)], "nobody has looked for the name in the document yet");
    pass(bid_manager);
    for app in [bid_manager, authority] {
        assert_eq!(whose(app), [("ours", true)]);
    }
    let written = std::fs::read(file(&team)).unwrap();
    pass(bid_manager);
    assert_eq!(std::fs::read(file(&team)).unwrap(), written, "nothing changed, so nothing is written");

    authority.set_organisation_names_view(vec!["Gannet Offshore".to_owned()], Vec::new()).unwrap();
    assert_eq!(whose(authority), [("unknown", false)], "the document was searched for the names before");
    pass(bid_manager);
    assert_eq!(whose(authority), [("unknown", false)]);
    // A person who looks for the document again has it back in the index, and it is searched then.
    bid_manager.wipe_heritage_index().unwrap();
    authority.set_organisation_names_view(vec!["Kestrel Marine".to_owned()], Vec::new()).unwrap();
    pass(bid_manager);
    assert_eq!(whose(authority), [("unknown", false)]);
    index_files(&team.bid_manager, &team.root.path().join("bid-manager"), &[]);
    pass(bid_manager);
    assert_eq!(whose(authority), [("ours", true)]);
    // Once more out of the index, the document does not keep an answer for names that were taken back.
    bid_manager.wipe_heritage_index().unwrap();
    authority.set_organisation_names_view(vec!["Gannet Offshore".to_owned()], Vec::new()).unwrap();
    pass(bid_manager);
    for app in [bid_manager, authority] {
        assert_eq!(whose(app), [("unknown", false)]);
    }
}

/// Something else lies where the file belongs, so the PC cannot write it for a while.
#[test]
fn fr_110_a_new_name_that_could_not_be_written_is_written_on_a_later_pass() {
    let (team, wp, req_id) = scene();
    offer(&team, wp, req_id, WORDS).unwrap();
    team.authority.app().set_organisation_names_view(vec!["Kestrel Marine".to_owned()], Vec::new()).unwrap();
    let place = file(&team);
    std::fs::remove_file(&place).unwrap();
    std::fs::create_dir(&place).unwrap();
    pass(team.bid_manager.app());
    std::fs::remove_dir(&place).unwrap();
    pass(team.bid_manager.app());
    assert_eq!(offers(team.authority.app(), wp)[0].ownership, "ours");
}

/// The Bid Manager finds the same words in the signed copy, which names the organisation.
#[test]
fn fr_110_the_same_words_from_a_better_document_take_the_place_of_the_first_offer() {
    let (team, wp, req_id) = scene();
    let bid_manager = team.bid_manager.app();
    let words = "The crew holds ISO 45001 certificate HS-4471.";
    let folder = team.root.path().join("bid-manager");
    std::fs::remove_file(folder.join("iso-45001.txt")).unwrap();
    index_files(&team.bid_manager, &folder, &[("draft.txt", words)]);
    let first = offer(&team, wp, req_id, WORDS).unwrap().offers.remove(0);
    team.authority.app().set_organisation_names_view(vec!["Kestrel Marine".to_owned()], Vec::new()).unwrap();
    pass(bid_manager);

    // A page of its own holds the name, so the passage has the same words.
    index_files(&team.bid_manager, &folder, &[("signed.txt", &format!("{words}\u{c}Kestrel Marine"))]);
    let hits = bid_manager.heritage_search(wp, WORDS).unwrap().hits;
    let better = hits.iter().find(|hit| hit.title.as_str() == "signed.txt").unwrap();
    let note = Some(text("The signed copy"));
    bid_manager.offer_passage(wp, req_id, &better.content_hash, &better.passage_hash, note).unwrap();
    pass(bid_manager);
    let [now] = offers(team.authority.app(), wp).try_into().unwrap();
    assert_eq!((now.offer_id, now.title.as_str(), now.ownership), (first.offer_id, "signed.txt", "ours"));
    assert_eq!(now.note.unwrap().as_str(), "The signed copy");
}

/// The new PC of the Authority cannot open what was sealed for the lost one.
#[test]
fn fr_110_the_passages_reach_the_new_pc_of_the_authority() {
    let (mut team, wp, req_id) = scene();
    let offered = offer(&team, wp, req_id, WORDS).unwrap();
    let old_directory = team.directory.clone();
    let successor = replace_the_authority(&mut team, &old_directory);
    assert_eq!(offers(successor.app(), wp), []);
    assert!(team.bid_manager.app().offers(wp).unwrap().unsent);
    pass(team.bid_manager.app());
    assert_eq!(offers(successor.app(), wp), offered.offers);
}

#[test]
fn fr_110_the_authority_reads_what_was_offered_before_and_after_the_key_of_the_tender_changed() {
    let (team, wp, req_id) = scene();
    let (authority, bid_manager) = (team.authority.app(), team.bid_manager.app());
    offer(&team, wp, req_id, WORDS).unwrap();
    authority.rotate_key(wp, BTreeSet::new()).unwrap();
    team.sync_all();
    assert!(bid_manager.holds_key(wp, 2).unwrap());
    assert_eq!(offers(authority, wp).len(), 1);
    index_files(&team.bid_manager, &team.root.path().join("bid-manager"), &[("dive.txt", "Diving supervisor J. Obi")]);
    offer(&team, wp, req_id, "diving supervisor").unwrap();
    assert_eq!(offers(authority, wp).len(), 2);
}

/// A folder of this name stops the PC from writing the file, as a share that is not mounted does.
fn block(path: &Path) {
    if path.is_file() {
        std::fs::remove_file(path).unwrap();
    }
    std::fs::create_dir(path).unwrap();
}

#[test]
fn fr_110_a_change_that_did_not_reach_the_shared_folder_says_so_until_it_does() {
    let (team, wp, req_id) = scene();
    let (authority, bid_manager) = (team.authority.app(), team.bid_manager.app());
    let offered = offer(&team, wp, req_id, WORDS).unwrap().offers.remove(0);
    assert_eq!(offers(authority, wp).len(), 1);
    let path = file(&team);
    block(&path);
    let view = bid_manager.withdraw_offer(wp, offered.offer_id).unwrap();
    assert_eq!((view.unsent, view.offers), (true, Vec::new()));
    pass(bid_manager);
    assert!(bid_manager.offers(wp).unwrap().unsent);
    let still = authority.offers(wp).unwrap();
    assert_eq!((still.unsent, still.offers.len()), (false, 1), "the Authority cannot know yet");

    std::fs::remove_dir(&path).unwrap();
    pass(bid_manager);
    assert!(!bid_manager.offers(wp).unwrap().unsent);
    assert_eq!(offers(authority, wp), []);
}

/// The Bid Manager takes the PC home.
#[test]
fn fr_110_without_the_shared_folder_nothing_waits_when_nothing_changed() {
    let (team, wp, req_id) = scene();
    let bid_manager = team.bid_manager.app();
    assert!(!bid_manager.offers(wp).unwrap().unsent, "nothing was offered yet");
    offer(&team, wp, req_id, WORDS).unwrap();
    std::fs::rename(&team.workpack_dir, team.root.path().join("away")).unwrap();
    let view = bid_manager.offers(wp).unwrap();
    assert_eq!((view.unsent, view.offers.len()), (false, 1));
}

/// The PC cannot open what it wrote after the backup, so both PCs go on with what the backup holds.
#[test]
fn fr_110_a_pc_that_comes_back_from_a_backup_and_the_authority_show_the_same_passages() {
    for (offered_before, is_file_there) in [(true, true), (false, true), (true, false)] {
        let (mut team, wp, req_id) = scene();
        let folder = team.root.path().join("bid-manager");
        index_files(&team.bid_manager, &folder, &[("dive.txt", "Diving supervisor J. Obi")]);
        if offered_before {
            offer(&team, wp, req_id, WORDS).unwrap();
        }
        let backup = team.root.path().join("backup");
        team.bid_manager.app = None;
        copy_dir(&team.bid_manager.data_dir, &backup);
        team.bid_manager.restart();
        offer(&team, wp, req_id, "diving supervisor").unwrap();
        let known = usize::from(offered_before);
        assert_eq!(offers(team.authority.app(), wp).len(), known + 1);

        team.bid_manager.app = None;
        std::fs::remove_dir_all(&team.bid_manager.data_dir).unwrap();
        copy_dir(&backup, &team.bid_manager.data_dir);
        if !is_file_there {
            std::fs::remove_file(file(&team)).unwrap();
            team.set_clocks("2027-02-01T10:20:00Z");
        }
        team.bid_manager.restart();
        pass(team.bid_manager.app());
        for pc in [&team.bid_manager, &team.authority] {
            assert_eq!(offers(pc.app(), wp).len(), known, "{:?}, {is_file_there}", pc.role);
        }
    }
}

/// The clock of the restored PC is behind too, and somebody offers a passage before the first pass.
#[test]
fn fr_110_what_a_restored_pc_offers_at_once_reaches_the_authority() {
    let (mut team, wp, req_id) = scene();
    let backup = team.root.path().join("backup");
    team.bid_manager.app = None;
    copy_dir(&team.bid_manager.data_dir, &backup);
    team.bid_manager.restart();
    let lost = offer(&team, wp, req_id, WORDS).unwrap().offers.remove(0);
    team.bid_manager.app().withdraw_offer(wp, lost.offer_id).unwrap();
    assert_eq!(offers(team.authority.app(), wp), []);

    team.bid_manager.app = None;
    std::fs::remove_dir_all(&team.bid_manager.data_dir).unwrap();
    copy_dir(&backup, &team.bid_manager.data_dir);
    team.bid_manager.restart();
    offer(&team, wp, req_id, WORDS).unwrap();
    assert_eq!(offers(team.authority.app(), wp).len(), 1);
}

#[test]
fn c_15_a_deleted_tender_leaves_no_offered_passage_and_a_copy_of_its_file_cannot_be_opened() {
    let (team, wp, req_id) = scene();
    offer(&team, wp, req_id, WORDS).unwrap();
    let authority = team.authority.app();
    assert_eq!(offers(authority, wp).len(), 1);
    let (path, copy) = (file(&team), std::fs::read(file(&team)).unwrap());

    let close = OutcomeRecorded { because: None, outcome: Outcome::Withdrawn, retention_days: 3650 };
    authority.execute(wp, EventBody::OutcomeRecorded(close)).unwrap();
    assert_eq!(authority.offers(wp).unwrap().closed, Some("closed"), "no release is claimed");
    authority.request_early_shred(wp, &team.kit[2], &team.kit[0]).unwrap();
    pass(authority);
    assert!(!path.exists(), "the first PC that deleted the tender takes the file away");
    team.sync_all();
    team.sync_all();
    pass(team.bid_manager.app());
    assert!(!path.exists());
    for pc in [&team.authority, &team.bid_manager] {
        assert_eq!(pc.store().offers_for_tender(wp).unwrap(), []);
        assert!(!pc.app().holds_key(wp, 1).unwrap(), "the file is sealed with this key too");
    }
    // A sync tool may bring a copy back.
    std::fs::write(&path, copy).unwrap();
    pass(authority);
    assert!(!path.exists());
    assert_eq!(team.authority.store().offers_for_tender(wp).unwrap(), []);
}
