//! The whole product as one program: real `App`s on real encrypted stores, real cryptography and
//! the Phase 2 folder transport, walking one tender from enrolment to shredding across four PCs.
//! Nothing here opens a socket. ADR-0023 gives the command that runs this file inside a network
//! namespace that has no interface but loopback.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::collections::BTreeSet;

use common::{
    Pc, Team, answer, finance_section, gate, hse_section, itt_pages, open_tender, requirements_of, tender_id,
};
use kotev_app::AppError;
use kotev_crypto::DevicePublic;
use kotev_desktop::app::USE_A_DEDICATED_COMMAND;
use kotev_desktop::{CommandError, ErrorCode};
use kotev_domain::DomainError;
use kotev_domain::event::{
    ApprovalReleased, EventBody, ImportedForPolish, OutcomeRecorded, ReviewDecided, TenderSubmitted,
};
use kotev_domain::ids::{ApprovalId, ReqId, VersionId};
use kotev_domain::org::Role;
use kotev_domain::readiness::Band;
use kotev_domain::tender::{Outcome, ReviewDecision, TenderStatus};
use kotev_testkit::fixtures::id;

/// Every view one PC can show, as JSON, in a fixed order. A view the key may not open is
/// recorded as its error, so a restart has to reproduce the refusals too.
fn views(pc: &Pc) -> Vec<String> {
    let app = pc.app();
    let json = |value: Result<serde_json::Value, CommandError>| match value {
        Ok(value) => value.to_string(),
        Err(error) => format!("{error:?}"),
    };
    vec![
        json(app.session().map(|v| serde_json::to_value(v).unwrap())),
        json(app.sync_status().map(|v| serde_json::to_value(v).unwrap())),
        json(app.authority_desk(tender_id()).map(|v| serde_json::to_value(v).unwrap())),
        json(app.my_section(tender_id(), None).map(|v| serde_json::to_value(v).unwrap())),
    ]
}

fn versions(pc: &Pc) -> Vec<(u32, VersionId, Option<VersionId>)> {
    let desk = pc.app().authority_desk(tender_id()).unwrap();
    let hse = desk.sections.iter().find(|s| s.section_id == hse_section()).unwrap();
    hse.versions.iter().map(|v| (v.seq, v.version_id, v.parent_version_id)).collect()
}

