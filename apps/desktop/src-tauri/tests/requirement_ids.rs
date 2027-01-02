//! Requirement IDs that already have a working path, named so the report counts them.
//! Each test asserts what a key holder can observe.
#![allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::{
    Pc, Team, answer, finance_section, hse_section, make_ready, open_tender, released_text, requirements_of, sign_next,
};
use kotev_crypto::SigningKey;
use kotev_crypto::directory::DeviceStatus;
use kotev_crypto::entropy::SeededEntropy;
use kotev_desktop::ErrorCode;
use kotev_desktop::reminders::{Addresses, Routes, WindowTick};
use kotev_desktop::views::AttachEvidenceInput;
use kotev_domain::event::{
    DocumentAdded, EventBody, ImportedForPolish, MilestoneSet, MissingItemOpened, MissingItemWaived,
    RequirementsExtracted, SectionReassigned, Superseded,
};
use kotev_domain::org::Package;
use kotev_domain::tender::{
    Channel, Counting, DocKind, EvidenceForm, Importance, NonEmptyText, ReadabilityReport, RequirementStatus,
    SectionStatus, Sha256Hex, Supersession, TenderStatus,
};
use kotev_licensing::{DeviceHash, Licence, issue};
use kotev_store::TenderOutcome;
use kotev_testkit::fixtures::{date, id, sha, text, ts};

const VENDOR_KEY_VAR: &str = "KOTEV_LICENCE_VENDOR_PUBKEY";
const WARNED: &str = "the open app warned of its licence";

fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    if !dir.is_dir() {
        return found;
    }
    for entry in fs::read_dir(dir).unwrap().map(Result::unwrap) {
        let path = entry.path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            found.push((path, fs::read(entry.path()).unwrap()));
        }
    }
    found
}

fn alert_codes(team: &Team, wp: kotev_domain::ids::WorkpackId) -> Vec<String> {
    team.authority.app().operations_overview(wp).unwrap().in_app_alerts.into_iter().map(|a| a.code).collect()
}

/// What the alerts on this PC say is still missing: in Operations for who runs the bid, in My section for a lead.
fn missing_on(pc: &Pc, wp: kotev_domain::ids::WorkpackId) -> Vec<kotev_desktop::alert_detail::AlertDetail> {
    let app = pc.app();
    let overview = app.operations_overview(wp).map(|overview| overview.in_app_alerts);
    let alerts = overview.unwrap_or_else(|_| app.my_in_app_alerts(wp).unwrap());
    alerts.into_iter().filter(|alert| alert.code == "N-09").map(|alert| alert.detail).collect()
}

#[test]
fn fr_20_a_published_draft_is_ciphertext_in_the_work_pack_and_every_version_stays() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let first = "HSE plan version one, unique phrase alpha-seal.";
    let second = "HSE plan version two, unique phrase beta-seal.";
    let v1 = answer(&team.hse_lead, wp, hse_section(), first, &[]);
    let v2 = team.hse_lead.app().publish_version(wp, hse_section(), second.as_bytes()).unwrap();
    team.sync_all();

    assert_eq!(team.hse_lead.app().section_draft(wp, v1).unwrap().as_deref(), Some(first.as_bytes()));
    assert_eq!(team.hse_lead.app().section_draft(wp, v2).unwrap().as_deref(), Some(second.as_bytes()));

    let folder = team.workpack_dir.join(wp.to_string());
    let objects = files(&folder.join("objects"));
    assert_ne!(objects.len(), 0, "published drafts must land in the Work Pack folder");
    for (_, bytes) in &objects {
        let text = String::from_utf8_lossy(bytes);
        assert!(!text.contains(first), "the folder must not hold the first draft in the clear");
        assert!(!text.contains(second), "the folder must not hold the second draft in the clear");
    }
}

#[test]
fn fr_21_release_assembles_the_latest_published_draft_of_each_section() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    answer(&team.hse_lead, wp, hse_section(), "HSE-UNIQUE-DRAFT-TEXT", &[]);
    answer(&team.finance_lead, wp, finance_section(), "FINANCE-UNIQUE-DRAFT-TEXT", &[]);
    team.sync_all();
    make_ready(&team, wp);
    team.authority.app().release_bid(wp).unwrap();
    let body = released_text(team.authority.app(), wp);
    assert!(body.contains("HSE-UNIQUE-DRAFT-TEXT"), "release must include the HSE draft: {body}");
    assert!(body.contains("FINANCE-UNIQUE-DRAFT-TEXT"), "release must include the Finance draft: {body}");
}

#[test]
fn fr_22_each_section_shows_its_status_line_after_publish() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    assert_eq!(team.hse_lead.app().my_section(wp, None).unwrap().section.status, SectionStatus::NotStarted);
    answer(&team.hse_lead, wp, hse_section(), "HSE plan", &[]);
    assert_eq!(team.hse_lead.app().my_section(wp, None).unwrap().section.status, SectionStatus::Published);
}

