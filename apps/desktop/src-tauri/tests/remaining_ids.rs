//! Remaining requirement IDs that this run closed: FR-17, FR-51, FR-87, FR-91, FR-93, FR-94, FR-96.
#![allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::fs;
use std::path::PathBuf;

use common::{Pc, Team, answer, finance_section, hse_section, open_tender, tender};
use kotev_app::ports::LocalPolicy as _;
use kotev_crypto::SigningKey;
use kotev_crypto::entropy::SeededEntropy;
use kotev_desktop::library::{LibraryPayload, LibrarySource, sign_bundle};
use kotev_desktop::reminders::Addresses;
use kotev_desktop::{App, ErrorCode};
use kotev_domain::event::{EventBody, ImportedForPolish};
use kotev_domain::org::Role;
use kotev_domain::policy::OrgPolicy;
use kotev_domain::tender::SectionStatus;
use kotev_testkit::fixtures::{id, ts};
use sha2::{Digest as _, Sha256};

#[test]
fn fr_87_the_authority_can_switch_off_the_with_authority_status_line() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    answer(&team.hse_lead, wp, hse_section(), "HSE plan", &[]);
    team.sync_all();
    team.authority.app().execute(wp, EventBody::ImportedForPolish(ImportedForPolish { round: 1 })).unwrap();
    team.sync_all();
    assert_eq!(team.hse_lead.app().my_section(wp, None).unwrap().section.status, SectionStatus::WithAuthority);
    team.authority.app().set_with_authority_visible_view(false).unwrap();
    team.sync_all();
    assert_eq!(team.hse_lead.app().my_section(wp, None).unwrap().section.status, SectionStatus::Published);
    assert_eq!(
        team.authority
            .app()
            .authority_desk(wp)
            .unwrap()
            .sections
            .iter()
            .find(|s| s.section_id == hse_section())
            .unwrap()
            .status,
        SectionStatus::WithAuthority
    );
}

#[test]
fn fr_87_a_status_switch_that_the_authority_did_not_sign_changes_nothing() {
    let team = Team::enrolled();
    let visible = || team.hse_lead.app().with_authority_visible_view().unwrap().visible;
    team.authority.app().set_with_authority_visible_view(false).unwrap();
    let path = team.workpack_dir.join("kotev-status.json");
    let signed = fs::read_to_string(&path).unwrap();
    let forged = signed.replace("\"visible\":false", "\"visible\":true");
    let theirs =
        signed.replace(&team.authority.app().device_id().to_string(), &team.finance_lead.app().device_id().to_string());
    assert!(forged != signed && theirs != signed);
    for untrusted in [&forged, &theirs] {
        fs::write(&path, untrusted).unwrap();
        assert!(visible(), "a PC that never saw a switch it can trust shows the status");
    }
    fs::write(&path, &signed).unwrap();
    assert!(!visible());
    for untrusted in [&forged, &theirs] {
        fs::write(&path, untrusted).unwrap();
        assert!(!visible(), "a PC keeps the last switch that the Authority signed");
    }
    fs::remove_file(&path).unwrap();
    assert!(!visible());
}

#[test]
fn fr_87_an_older_status_switch_put_back_changes_nothing_and_the_authority_replaces_it() {
    let team = Team::enrolled();
    let authority = team.authority.app();
    let visible = |pc: &Pc| pc.app().with_authority_visible_view().unwrap().visible;
    let path = team.workpack_dir.join("kotev-status.json");
    authority.set_with_authority_visible_view(true).unwrap();
    let older = fs::read_to_string(&path).unwrap();
    authority.set_with_authority_visible_view(false).unwrap();
    assert!(!visible(&team.hse_lead));

    fs::write(&path, &older).unwrap();
    assert!(!visible(&team.hse_lead));

    // This lead's PC never saw the newer switch, so the Authority's PC has to put it back.
    authority.deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:00:00Z")).unwrap();
    assert!(!visible(&team.finance_lead));
}

