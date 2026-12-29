//! The names the organisation goes by (FR-106), from the Authority's PC to the search on every other one.
#![allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Write as _};
use std::path::Path;

use common::{Pc, Team, copy_dir, open_tender, sign_next};
use kotev_crypto::directory::{DeviceStatus, DirectoryEntry};
use kotev_crypto::enrolment::RePin;
use kotev_crypto::entropy::SeededEntropy;
use kotev_crypto::wrap::seal_bytes;
use kotev_crypto::{DeviceIdentity, DevicePublic, Framed};
use kotev_desktop::ErrorCode;
use kotev_desktop::reminders::Addresses;
use kotev_desktop::secrets::SecretName;
use kotev_domain::ids::DeviceId;
use kotev_domain::org::Role;
use kotev_testkit::fixtures::{id, ts};
use serde_json::json;

const FILE: &str = "organisation-names.json";

fn enter(pc: &Pc, names: &[&str]) {
    pc.app().set_organisation_names_view(names.iter().map(|name| (*name).to_owned()).collect(), Vec::new()).unwrap();
}

fn known(pc: &Pc) -> Vec<String> {
    pc.app().organisation_names_view().unwrap().names
}

/// The pass that each PC makes every minute.
fn pass(pc: &Pc) {
    pc.app().deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:00:00Z")).unwrap();
}

fn searches(pc: &Pc, folder: &Path) {
    pc.app().save_heritage_folder_view(folder.to_str().unwrap(), true).unwrap();
    pc.app().run_heritage_index_view().unwrap();
}

/// How often the names were changed, by the audit log of this PC.
fn changes(pc: &Pc) -> usize {
    pc.app().export_audit_log_json().unwrap().matches("OrganisationNamesChanged").count()
}

#[test]
fn fr_106_a_search_says_whose_document_each_file_is_and_lists_the_own_ones_first() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let folder = team.root.path().join("past-bids");
    fs::create_dir(&folder).unwrap();
    // The partner's file fits the search better, so only the rule can put it second.
    fs::write(folder.join("partner.md"), "Hot work permits. Hot work permits. Hot work permits by Saipem.").unwrap();
    fs::write(folder.join("own.md"), "Kestrel Marine Ltd, method statement.\n\nThe yard issues hot work permits.")
        .unwrap();
    let lead = team.hse_lead.app();
    searches(&team.hse_lead, &folder);
    let found = || {
        pass(&team.hse_lead);
        let hits = lead.heritage_search(wp, "hot work permits").unwrap().hits;
        hits.into_iter().map(|hit| (hit.title.as_str().to_owned(), hit.ownership)).collect::<Vec<_>>()
    };
    let hits = |rows: [(&str, &'static str); 2]| rows.map(|(title, whose)| (title.to_owned(), whose)).to_vec();

    assert_eq!(found(), hits([("partner.md", "unknown"), ("own.md", "unknown")]), "nobody entered a name yet");
    enter(&team.authority, &["Kestrel Marine"]);
    assert_eq!(found(), hits([("own.md", "ours"), ("partner.md", "not_ours")]));
    enter(&team.authority, &["Saipem"]);
    assert_eq!(found(), hits([("partner.md", "ours"), ("own.md", "not_ours")]), "no new index is needed");
    enter(&team.authority, &[]);
    assert_eq!(found(), hits([("partner.md", "unknown"), ("own.md", "unknown")]));
}

/// A letterhead stands in the page header of a Word file, and often nowhere else.
#[test]
fn fr_106_a_word_file_that_names_the_organisation_in_its_letterhead_only_is_an_own_one() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let folder = team.root.path().join("past-bids");
    fs::create_dir(&folder).unwrap();
    let formats = "http://schemas.openxmlformats.org";
    let part = |text: &str, section: &str| {
        let w = format!("{formats}/wordprocessingml/2006/main");
        let r = format!("{formats}/officeDocument/2006/relationships");
        format!("<w:part xmlns:w=\"{w}\" xmlns:r=\"{r}\"><w:p><w:r><w:t>{text}</w:t></w:r></w:p>{section}</w:part>")
    };
    let section = r#"<w:sectPr><w:headerReference w:type="default" r:id="rId1"/></w:sectPr>"#;
    let header = r#"<Relationship Id="rId1" Target="header1.xml"/>"#;
    let mut file = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, content) in [
        ("document.xml", part("The yard issues hot work permits.", section)),
        ("header1.xml", part("KESTREL MARINE LTD", "")),
        (
            "_rels/document.xml.rels",
            format!("<Relationships xmlns=\"{formats}/package/2006/relationships\">{header}</Relationships>"),
        ),
    ] {
        file.start_file(format!("word/{name}"), zip::write::SimpleFileOptions::default()).unwrap();
        file.write_all(content.as_bytes()).unwrap();
    }
    fs::write(folder.join("plan.docx"), file.finish().unwrap().into_inner()).unwrap();
    searches(&team.authority, &folder);
    enter(&team.authority, &["Kestrel Marine"]);
    let authority = team.authority.app();
    let hits = authority.heritage_search(wp, "hot work permits").unwrap().hits;
    assert_eq!(hits.iter().map(|hit| hit.ownership).collect::<Vec<_>>(), ["ours"]);
    assert!(!hits[0].excerpt.as_str().contains("KESTREL"), "no page holds it");
    assert_eq!(authority.heritage_search(wp, "KESTREL").unwrap().hits, []);
}