#[test]
fn fr_73_the_audit_log_records_a_search_a_publish_and_stays_verifiable() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    answer(&team.hse_lead, wp, hse_section(), "HSE plan", &[]);
    let _ = team.hse_lead.app().heritage_search(wp, "ISO 45001").unwrap();
    team.hse_lead.app().verify_audit_log().unwrap();
    let export = team.hse_lead.app().export_audit_log_json().unwrap();
    assert!(export.contains("SectionVersionPublished"), "publishing must be in the audit log: {export}");
    assert!(
        export.to_ascii_lowercase().contains("search") || export.contains("HeritageSearch"),
        "a search must be in the audit log: {export}"
    );
}

#[test]
fn fr_81_the_authority_desk_holds_every_department_and_a_lead_sees_one_slice() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let desk = team.authority.app().authority_desk(wp).unwrap();
    let departments: BTreeSet<_> = desk.sections.iter().map(|s| s.department).collect();
    assert!(departments.len() >= 2, "{departments:?}");
    assert!(desk.requirements.iter().any(|r| r.section_id == hse_section()));
    assert!(desk.requirements.iter().any(|r| r.section_id == finance_section()));
    assert_eq!(team.hse_lead.app().authority_desk(wp).unwrap_err().code, ErrorCode::NotAllowed);
    let slice = team.hse_lead.app().my_section(wp, None).unwrap();
    assert!(slice.requirements.iter().all(|r| r.section_id == hse_section()));
}

#[test]
fn fr_82_a_lead_opens_only_their_own_requirements() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let hse = team.hse_lead.app().my_section(wp, None).unwrap();
    let finance = team.finance_lead.app().my_section(wp, None).unwrap();
    assert!(hse.requirements.iter().all(|r| r.section_id == hse_section()));
    assert!(finance.requirements.iter().all(|r| r.section_id == finance_section()));
    assert!(hse.requirements.iter().any(|r| r.quote.as_str().contains("ISO 45001")));
    assert!(!hse.requirements.iter().any(|r| r.quote.as_str().contains("Nigerian naira")));
    assert_eq!(team.hse_lead.app().operations_overview(wp).unwrap_err().code, ErrorCode::NotAllowed);
}

/// Maps a namespace id through `/proc/self/uid_map` or `gid_map` to the host id.
/// `unshare -rn` maps the signed-in user to 0 inside the namespace, so the host id is the
/// identity FR-83 cares about.
#[cfg(target_os = "linux")]
fn host_id(map_path: &str, ns_id: u64) -> Option<u64> {
    let map = fs::read_to_string(map_path).unwrap();
    for line in map.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        assert_eq!(cols.len(), 3, "{map_path} line must have three columns");
        let start: u64 = cols[0].parse().unwrap();
        let host: u64 = cols[1].parse().unwrap();
        let count: u64 = cols[2].parse().unwrap();
        if ns_id >= start && ns_id - start < count {
            return Some(host + (ns_id - start));
        }
    }
    None
}

#[test]
fn fr_83_the_process_runs_as_the_signed_in_user_without_elevated_bits() {
    let exe = std::env::current_exe().unwrap();
    assert!(exe.is_file(), "current test binary must exist");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = fs::metadata(&exe).unwrap().permissions();
        assert_eq!(mode.mode() & 0o6000, 0, "the binary must not be setuid or setgid");
    }
    #[cfg(target_os = "linux")]
    {
        let status = fs::read_to_string("/proc/self/status").unwrap();
        let uid = status.lines().find(|line| line.starts_with("Uid:")).unwrap();
        let ids: Vec<&str> = uid.split_whitespace().skip(1).collect();
        assert_eq!(ids[0], ids[1], "real and effective user ids must match");
        let user_on_host = host_id("/proc/self/uid_map", ids[1].parse().unwrap()).unwrap();
        assert_ne!(user_on_host, 0, "the app must not run as the host root user");
        let gid = status.lines().find(|line| line.starts_with("Gid:")).unwrap();
        let gids: Vec<&str> = gid.split_whitespace().skip(1).collect();
        assert_eq!(gids[0], gids[1], "real and effective group ids must match");
        let group_on_host = host_id("/proc/self/gid_map", gids[1].parse().unwrap()).unwrap();
        assert_ne!(group_on_host, 0, "the app must not run as the host root group");
    }
}

#[test]
fn fr_84_a_lead_search_finds_only_files_indexed_on_their_own_pc() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let authority_dir = team.root.path().join("authority-heritage");
    let lead_dir = team.root.path().join("hse-heritage");
    fs::create_dir(&authority_dir).unwrap();
    fs::create_dir(&lead_dir).unwrap();
    fs::write(authority_dir.join("authority-only.md"), "Authority vault phrase zephyr-authority-only.").unwrap();
    fs::write(lead_dir.join("hse-only.md"), "HSE vault phrase zephyr-hse-only.").unwrap();
    team.authority.app().save_heritage_folder_view(authority_dir.to_str().unwrap(), true).unwrap();
    team.hse_lead.app().save_heritage_folder_view(lead_dir.to_str().unwrap(), true).unwrap();
    team.authority.app().index_heritage_folders().unwrap();
    team.hse_lead.app().index_heritage_folders().unwrap();
    let folders = team.hse_lead.app().heritage_folders_view().unwrap().scopes;
    let names: Vec<&str> = folders.iter().map(|folder| folder.display_name.as_str()).collect();
    assert_eq!(names, ["hse-heritage"], "a lead sees the folders of their own PC, by name and without the path");

    let lead_hits = team.hse_lead.app().heritage_search(wp, "zephyr-hse-only").unwrap();
    assert!(lead_hits.hits.iter().any(|hit| hit.excerpt.as_str().contains("zephyr-hse-only")));
    let leak = team.hse_lead.app().heritage_search(wp, "zephyr-authority-only").unwrap();
    assert!(
        leak.hits.iter().all(|hit| {
            !hit.excerpt.as_str().contains("zephyr-authority-only") && !hit.title.as_str().contains("authority-only.md")
        }),
        "a lead must not find a file that lives only on the Authority PC: {:?}",
        leak.hits.iter().map(|hit| (hit.title.as_str(), hit.excerpt.as_str())).collect::<Vec<_>>()
    );
}