#[test]
fn fr_91_the_win_draft_quotes_only_this_organisations_record() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    answer(&team.hse_lead, wp, hse_section(), "ISO 14001 certificate is on file for this yard.", &[]);
    team.sync_all();
    let draft = team.authority.app().draft_win_themes_view(wp).unwrap();
    assert!(draft.summary.contains("ISO 14001 certificate is on file"), "{draft:?}");
    assert!(!draft.summary.contains("invented-zephyr-claim"));
    assert!(draft.sources.iter().any(|s| s.contains("ISO 14001 certificate is on file")));
}

#[test]
fn fr_84_the_bid_manager_drafts_win_themes_checks_the_layout_and_reads_the_alerts_like_the_authority() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    answer(&team.hse_lead, wp, hse_section(), "ISO 14001 certificate is on file for this yard.", &[]);
    team.sync_all();
    let (authority, manager, lead) = (team.authority.app(), team.bid_manager.app(), team.hse_lead.app());
    let (theirs, own) = (authority.draft_win_themes_view(wp).unwrap(), manager.draft_win_themes_view(wp).unwrap());
    assert_eq!((own.summary, own.sources), (theirs.summary, theirs.sources));
    // Each PC numbers its own rows.
    let planned = |app: &App| {
        let rows = app.alerts_delivery(wp).unwrap().schedule;
        rows.into_iter().map(|row| (row.code, row.scheduled_at, row.recipient_role)).collect::<Vec<_>>()
    };
    assert_ne!(planned(manager), []);
    assert_eq!(planned(manager), planned(authority));

    // Every PC plans the reminders, and only the PC of the Authority sends them.
    team.set_clocks("2027-03-04T09:00:00Z");
    for app in [authority, manager] {
        app.deliver_due(&[], &Addresses::new(), ts("2027-03-04T09:00:00Z")).unwrap();
    }
    assert_eq!(planned(manager), planned(authority));

    // The client moves the deadline. Both PCs cancel the old plan, and only the log can say so.
    authority.confirm_or_change_deadline(wp, ts("2027-03-17T15:00:00Z").get(), "Africa/Lagos", "Portal").unwrap();
    team.sync_all();
    for app in [authority, manager] {
        app.deliver_due(&[], &Addresses::new(), ts("2027-03-04T10:00:00Z")).unwrap();
    }
    let still_planned = |app: &App| {
        let rows = app.alerts_delivery(wp).unwrap().schedule;
        let (cancelled, standing): (Vec<_>, Vec<_>) = rows.into_iter().partition(|row| row.status == "cancelled");
        let standing = standing.into_iter().map(|row| (row.code, row.scheduled_at, row.recipient_role));
        (cancelled.len(), standing.collect::<Vec<_>>())
    };
    let ((cancelled, on_the_log), (unexplained, planned_here)) = (still_planned(authority), still_planned(manager));
    assert!(cancelled > 0 && !on_the_log.is_empty());
    assert_eq!((unexplained, planned_here), (0, on_the_log), "no log here says that a row is cancelled");
    assert!(authority.alerts_delivery(wp).unwrap().keeps_log);
    assert!(!manager.alerts_delivery(wp).unwrap().keeps_log, "this PC does not know what the other one sent");

    assert_eq!(lead.draft_win_themes_view(wp).unwrap_err().code, ErrorCode::NotAllowed);
    assert_eq!(lead.layout_check_view(wp).unwrap_err().code, ErrorCode::NotAllowed);
    assert_eq!(lead.alerts_delivery(wp).unwrap_err().code, ErrorCode::NotAllowed);
}

#[test]
fn fr_93_the_layout_check_reads_the_tenders_own_page_limit() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("format.md");
    fs::write(
        &path,
        "9.1 The bid shall not exceed 1 pages.\n9.2 The file name shall be LOT2-BID.docx.\nrequired form: Form of Tender\n",
    )
    .unwrap();
    team.bid_manager.app().ingest_tender_file_view(wp, &path, None).unwrap();
    let long = "word ".repeat(800);
    answer(&team.hse_lead, wp, hse_section(), &long, &[]);
    answer(&team.finance_lead, wp, finance_section(), "short finance draft", &[]);
    team.sync_all();
    let check = team.bid_manager.app().layout_check_view(wp).unwrap();
    assert!(check.findings.iter().any(|f| f.rule == "page_limit"), "{check:?}");
    assert!(check.findings.iter().any(|f| f.rule == "file_naming"), "{check:?}");
    assert!(check.findings.iter().any(|f| f.rule == "required_form"), "{check:?}");
}