/// The certificate of a partner in the bid pack of the organisation is still the certificate of a partner.
#[test]
fn fr_106_a_zip_file_with_a_document_of_others_is_not_an_own_one() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let folder = team.root.path().join("past-bids");
    fs::create_dir(&folder).unwrap();
    let pack = |name: &str, files: &[(&str, &str)]| {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (path, text) in files {
            zip.start_file(*path, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        fs::write(folder.join(name), zip.finish().unwrap().into_inner()).unwrap();
    };
    let (own, partner) = ("Kestrel Marine Ltd issues hot work permits.", "Saipem issues hot work permits.");
    pack("own.zip", &[("plan.txt", own), ("annex/plan.txt", own)]);
    pack("mixed.zip", &[("plan.txt", own), ("partners/iso.txt", partner)]);
    pack("folder.zip", &[("Kestrel Marine bid 2025/iso.txt", partner)]);
    searches(&team.authority, &folder);
    enter(&team.authority, &["Kestrel Marine"]);
    let hits = team.authority.app().heritage_search(wp, "hot work permits").unwrap().hits;
    let whose: BTreeMap<_, _> = hits.iter().map(|hit| (hit.title.as_str(), hit.ownership)).collect();
    assert_eq!(whose, [("own.zip", "ours"), ("mixed.zip", "not_ours"), ("folder.zip", "not_ours")].into());
}

/// One manual of a partner has more pages on a subject than a search lists.
#[test]
fn fr_106_a_thick_file_of_others_does_not_push_the_own_ones_off_the_list() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let folder = team.root.path().join("past-bids");
    fs::create_dir(&folder).unwrap();
    let manual = vec!["Hot work permits. Hot work permits. Manual by Saipem."; 150].join("\u{c}");
    fs::write(folder.join("manual.txt"), manual).unwrap();
    let plan = "Kestrel Marine Ltd, method statement. After the toolbox talk the yard issues hot work permits.";
    fs::write(folder.join("own.txt"), plan).unwrap();
    searches(&team.authority, &folder);
    let found = || {
        let hits = team.authority.app().heritage_search(wp, "hot work permits").unwrap().hits;
        (hits.len(), hits[0].title.as_str().to_owned())
    };
    assert_eq!(found(), (20, "manual.txt".to_owned()));
    enter(&team.authority, &["Kestrel Marine"]);
    assert_eq!(found(), (21, "own.txt".to_owned()));
}

/// Both lists are one signed file, so they arrive together. A name in both would make every own file one of a client.
#[test]
fn fr_34_the_names_of_other_clients_reach_every_pc_and_none_of_them_is_an_own_one() {
    let team = Team::enrolled();
    let list = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
    let enter =
        |names: &[&str], clients: &[&str]| team.authority.app().set_organisation_names_view(list(names), list(clients));
    enter(&["Kestrel Marine Ltd"], &["Okpai Power", " okpai  power plc"]).unwrap();
    pass(&team.authority);
    for pc in team.pcs() {
        pass(pc);
        let view = pc.app().organisation_names_view().unwrap();
        assert_eq!((view.names, view.clients), (list(&["Kestrel Marine Ltd"]), list(&["Okpai Power"])));
    }
    for clients in [&["KESTREL MARINE"][..], &["Ltd"]] {
        assert_eq!(enter(&["Kestrel Marine Ltd"], clients).unwrap_err().code, ErrorCode::Invalid, "{clients:?}");
    }
    let refused = team.bid_manager.app().set_organisation_names_view(Vec::new(), list(&["Saipem"]));
    assert_eq!(refused.unwrap_err().code, ErrorCode::NotAllowed);
}