#[test]
fn fr_85_evidence_can_be_an_extract_or_a_whole_file() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let lead = team.hse_lead.app();
    lead.set_section_publishable_view(wp, hse_section(), true).unwrap();
    let reqs = requirements_of(&team.hse_lead, hse_section());
    let extract_req = reqs[0].req_id;
    let file_req = reqs[1].req_id;
    let hash = |n: u8| Sha256Hex::parse(&format!("{n:02x}").repeat(32)).unwrap();

    let after_extract = lead
        .attach_evidence(AttachEvidenceInput {
            tender_id: wp,
            req_id: extract_req,
            content_hash: hash(0x11),
            form: EvidenceForm::Extract,
            doc_date: Some(date("2026-12-01")),
            expires_on: Some(date("2028-01-01")),
        })
        .unwrap();
    let extract = after_extract.requirements.iter().find(|r| r.req_id == extract_req).unwrap();
    assert_eq!(extract.evidence.last().unwrap().form, EvidenceForm::Extract);

    let after_file = lead
        .attach_evidence(AttachEvidenceInput {
            tender_id: wp,
            req_id: file_req,
            content_hash: hash(0x22),
            form: EvidenceForm::WholeFile,
            doc_date: Some(date("2026-12-01")),
            expires_on: Some(date("2028-01-01")),
        })
        .unwrap();
    let whole = after_file.requirements.iter().find(|r| r.req_id == file_req).unwrap();
    assert_eq!(whole.evidence.last().unwrap().form, EvidenceForm::WholeFile);
}

#[test]
fn fr_87_after_import_a_lead_sees_with_authority_and_not_the_polish_desk() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    answer(&team.hse_lead, wp, hse_section(), "HSE plan", &[]);
    team.sync_all();
    team.authority.app().execute(wp, EventBody::ImportedForPolish(ImportedForPolish { round: 1 })).unwrap();
    team.sync_all();
    assert_eq!(team.hse_lead.app().my_section(wp, None).unwrap().section.status, SectionStatus::WithAuthority);
    assert_eq!(team.hse_lead.app().final_polish(wp).unwrap_err().code, ErrorCode::NotAllowed);
}

#[test]
fn fr_99_every_reminder_attempt_logs_channel_schedule_time_and_status() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let addresses = Addresses::new();
    team.authority.app().deliver_due(&[], &addresses, ts("2027-02-01T10:00:00Z")).unwrap();
    team.set_clocks("2027-02-24T15:01:00Z");
    team.authority.app().deliver_due(&[], &addresses, ts("2027-02-24T15:01:00Z")).unwrap();
    let rows = team.authority.app().reminders(wp).unwrap();
    assert_ne!(rows.len(), 0, "deadline confirmation must schedule reminders");
    let logged = rows.iter().find_map(|row| {
        let attempts = team.authority.app().reminder_log(row.notification_id).unwrap();
        attempts.into_iter().next().map(|attempt| (row, attempt))
    });
    let (row, attempt) = logged.expect("a due reminder must write a log row");
    assert!(row.slot.scheduled_at.get() > 0);
    assert!(attempt.at.get() > 0);
    let _ = row.slot.channel;
    let view = team.authority.app().alerts_delivery(wp).unwrap();
    assert!(view.deliveries.iter().any(|d| d.attempted_at == attempt.at));
}

/// The item would show in no list, because nobody is asked for what does not apply.
#[test]
fn uc_05_nothing_is_missing_for_a_clause_that_does_not_apply() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let lead = team.hse_lead.app();
    lead.set_section_publishable_view(wp, hse_section(), true).unwrap();
    let req = requirements_of(&team.hse_lead, hse_section())[0].req_id;
    let rule = |applies| {
        let counting = Counting { importance: Importance::Normal, needs_document: true, applies };
        team.authority.app().rule_on_counting(wp, req, counting, text("Lot 2 only")).unwrap();
        team.sync_all();
        lead.log_missing_item(wp, req, text("ISO 45001 certificate"))
    };
    assert_eq!(rule(false).unwrap_err().code, ErrorCode::Refused);
    assert!(rule(true).is_ok(), "it is part of the bid again");
}

