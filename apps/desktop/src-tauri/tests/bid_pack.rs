//! The bid pack: what a release puts together, and how it leaves the app (FR-35, FR-36).
#![allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::collections::BTreeSet;
use std::fs;

use common::{
    Team, answer, docx_text, finance_section, hse_section, make_ready, open_tender, pack_parts, released_text,
};
use kotev_desktop::ErrorCode;
use kotev_domain::event::{ApprovalReleased, EventBody, ImportedForPolish, ReviewDecided};
use kotev_domain::ids::WorkpackId;
use kotev_domain::tender::{ReviewDecision, TenderStatus};
use kotev_testkit::fixtures::id;

const PDF: &[u8] = b"%PDF-1.7\n\xff\xfe\x00\x01 the scanned HSE plan";

/// A tender where HSE published a PDF and Finance published text, ready for release.
fn ready_tender(team: &Team) -> WorkpackId {
    let wp = open_tender(team);
    let lead = team.hse_lead.app();
    lead.set_section_publishable(hse_section(), true).unwrap();
    lead.publish_version(wp, hse_section(), PDF).unwrap();
    answer(&team.finance_lead, wp, finance_section(), "FINANCE-TEXT", &[]);
    team.sync_all();
    make_ready(team, wp);
    wp
}

#[test]
fn fr_36_the_authority_saves_the_released_bid_with_every_section_as_its_owner_published_it() {
    let team = Team::enrolled();
    let wp = ready_tender(&team);
    let authority = team.authority.app();
    assert_eq!(authority.final_polish(wp).unwrap().bid_pack, None);
    assert_eq!(authority.bid_pack_file_name(wp).unwrap_err().code, ErrorCode::NotFound);

    let pack = authority.release_bid(wp).unwrap().bid_pack.unwrap();
    assert_eq!(pack.file_name, "Gas Pipeline EPC, Lot 2 - round 1.zip");
    assert_eq!(pack.section_files, 1);
    assert_eq!(authority.bid_pack_file_name(wp).unwrap(), pack.file_name);

    let folder = tempfile::tempdir().unwrap();
    let to = folder.path().join("Our bid.zip");
    assert_eq!(authority.save_bid_pack(wp, &to).unwrap().file_name, "Our bid.zip");
    let saved = fs::read(&to).unwrap();
    assert_eq!(saved.len(), usize::try_from(pack.size_bytes).unwrap());
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1, "no temporary file stays behind");

    let parts = pack_parts(&saved);
    let names: Vec<_> = parts.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["Bid.docx", "Sections/HSE - version 1.pdf"]);
    assert_eq!(parts[1].1, PDF, "a file section leaves the app byte for byte");
    let document = docx_text(&parts[0].1);
    assert!(document.contains("FINANCE-TEXT"));
    assert!(document.contains("Sections/HSE - version 1.pdf"), "the document says where the section is");
    assert!(!document.contains("%PDF"), "no raw bytes of a file reach the document");

    assert!(authority.export_audit_log_json().unwrap().contains("BidPackSaved"));
}

#[test]
fn c_10_only_the_authority_saves_the_bid_pack_and_a_folder_that_is_gone_is_reported() {
    let team = Team::enrolled();
    let wp = ready_tender(&team);
    team.authority.app().release_bid(wp).unwrap();
    team.sync_all();
    let folder = tempfile::tempdir().unwrap();
    let to = folder.path().join("bid.zip");
    for pc in [&team.hse_lead, &team.bid_manager] {
        assert_eq!(pc.app().save_bid_pack(wp, &to).unwrap_err().code, ErrorCode::NotAllowed);
        assert_eq!(pc.app().bid_pack_file_name(wp).unwrap_err().code, ErrorCode::NotAllowed);
    }
    assert!(!to.exists());
    let gone = folder.path().join("no such folder").join("bid.zip");
    assert_eq!(team.authority.app().save_bid_pack(wp, &gone).unwrap_err().code, ErrorCode::Unavailable);
}