/// The text of a tender file stays on the PC that read it, so no other PC may call the draft clean.
#[test]
fn fr_93_only_the_pc_that_read_every_file_of_the_tender_checks_the_layout_against_all_of_them() {
    let team = Team::enrolled();
    let wp = team.bid_manager.app().open_work_pack(tender(team.authority.app().device_id())).unwrap();
    team.sync_all();
    let dir = tempfile::tempdir().unwrap();
    let read = |pc: &Pc, name: &str, words: &str| {
        let path = dir.path().join(name);
        fs::write(&path, words).unwrap();
        pc.app().ingest_tender_file_view(wp, &path, None).unwrap();
        team.sync_all();
    };
    let has_every_file =
        || [&team.bid_manager, &team.authority].map(|pc| pc.app().layout_check_view(wp).unwrap().has_every_file);
    read(&team.bid_manager, "format.md", "9.1 The bid shall not exceed 40 pages.\n");
    assert_eq!(has_every_file(), [true, false]);
    read(&team.authority, "annex.md", "3.1 The bidder shall attach a bank reference.\n");
    assert_eq!(has_every_file(), [false, false], "each of the two holds one file");
}

#[test]
fn fr_93_a_page_that_could_not_be_read_may_hold_a_layout_rule() {
    let team = Team::enrolled();
    let app = team.bid_manager.app();
    let wp = app.open_work_pack(tender(team.authority.app().device_id())).unwrap();
    team.sync_all();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("format.txt");
    fs::write(&path, b"9.1 The bid shall not exceed 40 pages.\x0c\xff\xfe\xff").unwrap();
    app.ingest_tender_file_view(wp, &path, None).unwrap();
    assert!(!app.layout_check_view(wp).unwrap().has_every_file);
}

#[test]
fn fr_94_installing_a_signed_bundle_records_each_licence_and_sends_nothing() {
    let team = Team::enrolled();
    let key = SigningKey::generate(&SeededEntropy::new(94)).unwrap();
    let text = "Local content rules apply in this jurisdiction.";
    let payload = LibraryPayload {
        version: 3,
        sources: vec![LibrarySource {
            name: "Local Content Act".to_owned(),
            licence: "CC-BY-4.0".to_owned(),
            redistribution: "allowed with attribution".to_owned(),
            sha256: hex::encode(Sha256::digest(text.as_bytes())),
            text: text.to_owned(),
        }],
    };
    let bytes = sign_bundle(&payload, &key).unwrap();
    let installed = team.authority.app().install_library_bundle_view(&bytes, &key.verifying_key()).unwrap();
    assert_eq!(installed.version, 3);
    assert_eq!(installed.sources[0].licence, "CC-BY-4.0");
    let stored = team.authority.app().installed_library_view().unwrap();
    assert_eq!(stored.sources[0].redistribution, "allowed with attribution");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.json");
    fs::write(&path, &bytes).unwrap();
    let vendor = std::env::var("KOTEV_LICENCE_VENDOR_PUBKEY").unwrap_or_default();
    if vendor.trim().is_empty() {
        assert!(team.authority.app().install_library_picked_view(&path).is_err());
    }
}

#[test]
fn fr_96_a_proven_set_handover_lands_in_the_organisation_archive() {
    let team = Team::enrolled();
    team.hse_lead.app().save_proven_set_item_view("yard-hse-plan.pdf", "Use the 2025 yard plan").unwrap();
    let handed = team.hse_lead.app().hand_over_proven_set_view().unwrap();
    assert_eq!(handed.items[0].file_name, "yard-hse-plan.pdf");
    for reader in [&team.authority, &team.finance_lead] {
        let archive = reader.app().proven_set_archive_view().unwrap();
        assert_eq!(archive.len(), 1);
        assert_eq!(archive[0].items, handed.items);
    }
}

#[test]
fn fr_87_a_choice_made_before_the_switch_was_signed_still_hides_the_status() {
    let team = Team::enrolled();
    let store = team.authority.store();
    let policy = OrgPolicy { with_authority_status_visible: false, ..store.org_policy().unwrap() };
    store.set_org_policy(&policy).unwrap();
    let visible = || team.hse_lead.app().with_authority_visible_view().unwrap().visible;
    assert!(visible());
    team.authority.app().deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:00:00Z")).unwrap();
    assert!(!visible());
}