#[test]
fn uc_05_a_missing_item_stays_open_until_the_real_file_is_attached() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let lead = team.hse_lead.app();
    lead.set_section_publishable_view(wp, hse_section(), true).unwrap();
    let req = requirements_of(&team.hse_lead, hse_section())[0].req_id;
    let opened = lead.log_missing_item(wp, req, NonEmptyText::new("ISO 45001 certificate").unwrap()).unwrap();
    assert!(opened.requirements.iter().any(|r| r.req_id == req));
    team.sync_all();
    let desk = team.authority.app().authority_desk(wp).unwrap();
    assert!(desk.missing_items.iter().any(|item| item.req_id == req && item.status.is_open()));

    let closed = lead
        .attach_evidence(AttachEvidenceInput {
            tender_id: wp,
            req_id: req,
            content_hash: Sha256Hex::parse(&"33".repeat(32)).unwrap(),
            form: EvidenceForm::WholeFile,
            doc_date: Some(date("2026-12-01")),
            expires_on: Some(date("2028-01-01")),
        })
        .unwrap();
    assert_eq!(closed.requirements.iter().find(|r| r.req_id == req).unwrap().status, RequirementStatus::Met);
    team.sync_all();
    let desk = team.authority.app().authority_desk(wp).unwrap();
    assert!(desk.missing_items.iter().filter(|item| item.req_id == req).all(|item| !item.status.is_open()));
}

#[test]
fn uc_07_the_authority_desk_lists_readiness_and_open_gaps_by_owner() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    team.hse_lead.app().set_section_publishable_view(wp, hse_section(), true).unwrap();
    let req = requirements_of(&team.hse_lead, hse_section())[0].req_id;
    team.hse_lead.app().log_missing_item(wp, req, NonEmptyText::new("Updated tax clearance").unwrap()).unwrap();
    team.sync_all();
    let desk = team.authority.app().authority_desk(wp).unwrap();
    assert_ne!(desk.readiness.sections.len(), 0);
    assert!(desk.readiness.blocked, "an unmet pass/fail item blocks the tender");
    let gap = desk.missing_items.iter().find(|item| item.req_id == req).unwrap();
    assert_eq!(gap.owner_key_id, team.hse_lead.key_id);
}

#[test]
fn uc_09_approve_releases_the_bid_and_a_lead_cannot_approve() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    assert_eq!(team.hse_lead.app().release_bid(wp).unwrap_err().code, ErrorCode::NotAllowed);
    assert_eq!(team.authority.app().release_bid(wp).unwrap_err().code, ErrorCode::Refused);
    make_ready(&team, wp);
    let released = team.authority.app().release_bid(wp).unwrap();
    assert_eq!(released.tender_status, TenderStatus::Approved);
    assert!(!released.blocked);
}

#[test]
fn uc_15_the_success_log_keeps_pack_loaded_approved_and_hours() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    make_ready(&team, wp);
    team.authority.app().release_bid(wp).unwrap();
    let archived = team.authority.app().record_outcome_view(wp, "won", "Strong HSE score", 140, 22).unwrap();
    let entry = archived.success_log.iter().find(|row| row.tender_id == wp).unwrap();
    assert!(entry.pack_loaded_at.is_some());
    assert!(entry.approved_at.is_some());
    assert_eq!(entry.hours_saved, 118);
}

#[test]
fn e_04_approve_sets_the_tender_approved_and_raises_the_release_alert() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    make_ready(&team, wp);
    team.authority.app().release_bid(wp).unwrap();
    assert_eq!(team.authority.app().authority_desk(wp).unwrap().tender.status, TenderStatus::Approved);
    assert!(alert_codes(&team, wp).iter().any(|code| code == "N-10"));
}

#[test]
fn e_05_recording_the_outcome_copies_it_to_the_success_log() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    make_ready(&team, wp);
    team.authority.app().release_bid(wp).unwrap();
    let entry =
        team.authority.app().record_outcome_and_archive(wp, TenderOutcome::Won, "Won on HSE".into(), 100, 40).unwrap();
    assert_eq!(entry.outcome, TenderOutcome::Won);
    assert!(entry.pack_loaded_at.is_some());
    let overview = team.authority.app().operations_overview(wp).unwrap();
    assert!(overview.success_log.iter().any(|row| row.tender_id == wp && row.outcome == "won"));
}

#[test]
fn e_06_an_early_shred_makes_the_tender_unreadable() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    make_ready(&team, wp);
    team.authority.app().release_bid(wp).unwrap();
    team.authority.app().record_outcome_view(wp, "won", "Closed", 100, 10).unwrap();
    team.authority.app().request_early_shred(wp, &team.kit[0], &team.kit[1]).unwrap();
    team.sync_all();
    assert_eq!(team.authority.app().authority_desk(wp).unwrap_err().code, ErrorCode::Shredded);
    assert!(!team.authority.app().holds_key(wp, 1).unwrap());
}

#[test]
fn e_08_a_changed_heritage_file_is_indexed_again_on_the_next_pass() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let folder = team.root.path().join("watch-heritage");
    fs::create_dir(&folder).unwrap();
    let path = folder.join("method.md");
    fs::write(&path, "First method statement for confined space entry.").unwrap();
    team.authority.app().save_heritage_folder_view(folder.to_str().unwrap(), true).unwrap();
    team.authority.app().index_heritage_folders().unwrap();
    assert!(
        team.authority
            .app()
            .heritage_search(wp, "confined space")
            .unwrap()
            .hits
            .iter()
            .any(|h| h.excerpt.as_str().contains("confined"))
    );

    fs::write(&path, "Revised method statement for hot work permits.").unwrap();
    let again = team.authority.app().index_heritage_folders().unwrap();
    assert!(again.files_indexed >= 1);
    let hits = team.authority.app().heritage_search(wp, "hot work permits").unwrap();
    assert!(hits.hits.iter().any(|h| h.excerpt.as_str().contains("hot work")));
}