#[test]
#[expect(clippy::too_many_lines, reason = "one tender's whole life, in the order a reader follows it")]
fn one_tender_runs_end_to_end_across_four_pcs_with_no_network() {
    let mut team = Team::enrolled();

    // 1. Each PC enrolled by the Authority's code and knows its own key.
    for pc in team.pcs() {
        let session = pc.app().session().unwrap();
        assert_eq!((session.key_id, session.role, session.current_tender_id), (pc.key_id, pc.role, None));
    }

    // 2. The Bid Manager loads the tender with the sectionaliser and no model; 3. the Authority
    // confirms the deadline. Every PC now holds the same tender.
    let workpack_id = open_tender(&team);
    let reopened = team
        .bid_manager
        .app()
        .execute(workpack_id, EventBody::TenderCreated(common::tender(team.authority.app().device_id())));
    assert_eq!(reopened, Err(AppError::Port(USE_A_DEDICATED_COMMAND)), "a tender needs its key first");
    for pc in team.pcs() {
        assert_eq!(pc.app().workpacks().unwrap(), vec![workpack_id], "{:?}", pc.role);
        assert_eq!(pc.app().session().unwrap().current_tender_id, Some(tender_id()));
    }
    let desk = team.authority.app().authority_desk(tender_id()).unwrap();
    assert_eq!(desk.tender.status, TenderStatus::Open);
    assert_eq!(desk.tender.confirmed.as_ref().map(|c| c.deadline.clone()), Some(common::deadline()));
    let pages: String = itt_pages().pages.iter().map(|p| p.text.as_str()).collect();
    assert_eq!(desk.requirements.len(), 5);
    assert!(desk.requirements.iter().all(|r| pages.contains(r.quote.as_str())), "c_03_every_quote_is_word_for_word");

    // C-11: a lead sees only their own section, and the Authority Desk is not theirs to open.
    let hse_lead = team.hse_lead.app();
    let mine = hse_lead.my_section(tender_id(), None).unwrap();
    assert_eq!(mine.section.section_id, hse_section());
    assert_eq!(mine.requirements.len(), 3);
    assert!(mine.requirements.iter().all(|r| r.section_id == hse_section()), "c_11_no_other_section_leaks");
    assert_eq!(hse_lead.authority_desk(tender_id()).unwrap_err().code, ErrorCode::NotAllowed);
    assert_eq!(team.authority.app().my_section(tender_id(), None).unwrap_err().code, ErrorCode::NotFound);

    // FR-86: a section is private until its owner marks it publishable; C-11: a lead never
    // publishes into another section, even one marked publishable on their PC.
    assert_eq!(hse_lead.publish_version(workpack_id, hse_section(), b"HSE plan draft"), Err(AppError::SectionPrivate));
    hse_lead.set_section_publishable(finance_section(), true).unwrap();
    assert_eq!(
        hse_lead.publish_version(workpack_id, finance_section(), b"not mine"),
        Err(AppError::Domain(DomainError::NotAllowed))
    );

    // 3. The lead answers every HSE requirement but the pass/fail one, with evidence.
    let hse_gate = gate(&team.hse_lead, hse_section());
    let others: Vec<ReqId> =
        requirements_of(&team.hse_lead, hse_section()).iter().map(|r| r.req_id).filter(|r| *r != hse_gate).collect();
    team.set_clocks("2027-02-02T09:00:00Z");
    let v1 = answer(&team.hse_lead, workpack_id, hse_section(), "HSE plan, version 1", &others);
    team.sync_all();

    // 4. FR-41: the Authority Desk shows the tender blocked while the gate is unmet, though
    // everything beside the gate is met. The gate is partly met and has no document, so it counts a quarter.
    let desk = team.authority.app().authority_desk(tender_id()).unwrap();
    let hse = desk.readiness.sections.iter().find(|s| s.section_id == hse_section()).unwrap();
    assert_eq!((hse.basis_points, hse.band, hse.gate_open), (Some(7_500), Some(Band::Go), 1));
    assert!(desk.readiness.blocked, "fr_41_an_unmet_gate_blocks_whatever_the_percentage");

    let v2 =
        answer(&team.hse_lead, workpack_id, hse_section(), "HSE plan, version 2", &[hse_gate, others[0], others[1]]);
    team.sync_all();
    let desk = team.authority.app().authority_desk(tender_id()).unwrap();
    let section = |id| desk.readiness.sections.iter().find(|s| s.section_id == id).unwrap();
    assert_eq!((section(hse_section()).basis_points, section(hse_section()).band), (Some(10_000), Some(Band::Go)));
    assert_eq!(section(hse_section()).gate_open, 0, "fr_41_the_gate_closes_once_met_with_evidence");
    assert!(desk.readiness.blocked && section(finance_section()).gate_open == 1, "only Finance still blocks");
    assert_eq!(
        team.authority.app().section_draft(workpack_id, v2).unwrap().as_deref(),
        Some(&b"HSE plan, version 2"[..])
    );
    assert!(
        !any_file_holds(team.root.path(), b"HSE plan, version 2"),
        "adr_0024_a_decrypted_draft_is_kept_only_inside_the_encrypted_store"
    );

    // 5. UC-06: the lead's share drops; they keep working, and their versions arrive in order later.
    let unmounted = team.root.path().join("share-not-mounted");
    team.hse_lead.restart_with_workpack_dir(&unmounted);
    team.hse_lead.set_clock(kotev_testkit::fixtures::ts("2027-02-03T09:00:00Z"));
    let all = [hse_gate, others[0], others[1]];
    let v3 = answer(&team.hse_lead, workpack_id, hse_section(), "HSE plan, version 3", &all);
    let v4 = answer(&team.hse_lead, workpack_id, hse_section(), "HSE plan, version 4", &all);
    let offline = team.hse_lead.app().sync().unwrap();
    assert!(offline.offline && offline.pushed.uploaded.is_empty(), "{offline:?}");
    assert!(!team.hse_lead.app().sync_status().unwrap().online);
    assert_eq!(team.hse_lead.app().my_section(tender_id(), None).unwrap().section.versions.len(), 4);
    assert_eq!(versions(&team.authority).len(), 2, "nothing left the offline PC");
    let workpack_dir = team.workpack_dir.clone();
    team.hse_lead.restart_with_workpack_dir(&workpack_dir);
    // A day has passed for everyone. A peer whose clock still said yesterday would hold these
    // events back, because their clock values would be a day ahead of its own.
    team.set_clocks("2027-02-03T09:10:00Z");
    team.sync_all();
    assert_eq!(
        versions(&team.authority),
        vec![(1, v1, None), (2, v2, Some(v1)), (3, v3, Some(v2)), (4, v4, Some(v3))],
        "uc_06_versions_written_offline_arrive_in_order"
    );
    assert_eq!(
        team.authority.app().section_draft(workpack_id, v4).unwrap().as_deref(),
        Some(&b"HSE plan, version 4"[..])
    );

    // 8. A restart on the same folder shows the same views: nothing lived only in memory.
    for pc in team.pcs_mut() {
        let before = views(pc);
        pc.restart();
        assert_eq!(views(pc), before, "{:?} after a restart", pc.role);
    }

    // No reply carries a path of this machine.
    let root = team.root.path().to_string_lossy().into_owned();
    for pc in team.pcs() {
        assert!(views(pc).iter().all(|json| !json.contains(&root) && !json.contains("share-not-mounted")));
    }

    // 6. The Authority imports and approves, naming the blocking gap; the team reviews; the
    // tender is submitted, closed and shredded.
    team.set_clocks("2027-03-01T09:00:00Z");
    let authority = team.authority.app();
    authority.execute(workpack_id, EventBody::ImportedForPolish(ImportedForPolish { round: 1 })).unwrap();
    let finance_gate = gate(&team.finance_lead, finance_section());
    let approval_id: ApprovalId = id(900);
    let approve = |gaps: BTreeSet<ReqId>| {
        EventBody::ApprovalReleased(ApprovalReleased {
            approval_id,
            round: 1,
            change_count: 0,
            acknowledged_gaps: gaps,
            outputs: Vec::new(),
            insertions: Vec::new(),
        })
    };
    assert_eq!(
        authority.execute(workpack_id, approve(BTreeSet::new())),
        Err(AppError::Domain(DomainError::GapsNotAcknowledged)),
        "uc_09_approval_must_name_every_blocking_gap"
    );
    authority.execute(workpack_id, approve(BTreeSet::from([finance_gate]))).unwrap();
    team.sync_all();
    let review = ReviewDecided { approval_id, section_id: hse_section(), decision: ReviewDecision::Accepted };
    team.hse_lead.app().execute(workpack_id, EventBody::ReviewDecided(review)).unwrap();
    team.sync_all();
    let authority = team.authority.app();
    authority.execute(workpack_id, EventBody::TenderSubmitted(TenderSubmitted {})).unwrap();
    let outcome = OutcomeRecorded { because: None, outcome: Outcome::Won, retention_days: 0 };
    authority.execute(workpack_id, EventBody::OutcomeRecorded(outcome)).unwrap();
    authority.request_retention_shred(workpack_id).unwrap();
    assert!(authority.holds_key(workpack_id, 1).unwrap(), "a request alone shreds nothing");
    // Every PC first holds the close now. The close says zero days, but no PC counts less than
    // its own policy, 90 days by default, so nothing is confirmed until that has passed.
    team.sync_all();
    assert!(team.bid_manager.app().holds_key(workpack_id, 1).unwrap(), "no PC confirms before its own 90 days");
    team.set_clocks("2027-12-31T08:00:00Z");
    team.sync_all();

    // After the shred no PC holds a key of the tender or a copy of a section, and none shows it.
    for pc in team.pcs() {
        let app = pc.app();
        assert!(!app.holds_key(workpack_id, 1).unwrap(), "fr_88_{:?}_holds_no_key", pc.role);
        assert!(
            [v1, v2, v3, v4].iter().all(|v| app.section_draft(workpack_id, *v).unwrap().is_none()),
            "{:?}",
            pc.role
        );
        // A lead is refused the desk before the tender is looked up.
        let refused = if pc.role == Role::DepartmentLead { ErrorCode::NotAllowed } else { ErrorCode::Shredded };
        assert_eq!(app.authority_desk(tender_id()).unwrap_err().code, refused);
        assert_eq!(app.my_section(tender_id(), None).unwrap_err().code, ErrorCode::Shredded);
        assert_eq!(app.session().unwrap().current_tender_id, None);
        let pulled = app.sync().unwrap();
        assert!(pulled.pulled[&workpack_id].stored.is_empty(), "a pull of a shredded tender takes nothing");
    }

    // 7. Every PC's audit log verifies, and its signed export verifies under its own key.
    for pc in team.pcs() {
        pc.app().verify_audit_log().unwrap();
        let export = pc.app().export_audit_log().unwrap();
        let device: DevicePublic = pc.app().device_public().unwrap();
        let report = kotev_audit::verify_export(&export, &device).unwrap();
        assert_eq!(report.device_id, pc.app().device_id());
    }

    // 8. And after a restart, still nothing of the tender comes back.
    for pc in team.pcs_mut() {
        let before = views(pc);
        pc.restart();
        assert_eq!(views(pc), before, "{:?} after a restart", pc.role);
    }
}