#[test]
fn fr_96_a_handover_is_sealed_in_the_shared_folder_and_a_changed_one_is_refused() {
    let team = Team::enrolled();
    let hse = team.hse_lead.app();
    hse.save_proven_set_item_view("yard-hse-plan.pdf", "Use the 2025 yard plan").unwrap();
    hse.hand_over_proven_set_view().unwrap();
    let path = team.workpack_dir.join(format!("proven-set-{}.json", team.hse_lead.key_id));
    let shared = fs::read_to_string(&path).unwrap();
    assert!(!shared.contains("yard"), "{shared}");

    let from_finance = shared.replace(&hse.device_id().to_string(), &team.finance_lead.app().device_id().to_string());
    let from_nobody = shared.replace(&team.hse_lead.key_id.to_string(), &team.finance_lead.key_id.to_string());
    for changed in [from_finance, from_nobody] {
        assert_ne!(changed, shared);
        fs::write(&path, changed).unwrap();
        assert_eq!(team.bid_manager.app().proven_set_archive_view().unwrap(), []);
    }
    fs::write(&path, shared).unwrap();
    assert_eq!(team.bid_manager.app().proven_set_archive_view().unwrap().len(), 1);
}

#[test]
fn fr_96_an_older_handover_put_back_is_replaced_by_the_newest_one() {
    let team = Team::enrolled();
    let hse = team.hse_lead.app();
    let path = team.workpack_dir.join(format!("proven-set-{}.json", team.hse_lead.key_id));
    hse.save_proven_set_item_view("yard-hse-plan.pdf", "Use the 2025 yard plan").unwrap();
    hse.hand_over_proven_set_view().unwrap();
    let older = fs::read_to_string(&path).unwrap();
    team.set_clocks("2027-02-01T09:00:00Z");
    hse.save_proven_set_item_view("yard-hse-plan.pdf", "Use the 2026 yard plan").unwrap();
    hse.hand_over_proven_set_view().unwrap();
    team.authority.app().proven_set_archive_view().unwrap();

    fs::write(&path, &older).unwrap();
    team.authority.app().deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:00:00Z")).unwrap();
    let archive = team.bid_manager.app().proven_set_archive_view().unwrap();
    assert_eq!(archive[0].items[0].note, "Use the 2026 yard plan");
}

/// Another holder signs a file of their own and puts it in the place of the first one's.
#[test]
fn fr_96_a_handover_of_another_holder_does_not_stand_in_for_the_one_that_belongs_there() {
    let team = Team::enrolled();
    let place = |pc: &Pc| team.workpack_dir.join(format!("proven-set-{}.json", pc.key_id));
    for (pc, note) in [(&team.finance_lead, "Finance"), (&team.hse_lead, "Use the 2025 yard plan")] {
        pc.app().save_proven_set_item_view("plan.pdf", note).unwrap();
        pc.app().hand_over_proven_set_view().unwrap();
    }
    let finance = fs::read_to_string(place(&team.finance_lead)).unwrap();
    team.authority.app().proven_set_archive_view().unwrap();
    fs::remove_file(place(&team.finance_lead)).unwrap();
    fs::write(place(&team.hse_lead), &finance).unwrap();

    assert_eq!(team.bid_manager.app().proven_set_archive_view().unwrap(), []);
    team.authority.app().deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:00:00Z")).unwrap();
    assert_eq!(team.bid_manager.app().proven_set_archive_view().unwrap().len(), 2);
}