#[test]
fn fr_106_only_the_authority_changes_the_names_and_only_to_ones_that_say_something() {
    let team = Team::enrolled();
    let change =
        |pc: &Pc, name: &str| pc.app().set_organisation_names_view(vec![name.to_owned()], Vec::new()).unwrap_err().code;
    enter(&team.authority, &[" Kestrel  Marine Ltd ", "", "KESTREL MARINE"]);
    assert_eq!(change(&team.bid_manager, "Saipem"), ErrorCode::NotAllowed);
    assert_eq!(change(&team.hse_lead, "Saipem"), ErrorCode::NotAllowed);
    assert_eq!(change(&team.authority, "Ltd"), ErrorCode::Invalid);
    for pc in team.pcs() {
        assert_eq!(known(pc), ["Kestrel Marine Ltd"]);
    }
}

#[test]
fn fr_106_the_names_are_sealed_in_the_shared_folder_and_a_file_the_authority_did_not_sign_changes_nothing() {
    let team = Team::enrolled();
    let path = team.workpack_dir.join(FILE);
    enter(&team.authority, &["Kestrel Marine"]);
    let signed = fs::read_to_string(&path).unwrap();
    assert!(!signed.contains("Kestrel"), "the folder can lie with a cloud provider");
    let [authority, lead] = [&team.authority, &team.hse_lead].map(|pc| pc.app().device_id().to_string());
    let forged = signed.replacen("\"serial\":1", "\"serial\":9", 1);
    let theirs = signed.replacen(&authority, &lead, 1);
    assert!(forged != signed && theirs != signed);
    for untrusted in [forged.as_str(), theirs.as_str(), "{}"] {
        fs::write(&path, untrusted).unwrap();
        assert_eq!(known(&team.hse_lead), [""; 0]);
    }
    fs::write(&path, &signed).unwrap();
    assert_eq!(known(&team.hse_lead), ["Kestrel Marine"]);
    fs::remove_file(&path).unwrap();
    assert_eq!(known(&team.hse_lead), ["Kestrel Marine"], "a PC keeps the last names it could trust");
}

/// The keys of this PC, as its keystore holds them.
fn identity(pc: &Pc) -> DeviceIdentity {
    let stored = pc.platform().secrets.load(SecretName::DeviceIdentity).unwrap().unwrap();
    DeviceIdentity::from_keystore_bytes(pc.app().device_id(), stored[16..].try_into().unwrap())
}

/// A higher number than any that the app gives before the year 2096.
const NEWER: u32 = 4_000_000_000;