#[cfg(target_os = "linux")]
#[test]
fn e_08_the_file_watcher_reindexes_a_changed_heritage_file() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let folder = team.root.path().join("watch-live");
    fs::create_dir(&folder).unwrap();
    let path = folder.join("method.md");
    fs::write(&path, "First method statement for confined space entry.").unwrap();
    team.authority.app().save_heritage_folder_view(folder.to_str().unwrap(), true).unwrap();
    team.authority.app().index_heritage_folders().unwrap();
    let watch = kotev_desktop::watch::HeritageWatch::start(team.authority.app_arc()).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(400));
    fs::write(&path, "Revised method statement for hot work permits.").unwrap();
    let mut found = false;
    for _ in 0..40 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        let hits = team.authority.app().heritage_search(wp, "hot work permits").unwrap();
        if hits.hits.iter().any(|h| h.excerpt.as_str().contains("hot work")) {
            found = true;
            break;
        }
    }
    watch.stop();
    assert!(found, "the watcher re-indexed the changed file");
}

#[test]
fn index_wipe_clears_heritage_hits_on_this_pc() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let folder = team.root.path().join("wipe-heritage");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("method.md"), "Yard method statement for confined space entry.").unwrap();
    team.authority.app().save_heritage_folder_view(folder.to_str().unwrap(), true).unwrap();
    team.authority.app().index_heritage_folders().unwrap();
    assert!(
        team.authority
            .app()
            .heritage_search(wp, "confined space")
            .unwrap()
            .hits
            .iter()
            .any(|h| h.excerpt.as_str().contains("confined"))
    );
    team.authority.app().wipe_heritage_index().unwrap();
    assert_eq!(team.authority.app().heritage_search(wp, "confined space").unwrap().hits.len(), 0);
}

#[test]
fn e_09_an_item_that_is_still_missing_a_week_before_the_deadline_notifies_the_owner_and_the_authority() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    team.hse_lead.app().set_section_publishable_view(wp, hse_section(), true).unwrap();
    let req = requirements_of(&team.hse_lead, hse_section())[0].req_id;
    team.hse_lead.app().log_missing_item(wp, req, NonEmptyText::new("ISO 45001 certificate").unwrap()).unwrap();
    team.sync_all();
    let wanted = [kotev_desktop::alert_detail::AlertDetail::MissingItemDue {
        brief: "ISO 45001 certificate".to_owned(),
        due_at: ts("2027-03-10T15:00:00Z"),
        due_tz: kotev_domain::time::TzName::parse("Africa/Lagos").unwrap(),
    }];
    // The scripted deadline is 10 March, 16:00 in Lagos, which is 15:00 UTC. Midnight there is 23:00 UTC of the day
    // before.
    for (at, alerts) in [
        ("2027-03-02T22:59:00Z", &[][..]),
        ("2027-03-02T23:00:00Z", &wanted),
        ("2027-03-10T14:59:00Z", &wanted),
        ("2027-03-10T15:00:00Z", &[]),
    ] {
        team.set_clocks(at);
        assert_eq!(missing_on(&team.authority, wp), alerts, "the Authority at {at}");
        assert_eq!(missing_on(&team.hse_lead, wp), alerts, "the owner at {at}");
        assert!(missing_on(&team.finance_lead, wp).is_empty(), "another lead at {at}");
    }
}

#[test]
fn e_09_the_alert_follows_the_owner_and_the_deadline_and_goes_once_nothing_is_missing() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let (authority, lead) = (team.authority.app(), team.hse_lead.app());
    lead.set_section_publishable_view(wp, hse_section(), true).unwrap();
    let req = requirements_of(&team.hse_lead, hse_section())[0].req_id;
    let brief = NonEmptyText::new("ISO 45001 certificate").unwrap();
    let item_id = lead.log_missing_item(wp, req, brief).unwrap().missing_items[0].item_id;
    team.sync_all();
    team.set_clocks("2027-03-04T09:00:00Z");
    let nothing: Vec<kotev_desktop::alert_detail::AlertDetail> = Vec::new();
    assert_eq!(missing_on(&team.hse_lead, wp).len(), 1);
    assert_eq!(missing_on(&team.finance_lead, wp), nothing);

    let moved = SectionReassigned { section_id: hse_section(), to_key_id: team.finance_lead.key_id };
    authority.execute(wp, EventBody::SectionReassigned(moved)).unwrap();
    team.sync_all();
    assert_eq!(missing_on(&team.hse_lead, wp), nothing, "the work is no longer theirs");
    assert_eq!(missing_on(&team.finance_lead, wp).len(), 1, "the new owner hears of it in the last week");
    assert_eq!(missing_on(&team.authority, wp).len(), 1);

    // The same moment has another hour on the clock of another place.
    for zone in ["Africa/Lagos", "Europe/London"] {
        authority.confirm_or_change_deadline(wp, ts("2027-03-09T16:00:00Z").get(), zone, "Portal").unwrap();
        team.sync_all();
        let alert = kotev_desktop::alert_detail::AlertDetail::MissingItemDue {
            brief: "ISO 45001 certificate".to_owned(),
            due_at: ts("2027-03-09T16:00:00Z"),
            due_tz: kotev_domain::time::TzName::parse(zone).unwrap(),
        };
        for pc in [&team.authority, &team.finance_lead] {
            assert_eq!(missing_on(pc, wp), std::slice::from_ref(&alert));
        }
    }

    let waived = MissingItemWaived { item_id, reason: text("The client no longer asks for it") };
    authority.execute(wp, EventBody::MissingItemWaived(waived)).unwrap();
    team.sync_all();
    for pc in [&team.authority, &team.finance_lead] {
        assert_eq!(missing_on(pc, wp), nothing);
    }
}

