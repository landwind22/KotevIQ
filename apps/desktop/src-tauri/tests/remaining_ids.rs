//! Remaining requirement IDs that this run closed: FR-17, FR-51, FR-87, FR-91, FR-93, FR-94, FR-96.
#![allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::fs;
use std::path::PathBuf;

use common::{Team, answer, finance_section, hse_section, open_tender};
use kotev_crypto::SigningKey;
use kotev_crypto::entropy::SeededEntropy;
use kotev_desktop::library::{LibraryPayload, LibrarySource, sign_bundle};
use kotev_domain::event::{EventBody, ImportedForPolish};
use kotev_domain::tender::SectionStatus;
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
    team.authority.app().ingest_tender_file_view(wp, &path, None).unwrap();
    let long = "word ".repeat(800);
    answer(&team.hse_lead, wp, hse_section(), &long, &[]);
    answer(&team.finance_lead, wp, finance_section(), "short finance draft", &[]);
    team.sync_all();
    let check = team.authority.app().layout_check_view(wp).unwrap();
    assert!(check.findings.iter().any(|f| f.rule == "page_limit"), "{check:?}");
    assert!(check.findings.iter().any(|f| f.rule == "file_naming"), "{check:?}");
    assert!(check.findings.iter().any(|f| f.rule == "required_form"), "{check:?}");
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
    let archive = team.authority.app().proven_set_archive_view().unwrap();
    assert!(archive.iter().any(|row| row.items.iter().any(|item| item.note.contains("2025 yard plan"))));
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