#[test]
fn uc_10_a_release_the_owner_sent_back_offers_no_bid_pack_until_the_next_round() {
    let team = Team::enrolled();
    let wp = ready_tender(&team);
    let authority = team.authority.app();
    let approval_id = id(70);
    authority.execute(wp, EventBody::ImportedForPolish(ImportedForPolish { round: 1 })).unwrap();
    let first = ApprovalReleased {
        approval_id,
        round: 1,
        change_count: 0,
        acknowledged_gaps: BTreeSet::new(),
        outputs: Vec::new(),
        insertions: Vec::new(),
    };
    authority.execute(wp, EventBody::ApprovalReleased(first)).unwrap();
    team.sync_all();
    let elsewhere = authority.final_polish(wp).unwrap();
    assert_eq!((elsewhere.tender_status, elsewhere.round), (TenderStatus::Approved, 1));
    assert_eq!(elsewhere.bid_pack, None, "another PC released this round, so its file is not here");

    let sent_back = ReviewDecided { approval_id, section_id: hse_section(), decision: ReviewDecision::Corrected };
    team.hse_lead.app().execute(wp, EventBody::ReviewDecided(sent_back)).unwrap();
    team.hse_lead.app().publish_version(wp, hse_section(), b"HSE-SECOND-TEXT").unwrap();
    team.sync_all();
    let folder = tempfile::tempdir().unwrap();
    let to = folder.path().join("bid.zip");
    assert_eq!(authority.final_polish(wp).unwrap().tender_status, TenderStatus::Open);
    assert_eq!(authority.save_bid_pack(wp, &to).unwrap_err().code, ErrorCode::NotFound);

    let again = authority.release_bid(wp).unwrap();
    assert_eq!(again.round, 2);
    assert_eq!(again.bid_pack.unwrap().file_name, "Gas Pipeline EPC, Lot 2 - round 2.zip");
    authority.save_bid_pack(wp, &to).unwrap();
    assert!(docx_text(&pack_parts(&fs::read(&to).unwrap())[0].1).contains("HSE-SECOND-TEXT"));
}

#[test]
fn fr_36_a_section_draft_that_has_not_reached_this_pc_stops_the_release() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    answer(&team.hse_lead, wp, hse_section(), "HSE-TEXT", &[]);
    team.hse_lead.app().sync().unwrap();
    let objects = team.workpack_dir.join(wp.to_string()).join("objects");
    let aside = team.workpack_dir.with_file_name("not synced yet");
    fs::rename(&objects, &aside).unwrap();
    team.authority.app().sync().unwrap();
    make_ready(&team, wp);

    let authority = team.authority.app();
    assert_eq!(authority.release_bid(wp).unwrap_err().code, ErrorCode::Unavailable);
    let polish = authority.final_polish(wp).unwrap();
    assert_ne!(polish.tender_status, TenderStatus::Approved);
    assert_eq!(polish.bid_pack, None);

    fs::remove_dir_all(&objects).ok();
    fs::rename(&aside, &objects).unwrap();
    authority.sync().unwrap();
    assert_eq!(authority.release_bid(wp).unwrap().tender_status, TenderStatus::Approved);
    assert!(released_text(authority, wp).contains("HSE-TEXT"));
}

#[test]
fn fr_93_the_layout_check_names_the_sections_it_cannot_read() {
    let team = Team::enrolled();
    let wp = ready_tender(&team);
    let check = team.authority.app().layout_check_view(wp).unwrap();
    assert_eq!(check.unread, [kotev_domain::org::Department::Hse]);
}

#[test]
fn a_downloaded_draft_carries_the_extension_of_its_content() {
    let team = Team::enrolled();
    let wp = ready_tender(&team);
    let app = team.authority.app();
    let sections = app.authority_desk(wp).unwrap().sections;
    let latest = sections.iter().filter_map(|s| s.versions.last());
    let mut found: Vec<_> =
        latest.map(|v| app.download_section_version_view(wp, v.version_id).unwrap().extension).collect();
    found.sort_unstable();
    assert_eq!(found, ["pdf", "txt"]);
}