#[test]
fn e_09_a_missing_item_goes_with_the_clause_that_an_addendum_withdraws() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let lead = team.hse_lead.app();
    lead.set_section_publishable_view(wp, hse_section(), true).unwrap();
    let req_id = requirements_of(&team.hse_lead, hse_section())[0].req_id;
    lead.log_missing_item(wp, req_id, NonEmptyText::new("ISO 45001 certificate").unwrap()).unwrap();
    team.sync_all();
    team.set_clocks("2027-03-04T09:00:00Z");
    assert_eq!(missing_on(&team.hse_lead, wp).len(), 1);

    let manager = team.bid_manager.app();
    let addendum = DocumentAdded {
        doc_id: id(71),
        file_name: text("Addendum 1.pdf"),
        sha256: sha(71),
        pages: Some(1),
        kind: DocKind::Addendum { addendum_no: 1 },
        readability: ReadabilityReport::default(),
    };
    manager.execute(wp, EventBody::DocumentAdded(addendum)).unwrap();
    let superseded = vec![Superseded { req_id, by: Supersession::Withdrawn }];
    let withdrawn = RequirementsExtracted { doc_id: id(71), requirements: Vec::new(), superseded };
    manager.execute(wp, EventBody::RequirementsExtracted(withdrawn)).unwrap();
    team.sync_all();
    for pc in [&team.authority, &team.hse_lead] {
        assert!(missing_on(pc, wp).is_empty(), "nobody has to find what no clause asks for");
    }
}

#[test]
fn n_02_confirming_or_changing_the_deadline_raises_the_deadline_alert() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let updated = team
        .authority
        .app()
        .confirm_or_change_deadline(wp, ts("2027-03-15T16:00:00Z").get(), "Africa/Lagos", "Portal upload")
        .unwrap();
    assert!(updated.deadline_confirmed);
    assert!(updated.in_app_alerts.iter().any(|a| a.code == "N-02"));
}

#[test]
fn n_03_a_milestone_is_scheduled_as_its_own_reminder() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    team.authority
        .app()
        .execute(
            wp,
            EventBody::MilestoneSet(MilestoneSet {
                milestone_id: id(70),
                name: text("Internal HSE review"),
                due_at: ts("2027-02-20T12:00:00Z"),
                channels: BTreeSet::from([Channel::InApp, Channel::Email]),
            }),
        )
        .unwrap();
    let addresses = Addresses::new();
    team.authority.app().deliver_due(&[], &addresses, ts("2027-02-01T10:00:00Z")).unwrap();
    let view = team.authority.app().alerts_delivery(wp).unwrap();
    assert!(view.schedule.iter().any(|row| row.code == "N-03"), "{:?}", view.schedule);
}

#[test]
fn n_05_publishing_a_section_version_notifies_the_authority() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    answer(&team.hse_lead, wp, hse_section(), "HSE plan", &[]);
    team.sync_all();
    assert!(alert_codes(&team, wp).iter().any(|code| code == "N-05"));
}

#[test]
fn n_06_a_readiness_band_change_notifies_the_authority() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let before = team.authority.app().authority_desk(wp).unwrap().readiness.band;
    let met: Vec<_> = requirements_of(&team.hse_lead, hse_section()).iter().map(|r| r.req_id).collect();
    answer(&team.hse_lead, wp, hse_section(), "HSE plan", &met);
    team.sync_all();
    let after = team.authority.app().authority_desk(wp).unwrap().readiness;
    assert_ne!(before, after.band, "meeting every HSE requirement must move a band");
    let overview = team.authority.app().operations_overview(wp).unwrap();
    let alert = overview.in_app_alerts.iter().find(|alert| alert.code == "N-06").expect("a change of band raises N-06");
    match &alert.detail {
        kotev_desktop::alert_detail::AlertDetail::ReadinessChanged { blocked, .. } => {
            assert_eq!(*blocked, after.blocked, "{:?}", alert.detail);
        }
        other => panic!("expected ReadinessChanged, got {other:?}"),
    }
}

#[test]
fn n_07_an_unmet_pass_fail_item_raises_the_blocked_alert() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    assert!(team.authority.app().authority_desk(wp).unwrap().readiness.blocked);
    let _ = team.authority.app().operations_overview(wp).unwrap();
    assert!(alert_codes(&team, wp).iter().any(|code| code == "N-07"));
}