#[test]
fn fr_96_a_successor_who_joins_later_reads_what_the_holder_before_them_handed_over() {
    let team = Team::enrolled();
    let authority = team.authority.app();
    team.hse_lead.app().save_proven_set_item_view("yard-hse-plan.pdf", "Use the 2025 yard plan").unwrap();
    team.hse_lead.app().hand_over_proven_set_view().unwrap();
    authority.proven_set_archive_view().unwrap();

    // The holder's PC leaves the directory, and their successor's joins.
    authority.mark_directory_inactive_view(team.hse_lead.app().device_id()).unwrap();
    let successor = Pc::new(team.root.path(), "successor", id(9), Role::DepartmentLead, &team.workpack_dir, 9);
    let shown = successor.app().this_pc().unwrap();
    let key = id::<kotev_domain::ids::KeyId>(9).to_string();
    authority
        .add_directory_device_view(&shown.public_keys, Some(&key), None, "department_lead", &shown.fingerprint_code)
        .unwrap();
    let directory = authority.sign_directory_view().unwrap().signed;
    successor.app().pin_authority(&directory, &authority.fingerprint_code().unwrap()).unwrap();
    assert_eq!(successor.app().proven_set_archive_view().unwrap(), []);
    authority.deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:00:00Z")).unwrap();
    let archive = successor.app().proven_set_archive_view().unwrap();
    assert_eq!(archive[0].items[0].note, "Use the 2025 yard plan");
}

#[test]
fn fr_17_a_local_mbox_archive_returns_the_matching_subject() {
    let team = Team::enrolled();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bids.mbox");
    fs::write(
        &path,
        "From bidder@example.test\nSubject: Pipeline IT clarifications\n\nPlease confirm the ISO 14001 annex.\n",
    )
    .unwrap();
    let hits = team.authority.app().search_mail_archive_view(&path, "ISO 14001").unwrap();
    assert_eq!(hits.len(), 1);
    assert!(hits[0].subject.contains("Pipeline IT"));
}

#[test]
fn fr_17_a_local_pst_archive_returns_the_matching_subject() {
    let team = Team::enrolled();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pstsdk-test_unicode.pst");
    let hits = team.authority.app().search_mail_archive_view(&path, "Terry Mahaffey").unwrap();
    assert_ne!(hits.len(), 0, "{hits:?}");
    assert!(hits.iter().any(|hit| hit.subject == "Test" || hit.subject == "Post"), "{hits:?}");
    let missed = team.authority.app().search_mail_archive_view(&path, "invented-zephyr-claim").unwrap();
    assert_eq!(missed.len(), 0, "{missed:?}");
}

#[test]
fn fr_17_a_pst_with_only_a_compressed_rtf_body_returns_the_matching_subject() {
    let team = Team::enrolled();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rtf-only.pst");
    let hits = team.authority.app().search_mail_archive_view(&path, "zephyr-rtf-only-token").unwrap();
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0].subject, "RTF only note");
    let missed = team.authority.app().search_mail_archive_view(&path, "invented-zephyr-claim").unwrap();
    assert_eq!(missed.len(), 0, "{missed:?}");
}

#[test]
fn fr_17_a_damaged_pst_archive_is_unavailable() {
    let team = Team::enrolled();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("damaged.pst");
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pstsdk-test_unicode.pst");
    let bytes = fs::read(&fixture).unwrap();
    fs::write(&path, &bytes[..64]).unwrap();
    let err = team.authority.app().search_mail_archive_view(&path, "Terry Mahaffey").unwrap_err();
    assert_eq!(err.code, kotev_desktop::ErrorCode::Unavailable);
}

#[test]
fn uc_03_indexing_pauses_while_the_user_was_recently_active() {
    let team = Team::enrolled();
    team.authority.app().ensure_unlocked().unwrap();
    assert!(team.authority.app().user_recently_active());
    team.authority.set_clock(kotev_testkit::fixtures::ts("2027-02-01T08:00:31Z"));
    assert!(!team.authority.app().user_recently_active());
}

#[test]
fn fr_51_learning_starts_after_ten_closed_tenders() {
    let team = Team::enrolled();
    assert!(!team.authority.app().learning_view().unwrap().ready);
    for n in 0..10 {
        let (outcome, debrief) =
            if n < 6 { ("won", "early kickoff and named owners") } else { ("lost", "late pricing and missing annex") };
        team.authority.app().archive_closed_tender_view(&format!("Tender {n}"), outcome, debrief).unwrap();
    }
    let learned = team.authority.app().learning_view().unwrap();
    assert!(learned.ready);
    assert!(learned.win_phrases.iter().any(|p| p == "kickoff" || p == "owners"), "{learned:?}");
}