/// Whether any file under `dir`, at any depth, contains `needle` in the clear.
fn any_file_holds(dir: &std::path::Path, needle: &[u8]) -> bool {
    std::fs::read_dir(dir).unwrap().map(Result::unwrap).any(|entry| {
        let path = entry.path();
        if path.is_dir() {
            return any_file_holds(&path, needle);
        }
        // A running app holds its lock file locked, and Windows lets no other handle read it.
        // Its length can still be read, and an empty file holds nothing.
        if entry.file_name() == "kotev.lock" {
            assert_eq!(entry.metadata().unwrap().len(), 0, "the lock file is never written");
            return false;
        }
        std::fs::read(&path).unwrap().windows(needle.len()).any(|window| window == needle)
    })
}

#[test]
fn n_17_a_malformed_envelope_in_the_work_pack_is_refused_and_raised() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let junk = team
        .workpack_dir
        .join(workpack_id.to_string())
        .join("events")
        .join(format!("{}.json", kotev_testkit::fixtures::event(77)));
    std::fs::write(junk, b"{\"not\":\"an envelope\"}").unwrap();
    let report = team.hse_lead.app().sync().unwrap();
    assert!(report.raises_n_17(), "{report:?}");
    assert_eq!(report.pulled[&workpack_id].refused.len(), 1);
    assert_eq!(
        team.hse_lead.app().my_section(tender_id(), None).unwrap().requirements.len(),
        3,
        "the rest still applies"
    );
}

#[test]
fn uc_06_a_tender_opened_offline_is_still_there_after_a_restart() {
    let mut team = Team::enrolled();
    let unmounted = team.root.path().join("share-not-mounted");
    team.bid_manager.restart_with_workpack_dir(&unmounted);
    let workpack_id = team.bid_manager.app().open_work_pack(common::tender(team.authority.app().device_id())).unwrap();
    team.bid_manager.restart();
    assert_eq!(team.bid_manager.app().workpacks().unwrap(), vec![workpack_id]);
    assert_eq!(team.bid_manager.app().session().unwrap().current_tender_id, Some(workpack_id));
    assert!(team.bid_manager.app().sync().unwrap().offline, "nothing reached the shared folder yet");
}