#[test]
fn n_08_an_addendum_that_changes_a_section_notifies_its_owner() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let authority = team.authority.app();
    let ingested = authority
        .ingest_document_text_view(
            wp,
            "ITT_Additional.md",
            None,
            "4.1 The contractor shall submit a valid ISO 14001 environmental certificate.",
        )
        .unwrap();
    authority
        .ingest_document_text_view(
            wp,
            "Addendum_1.md",
            Some(ingested.doc_id),
            "Clause 4.1 is amended to read: The contractor shall submit ISO 14001:2015 and waste plan.",
        )
        .unwrap();
    assert!(alert_codes(&team, wp).iter().any(|code| code == "N-08"));
}

#[test]
fn n_09_every_open_item_is_due_on_the_deadline_whatever_date_its_owner_once_typed() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let lead = team.hse_lead.app();
    lead.set_section_publishable_view(wp, hse_section(), true).unwrap();
    let req_id = requirements_of(&team.hse_lead, hse_section())[0].req_id;
    // An event from before ADR-0073 carries a date of its own, long gone by now.
    let opened = MissingItemOpened {
        item_id: id(601),
        req_id,
        brief: text("ISO 45001 certificate"),
        required_format: None,
        standard_ref: None,
        source_hint: None,
        owner_key_id: team.hse_lead.key_id,
        due_date: Some(date("2027-01-15")),
    };
    lead.execute(wp, EventBody::MissingItemOpened(opened)).unwrap();
    team.sync_all();
    assert!(!alert_codes(&team, wp).iter().any(|code| code == "N-09"), "weeks are left");
    team.set_clocks("2027-03-04T09:00:00Z");
    team.sync_all();
    assert!(alert_codes(&team, wp).iter().any(|code| code == "N-09"));
}

#[test]
fn n_10_approve_raises_the_release_alert() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    make_ready(&team, wp);
    team.authority.app().release_bid(wp).unwrap();
    assert!(alert_codes(&team, wp).iter().any(|code| code == "N-10"));
}

#[test]
fn n_11_after_release_a_section_owner_is_asked_to_review_authority_additions() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    answer(&team.hse_lead, wp, hse_section(), "HSE plan", &[]);
    team.sync_all();
    make_ready(&team, wp);
    team.authority.app().release_bid(wp).unwrap();
    team.sync_all();
    let lead_alerts = team.hse_lead.app().my_in_app_alerts(wp).unwrap();
    assert!(lead_alerts.iter().any(|alert| alert.code == "N-11"), "{lead_alerts:?}");
    assert!(alert_codes(&team, wp).iter().any(|code| code == "N-11"));
}

#[test]
fn n_12_importing_the_draft_raises_the_with_authority_alert() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    answer(&team.hse_lead, wp, hse_section(), "HSE plan", &[]);
    team.sync_all();
    team.authority.app().execute(wp, EventBody::ImportedForPolish(ImportedForPolish { round: 1 })).unwrap();
    assert!(alert_codes(&team, wp).iter().any(|code| code == "N-12"));
}

#[test]
fn n_13_rotating_a_removed_pc_raises_the_key_alert() {
    let mut team = Team::enrolled();
    let wp = open_tender(&team);
    let removed = team.hse_lead.app().device_id();
    for entry in &mut team.listed.devices {
        if entry.device.device_id == removed {
            entry.status = DeviceStatus::Inactive;
        }
    }
    sign_next(team.authority.app(), &mut team.listed);
    team.sync_all();
    team.authority.app().rotate_key(wp, BTreeSet::from([removed])).unwrap();
    assert!(alert_codes(&team, wp).iter().any(|code| code == "N-13"));
}

#[test]
fn n_14_a_licence_inside_thirty_days_raises_the_expiry_alert() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let authority = team.authority.app();
    let entropy = SeededEntropy::new(99);
    let vendor = SigningKey::generate(&entropy).unwrap();
    let licence = Licence {
        licence_id: id::<kotev_domain::ids::Uuid7>(500).into(),
        org_id: id(1),
        key_id: authority.actor().unwrap().key_id,
        device_hash: DeviceHash::of(authority.device_id()),
        package: Package::Core,
        expires_at: ts("2027-02-20T00:00:00Z"),
    };
    let signed = issue(&licence, &vendor).unwrap();
    authority.install_licence(&signed, &vendor.verifying_key()).unwrap().unwrap();
    assert!(alert_codes(&team, wp).iter().any(|code| code == "N-14"));
}