/// A names file that says "Saipem" and that each of `devices` can open, in the name of `named` and signed by
/// `signer`. The keys to seal with are public, so whoever can write to the folder can make one.
fn sealed_names(devices: &[DevicePublic], named: DeviceId, signer: &DeviceIdentity) -> String {
    let bytes = |device: DeviceId| device.get().get().into_bytes();
    let (id, serial) = (bytes(named), NEWER.to_be_bytes());
    let sealed: BTreeMap<DeviceId, String> = devices
        .iter()
        .map(|device| {
            let fields: [&[u8]; 3] = [&id, &serial, &bytes(device.device_id)];
            let purpose = Framed::new("KotevIQ/organisation-names/v2", &fields);
            let text =
                seal_bytes(device, &purpose, br#"{"names":["Saipem"],"clients":[]}"#, &SeededEntropy::new(77)).unwrap();
            (device.device_id, text)
        })
        .collect();
    let entries: Vec<_> = sealed.iter().map(|(device, text)| (bytes(*device), text)).collect();
    let mut parts: Vec<&[u8]> = vec![&id, &serial];
    for (device, text) in &entries {
        parts.extend([&device[..], text.as_bytes()]);
    }
    let signature = signer.sign(&Framed::new("KotevIQ/organisation-names/signature/v2", &parts));
    json!({ "signer_device_id": named, "serial": NEWER, "sealed": sealed, "signature": signature }).to_string()
}

#[test]
fn fr_106_names_that_somebody_else_sealed_to_the_team_are_not_taken_in() {
    let team = Team::enrolled();
    let path = team.workpack_dir.join(FILE);
    let devices: Vec<DevicePublic> = team.listed.devices.iter().map(|entry| entry.device).collect();
    let (authority, lead) = (identity(&team.authority), identity(&team.hse_lead));
    let stranger = DeviceIdentity::generate(id(77), &SeededEntropy::new(77)).unwrap();
    let own = sealed_names(&devices, authority.device_id(), &authority);
    for (what, forged) in [
        ("a stranger as the Authority's PC", sealed_names(&devices, authority.device_id(), &stranger)),
        ("a stranger as a lead's PC", sealed_names(&devices, lead.device_id(), &stranger)),
        ("a stranger", sealed_names(&devices, stranger.device_id(), &stranger)),
        ("a lead's PC as the Authority's", sealed_names(&devices, authority.device_id(), &lead)),
        ("a lead's PC", sealed_names(&devices, lead.device_id(), &lead)),
        ("a higher number", own.replace(&format!("\"serial\":{NEWER}"), &format!("\"serial\":{}", NEWER + 1))),
    ] {
        fs::write(&path, forged).unwrap();
        assert_eq!(known(&team.finance_lead), [""; 0], "{what}");
    }
    fs::write(&path, own).unwrap();
    assert_eq!(known(&team.finance_lead), ["Saipem"], "this test makes files as the app does");
}

/// The store of the Authority's PC came back from a backup, so it knows an older number than the folder.
#[test]
fn fr_106_a_change_takes_a_higher_number_than_the_one_in_the_shared_folder() {
    let team = Team::enrolled();
    let devices: Vec<DevicePublic> = team.listed.devices.iter().map(|entry| entry.device).collect();
    let authority = identity(&team.authority);
    fs::write(team.workpack_dir.join(FILE), sealed_names(&devices, authority.device_id(), &authority)).unwrap();
    enter(&team.authority, &["Kestrel Marine"]);
    assert_eq!(known(&team.authority), ["Kestrel Marine"]);
    assert_eq!(known(&team.hse_lead), ["Kestrel Marine"]);
}

/// The same PC, but without the folder it cannot know which numbers the others have seen. Its clock may be behind
/// too, which gives one of those numbers a second time, or a lower one.
#[test]
fn fr_106_names_entered_on_a_restored_pc_that_is_out_of_reach_still_arrive() {
    for (clock, entered_since) in
        [("2027-02-01T12:00:00Z", 1), ("2027-02-01T09:00:00Z", 1), ("2027-02-01T09:00:00Z", 3)]
    {
        let mut team = Team::enrolled();
        team.set_clocks("2027-02-01T11:00:00Z");
        enter(&team.authority, &["Saipem"]);
        team.authority.app = None;
        let backup = team.root.path().join("backup");
        copy_dir(&team.authority.data_dir, &backup);
        team.authority.restart();
        for name in ["Bouygues", "Saipem", "Bouygues"].iter().take(entered_since) {
            enter(&team.authority, &[name]);
        }
        assert_eq!(known(&team.hse_lead), ["Bouygues"]);

        team.authority.app = None;
        fs::remove_dir_all(&team.authority.data_dir).unwrap();
        copy_dir(&backup, &team.authority.data_dir);
        let (folder, away) = (team.workpack_dir.clone(), team.root.path().join("away"));
        fs::rename(&folder, &away).unwrap();
        team.authority.restart();
        team.set_clocks(clock);
        enter(&team.authority, &["Kestrel Marine"]);
        if folder.exists() {
            fs::remove_dir_all(&folder).unwrap();
        }
        fs::rename(&away, &folder).unwrap();
        pass(&team.authority);
        assert_eq!(known(&team.authority), ["Kestrel Marine"], "{clock}, {entered_since}");
        assert_eq!(known(&team.hse_lead), ["Kestrel Marine"], "{clock}, {entered_since}");
    }
}

/// The Authority saves at home, without the office network.
#[test]
fn fr_106_names_saved_while_the_folder_is_out_of_reach_arrive_with_a_later_pass() {
    let team = Team::enrolled();
    let away = team.root.path().join("away");
    fs::rename(&team.workpack_dir, &away).unwrap();
    enter(&team.authority, &["Kestrel Marine"]);
    enter(&team.authority, &["Kestrel Marine"]);
    assert_eq!(known(&team.authority), ["Kestrel Marine"]);
    assert_eq!(changes(&team.authority), 1, "C-14: the change is in the log although the folder is away");
    if team.workpack_dir.exists() {
        fs::remove_dir_all(&team.workpack_dir).unwrap();
    }
    fs::rename(&away, &team.workpack_dir).unwrap();
    assert_eq!(known(&team.hse_lead), [""; 0]);
    pass(&team.authority);
    assert_eq!(known(&team.hse_lead), ["Kestrel Marine"]);
}

#[test]
fn fr_106_older_names_put_back_change_nothing_and_the_authority_replaces_them() {
    let team = Team::enrolled();
    let path = team.workpack_dir.join(FILE);
    enter(&team.authority, &["Saipem"]);
    let older = fs::read(&path).unwrap();
    enter(&team.authority, &["Kestrel Marine"]);
    assert_eq!(known(&team.hse_lead), ["Kestrel Marine"]);
    fs::write(&path, &older).unwrap();
    assert_eq!(known(&team.hse_lead), ["Kestrel Marine"]);
    assert_eq!(known(&team.authority), ["Kestrel Marine"]);

    // This lead's PC never saw the newer names, so the Authority's PC has to put them back.
    pass(&team.authority);
    assert_eq!(known(&team.finance_lead), ["Kestrel Marine"]);
    let settled = fs::read(&path).unwrap();
    pass(&team.authority);
    assert_eq!(fs::read(&path).unwrap(), settled, "nothing is written while the copy is good");
}

#[test]
fn fr_106_a_pc_that_joins_later_reads_the_names_after_the_next_pass_of_the_authority() {
    let mut team = Team::enrolled();
    enter(&team.authority, &["Kestrel Marine"]);
    let late = Pc::new(team.root.path(), "late", id(9), Role::DepartmentLead, &team.workpack_dir, 9);
    team.listed.devices.push(DirectoryEntry {
        device: late.app().device_public().unwrap(),
        key_id: late.key_id,
        role: late.role,
        status: DeviceStatus::Active,
    });
    let signed = sign_next(team.authority.app(), &mut team.listed);
    let code = team.authority.app().fingerprint_code().unwrap();
    late.app().enrol(&signed, &code, RePin::Refuse).unwrap();
    assert_eq!(known(&late), [""; 0]);
    pass(&team.authority);
    assert_eq!(known(&late), ["Kestrel Marine"]);
}

/// The names of a lost Authority PC hold on the team's PCs until its successor enters names.
#[test]
fn fr_106_a_successor_enters_the_names_again_and_the_team_follows() {
    let mut team = Team::enrolled();
    enter(&team.authority, &["Saipem"]);
    enter(&team.authority, &["Kestrel Marine"]);
    assert_eq!(known(&team.hse_lead), ["Kestrel Marine"]);
    let successor =
        Pc::new(team.root.path(), "successor", team.authority.key_id, Role::Authority, &team.workpack_dir, 5);
    let lost = team.authority.app().device_id();
    for entry in team.listed.devices.iter_mut().filter(|entry| entry.device.device_id == lost) {
        entry.status = DeviceStatus::Inactive;
    }
    team.listed.devices.push(DirectoryEntry {
        device: successor.app().device_public().unwrap(),
        key_id: successor.key_id,
        role: Role::Authority,
        status: DeviceStatus::Active,
    });
    let signed = sign_next(successor.app(), &mut team.listed);
    let code = successor.app().fingerprint_code().unwrap();
    team.hse_lead.app().enrol(&signed, &code, RePin::Confirmed).unwrap();

    pass(&successor);
    assert_eq!(known(&successor), [""; 0]);
    assert_eq!(known(&team.hse_lead), ["Kestrel Marine"]);
    enter(&successor, &["Kestrel Offshore"]);
    assert_eq!(known(&team.hse_lead), ["Kestrel Offshore"], "its first number is lower than the last one before it");
}
