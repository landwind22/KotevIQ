//! End-to-end verification of Work Pack system functions: creation, listing, joining,
//! on-demand sync, FR-86 private-vs-publishable section drafts, KIQ2 AEAD sealing, and
//! C-11 department isolation on draft downloads.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use common::{Team, hse_section, open_tender};
use kotev_desktop::ErrorCode;
use kotev_domain::event::{DeadlineConfirmed, EventBody};
use kotev_domain::ids::WorkpackId;
use kotev_domain::org::Department;
use kotev_domain::time::Deadline;
use kotev_testkit::fixtures::{text, ts, tz};
use sha2::{Digest as _, Sha256};

#[test]
fn workpack_create_list_sync_publish_and_download_enforce_c11_and_fr86() {
    let team = Team::enrolled();
    let initial_id = open_tender(&team);
    team.sync_all();

    // Bid Manager creates a second Work Pack; sequencer must still be the Authority's PC.
    let bm_created = team
        .bid_manager
        .app()
        .create_workpack_view("Offshore Metering Upgrade", Some("Delta EPC"), Some("RFQ-2027-09"), Some("Nigeria"))
        .unwrap();
    assert_eq!(bm_created.title.as_str(), "Offshore Metering Upgrade");
    assert_eq!(bm_created.total_sections, 5);
    assert_eq!(bm_created.key_epoch, 1);

    // Department Lead cannot open a new Work Pack.
    let lead_err = team.hse_lead.app().create_workpack_view("Unauthorised Tender", None, None, None).unwrap_err();
    assert_eq!(lead_err.code, ErrorCode::NotAllowed);

    // Push from Bid Manager and pull onto Authority via on-demand sync_workpack_view.
    let bm_sync = team.bid_manager.app().sync_workpack_view().unwrap();
    assert!(!bm_sync.offline);
    assert!(bm_sync.pushed_objects >= 1);

    let auth_sync = team.authority.app().sync_workpack_view().unwrap();
    assert!(!auth_sync.offline);
    assert!(auth_sync.pulled_events >= 1);

    // Authority confirms the deadline on the Bid Manager's Work Pack (proves Authority is sequencer).
    team.authority
        .app()
        .execute(
            bm_created.tender_id,
            EventBody::DeadlineConfirmed(DeadlineConfirmed {
                deadline: Deadline { at: ts("2027-04-01T15:00:00Z"), tz: tz("Africa/Lagos") },
                submission_method: text("Portal"),
            }),
        )
        .unwrap();

    // list_workpacks_view returns both Work Packs with shared_folder transport mode.
    let listed = team.authority.app().list_workpacks_view().unwrap();
    assert_eq!(listed.transport_mode, "shared_folder");
    assert_eq!(listed.workpacks.len(), 2);
    assert!(listed.workpacks.iter().any(|w| w.tender_id == initial_id));
    assert!(listed.workpacks.iter().any(|w| w.tender_id == bm_created.tender_id));

    // HSE lead cannot publish a draft while section is private (FR-86).
    let draft_bytes = b"HSE Section Draft v2 - ISO 45001:2018 & Permit-to-Work Procedure.";
    let draft_b64 = BASE64.encode(draft_bytes);
    let private_err = team.hse_lead.app().publish_section_version_view(initial_id, &draft_b64).unwrap_err();
    assert_eq!(private_err.code, ErrorCode::NotAllowed);

    // Enable publishing (FR-86) and seal + publish the encrypted draft.
    let ws_pub = team.hse_lead.app().set_section_publishable_view(initial_id, true).unwrap();
    assert_eq!(ws_pub.section.section_id, hse_section());
    let ws_after = team.hse_lead.app().publish_section_version_view(initial_id, &draft_b64).unwrap();
    let published_version = ws_after.section.versions.last().unwrap();
    assert!(published_version.seq >= 2);

    // Reject empty or malformed base64 drafts.
    assert_eq!(
        team.hse_lead.app().publish_section_version_view(initial_id, "   ").unwrap_err().code,
        ErrorCode::Invalid
    );
    assert_eq!(
        team.hse_lead.app().publish_section_version_view(initial_id, "not!valid!base64").unwrap_err().code,
        ErrorCode::Invalid
    );

    // HSE pushes sealed ciphertext + event; Authority & Finance pull.
    let hse_sync = team.hse_lead.app().sync_workpack_view().unwrap();
    assert!(hse_sync.pushed_objects >= 1);

    let auth_pull = team.authority.app().sync_workpack_view().unwrap();
    assert!(auth_pull.pulled_sections >= 1);
    let _ = team.finance_lead.app().sync_workpack_view().unwrap();

    // Authority decrypts and downloads HSE's published section draft byte-for-byte.
    let expected_sha = hex::encode(Sha256::digest(draft_bytes));
    let downloaded =
        team.authority.app().download_section_version_view(initial_id, published_version.version_id).unwrap();
    assert_eq!(downloaded.department, Department::Hse);
    assert_eq!(downloaded.seq, published_version.seq);
    assert_eq!(downloaded.size_bytes as usize, draft_bytes.len());
    assert_eq!(downloaded.sha256.as_str(), expected_sha);
    assert_eq!(BASE64.decode(&downloaded.content_base64).unwrap(), draft_bytes);

    // HSE lead can download their own published version.
    let self_dl = team.hse_lead.app().download_section_version_view(initial_id, published_version.version_id).unwrap();
    assert_eq!(self_dl.sha256.as_str(), expected_sha);

    // Finance lead is refused download of HSE's version (C-11 department isolation).
    let cross_dept_err =
        team.finance_lead.app().download_section_version_view(initial_id, published_version.version_id).unwrap_err();
    assert_eq!(cross_dept_err.code, ErrorCode::NotAllowed);
}

#[test]
fn join_workpack_view_pulls_and_remembers_a_workpack_by_id_and_refuses_unknown() {
    let team = Team::enrolled();
    let created = team
        .authority
        .app()
        .create_workpack_view("Gas Compression Station", Some("Coastal Energy"), Some("ITT-2027-44"), Some("Nigeria"))
        .unwrap();
    team.authority.app().sync().unwrap();

    // HSE lead has not synced yet, so list_workpacks is empty.
    assert_eq!(team.hse_lead.app().list_workpacks_view().unwrap().workpacks.len(), 0);

    // Joining an unknown 64-hex Work Pack ID fails cleanly without remembering junk.
    let missing_id = WorkpackId::from_bytes([0xee; 32]);
    let missing_err = team.hse_lead.app().join_workpack_view(missing_id).unwrap_err();
    assert_eq!(missing_err.code, ErrorCode::NotFound);
    assert_eq!(team.hse_lead.app().list_workpacks_view().unwrap().workpacks.len(), 0);

    // Joining the real Work Pack ID pulls keys + creation event and remembers it.
    let joined = team.hse_lead.app().join_workpack_view(created.tender_id).unwrap();
    assert_eq!(joined.tender_id, created.tender_id);
    assert_eq!(joined.title.as_str(), "Gas Compression Station");
    assert_eq!(team.hse_lead.app().list_workpacks_view().unwrap().workpacks.len(), 1);
}