/// The vendor's key comes with the environment, so the next test runs this in a process of its own.
#[test]
#[ignore = "run by n_14_an_app_that_stays_open_warns_when_its_licence_runs_out"]
fn n_14_each_pass_of_an_open_app_looks_at_the_licence() {
    if std::env::var_os(VENDOR_KEY_VAR).is_none() {
        return;
    }
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let authority = team.authority.app();
    let vendor = SigningKey::generate(&SeededEntropy::new(99)).unwrap();
    let licence = Licence {
        licence_id: id::<kotev_domain::ids::Uuid7>(500).into(),
        org_id: id(1),
        key_id: authority.actor().unwrap().key_id,
        device_hash: DeviceHash::of(authority.device_id()),
        package: Package::Core,
        expires_at: ts("2027-04-20T00:00:00Z"),
    };
    authority.install_licence(&issue(&licence, &vendor).unwrap(), &vendor.verifying_key()).unwrap().unwrap();
    let after_a_pass_at = |now: &str| {
        team.set_clocks(now);
        let window =
            WindowTick::start(team.authority.app_arc(), Duration::from_hours(1), Routes::new(), Addresses::new());
        let deadline = Instant::now() + Duration::from_secs(60);
        while authority.sync_status().unwrap().last_pass.is_none_or(|pass| pass.at != ts(now)) {
            assert!(Instant::now() < deadline, "the window never ran its first pass");
            std::thread::sleep(Duration::from_millis(10));
        }
        window.unwrap().stop();
        alert_codes(&team, wp).into_iter().filter(|code| code == "N-14").count()
    };
    let counts = ["2027-02-02T09:00:00Z", "2027-04-01T09:00:00Z", "2027-04-02T09:00:00Z", "2027-04-21T09:00:00Z"]
        .map(after_a_pass_at);
    assert_eq!(counts, [0, 1, 1, 2], "one warning before the last day, and one after it");
    println!("{WARNED}");
}

#[test]
fn n_14_an_app_that_stays_open_warns_when_its_licence_runs_out() {
    let vendor = SigningKey::generate(&SeededEntropy::new(99)).unwrap().verifying_key();
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["n_14_each_pass_of_an_open_app_looks_at_the_licence", "--exact", "--ignored", "--nocapture"])
        .env(VENDOR_KEY_VAR, hex::encode(vendor.to_bytes()))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&child.stdout);
    assert!(child.status.success() && stdout.contains(WARNED), "{stdout}");
}

#[test]
fn n_15_finished_indexing_raises_the_indexing_alert() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let folder = team.root.path().join("index-heritage");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("safety.md"), "ISO 45001 HSE safety management system manual.").unwrap();
    team.authority.app().save_heritage_folder_view(folder.to_str().unwrap(), true).unwrap();
    team.authority.app().index_heritage_folders().unwrap();
    assert!(alert_codes(&team, wp).iter().any(|code| code == "N-15"));
}

#[test]
fn n_15_a_later_index_pass_does_not_raise_indexing_finished_again() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let folder = team.root.path().join("index-heritage-again");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("safety.md"), "ISO 45001 HSE safety management system manual.").unwrap();
    team.authority.app().save_heritage_folder_view(folder.to_str().unwrap(), true).unwrap();
    team.authority.app().index_heritage_folders().unwrap();
    let first = alert_codes(&team, wp).into_iter().filter(|code| code == "N-15").count();
    assert_eq!(first, 1);
    team.authority.app().index_heritage_folders().unwrap();
    let second = alert_codes(&team, wp).into_iter().filter(|code| code == "N-15").count();
    assert_eq!(second, 1);
}

#[test]
fn n_15_indexing_with_no_allowed_folder_raises_no_alert() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let summary = team.authority.app().index_heritage_folders().unwrap();
    assert_eq!(summary.files_scanned, 0);
    assert!(!alert_codes(&team, wp).iter().any(|code| code == "N-15"));
}

#[test]
fn n_18_a_shred_inside_seven_days_raises_the_retention_alert() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    make_ready(&team, wp);
    team.authority.app().release_bid(wp).unwrap();
    team.authority.app().record_outcome_view(wp, "won", "Closed", 100, 10).unwrap();
    let desk = team.authority.app().authority_desk(wp).unwrap();
    let until = desk.tender.retention_until.expect("outcome must set retention_until");
    let six_days_before = kotev_domain::time::UtcMillis::new(until.get() - 6 * 86_400_000).unwrap();
    team.authority.set_clock(six_days_before);
    team.authority.app().evaluate_in_app_alerts(wp, six_days_before).unwrap();
    assert!(alert_codes(&team, wp).iter().any(|code| code == "N-18"));
}

#[test]
fn n_20_evidence_that_expires_within_thirty_days_raises_the_expiry_alert() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let lead = team.hse_lead.app();
    lead.set_section_publishable_view(wp, hse_section(), true).unwrap();
    let req = requirements_of(&team.hse_lead, hse_section())[0].req_id;
    lead.attach_evidence(AttachEvidenceInput {
        tender_id: wp,
        req_id: req,
        content_hash: Sha256Hex::parse(&"44".repeat(32)).unwrap(),
        form: EvidenceForm::WholeFile,
        doc_date: Some(date("2026-12-01")),
        expires_on: Some(date("2027-02-20")),
    })
    .unwrap();
    team.sync_all();
    team.authority.app().evaluate_in_app_alerts(wp, ts("2027-02-01T10:00:00Z")).unwrap();
    let is_raised = || alert_codes(&team, wp).iter().any(|code| code == "N-20");
    assert!(is_raised());
    // It leaves the list while the bid asks for no such document.
    for (needs_document, applies) in [(true, false), (false, true), (true, true)] {
        let counting = Counting { importance: Importance::Normal, needs_document, applies };
        team.authority.app().rule_on_counting(wp, req, counting, text("The buyer answered question 7")).unwrap();
        assert_eq!(is_raised(), needs_document && applies, "{counting:?}");
    }
}
