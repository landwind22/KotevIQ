//! A PC's own history: the chain of events it wrote, which a restore from a backup must not fork.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::path::Path;

use common::{Pc, Team, finance_section, hse_section, open_tender, tender_id};
use kotev_app::AppError;
use kotev_desktop::SyncReport;
use kotev_desktop::secrets::SecretName;
use kotev_domain::event::{DocumentAdded, EventBody, OutcomeRecorded};
use kotev_domain::tender::{DocKind, Outcome, ReadabilityReport};
use kotev_testkit::fixtures::{id, sha, text};

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().map(Result::unwrap) {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn addendum(n: u8) -> EventBody {
    EventBody::DocumentAdded(DocumentAdded {
        doc_id: id(1_000 + u64::from(n)),
        file_name: text(&format!("Addendum {n}.pdf")),
        sha256: sha(40 + n),
        pages: Some(1),
        kind: DocKind::Annex,
        readability: ReadabilityReport::default(),
    })
}

/// The data folder comes back from a backup taken before the PC's last event reached the Work
/// Pack. The operating system's key store is not in the folder, and it remembers that event.
#[test]
fn a_pc_restored_from_a_backup_does_not_fork_its_own_history() {
    let mut team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let backup = team.root.path().join("bid-manager-backup");
    team.bid_manager.app = None;
    copy_dir(&team.bid_manager.data_dir, &backup);
    team.bid_manager.restart();
    team.bid_manager.app().execute(workpack_id, addendum(1)).unwrap();
    team.sync_all();

    team.bid_manager.app = None;
    std::fs::remove_dir_all(&team.bid_manager.data_dir).unwrap();
    copy_dir(&backup, &team.bid_manager.data_dir);
    let workpack_dir = team.workpack_dir.clone();
    team.bid_manager.restart_with_workpack_dir(&team.root.path().join("share-not-mounted"));
    let offline = team.bid_manager.app().execute(workpack_id, addendum(2));
    assert_eq!(offline, Err(AppError::OwnHistoryBehind), "sync first");
    team.bid_manager.restart_with_workpack_dir(&workpack_dir);
    team.bid_manager.app().execute(workpack_id, addendum(2)).unwrap();

    for pc in team.pcs().into_iter().chain(team.pcs()) {
        let report = pc.app().sync().unwrap();
        assert!(report.pulled.values().all(|r| r.reports.forked.is_empty()), "{:?}: {report:?}", pc.role);
        assert!(!report.raises_n_17(), "{:?}: {report:?}", pc.role);
    }
}

fn restore_with_its_record(pc: &mut Pc, backup: &Path, record: Option<&[u8]>) {
    pc.app = None;
    std::fs::remove_dir_all(&pc.data_dir).unwrap();
    copy_dir(backup, &pc.data_dir);
    let secrets = pc.platform().secrets;
    match record {
        Some(record) => secrets.store(SecretName::OwnHistory, record).unwrap(),
        None => secrets.delete(SecretName::OwnHistory).unwrap(),
    }
    pc.restart();
}

fn back_up(pc: &mut Pc, to: &Path) -> Option<Vec<u8>> {
    pc.app = None;
    copy_dir(&pc.data_dir, to);
    let record = pc.platform().secrets.load(SecretName::OwnHistory).unwrap();
    pc.restart();
    record.map(|record| record.to_vec())
}

fn forked_on_any_pc(team: &Team) -> bool {
    team.pcs().into_iter().chain(team.pcs()).any(|pc| {
        let report = pc.app().sync().unwrap();
        report.pulled.values().any(|r| !r.reports.forked.is_empty())
    })
}

#[test]
fn f10_a_restored_pc_whose_record_came_back_with_its_folder_pulls_before_its_first_write_and_does_not_fork() {
    let mut team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let bm_backup = team.root.path().join("bid-manager-backup");
    let hse_backup = team.root.path().join("hse-lead-backup");
    let bm_record = back_up(&mut team.bid_manager, &bm_backup);
    let hse_record = back_up(&mut team.hse_lead, &hse_backup);
    team.bid_manager.app().execute(workpack_id, addendum(1)).unwrap();
    team.hse_lead.app().set_section_publishable(hse_section(), true).unwrap();
    team.hse_lead.app().publish_version(workpack_id, hse_section(), b"HSE plan, version 1").unwrap();
    team.sync_all();

    restore_with_its_record(&mut team.bid_manager, &bm_backup, bm_record.as_deref());
    restore_with_its_record(&mut team.hse_lead, &hse_backup, hse_record.as_deref());
    team.bid_manager.app().execute(workpack_id, addendum(2)).unwrap();
    team.hse_lead.app().set_section_publishable(hse_section(), true).unwrap();
    team.hse_lead.app().publish_version(workpack_id, hse_section(), b"HSE plan, version 2").unwrap();
    assert!(!forked_on_any_pc(&team), "a restored PC forked its own history");
    let sections = team.authority.app().authority_desk(tender_id()).unwrap().sections;
    let hse = sections.iter().find(|s| s.section_id == hse_section()).unwrap();
    assert_eq!(hse.versions.iter().map(|v| v.seq).collect::<Vec<_>>(), vec![1, 2]);
}

#[test]
fn f10_a_restored_pc_that_cannot_reach_the_folder_still_writes_and_every_pc_reports_the_fork() {
    let mut team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let backup = team.root.path().join("bid-manager-backup");
    let record = back_up(&mut team.bid_manager, &backup);
    team.bid_manager.app().execute(workpack_id, addendum(1)).unwrap();
    team.sync_all();

    restore_with_its_record(&mut team.bid_manager, &backup, record.as_deref());
    let workpack_dir = team.workpack_dir.clone();
    team.bid_manager.restart_with_workpack_dir(&team.root.path().join("share-not-mounted"));
    team.bid_manager.app().execute(workpack_id, addendum(2)).unwrap();
    team.bid_manager.restart_with_workpack_dir(&workpack_dir);
    let forked = |report: &SyncReport| report.raises_n_17() && !report.pulled[&workpack_id].reports.forked.is_empty();
    for pc in [&team.bid_manager, &team.authority, &team.hse_lead] {
        let report = pc.app().sync().unwrap();
        assert!(forked(&report), "{:?}: {report:?}", pc.role);
        let pulled = &report.pulled[&workpack_id];
        assert!(pulled.rejected.is_empty() && pulled.removed.is_empty(), "{:?}: both branches count", pc.role);
    }

    team.finance_lead.restart();
    let finance = team.finance_lead.app();
    finance.set_section_publishable(finance_section(), true).unwrap();
    finance.publish_version(workpack_id, finance_section(), b"Bid security, version 1").unwrap();
    let report = finance.sync().unwrap();
    assert!(report.raises_n_17(), "the pull before the write saw the fork, and the sync raises it: {report:?}");
}

#[test]
fn f10_the_sequencer_after_a_restart_writes_once_it_has_pulled_and_never_before() {
    let mut team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let workpack_dir = team.workpack_dir.clone();
    team.authority.restart_with_workpack_dir(&team.root.path().join("share-not-mounted"));
    assert_eq!(team.authority.app().execute(workpack_id, addendum(1)), Err(AppError::NotPulledSinceStart));
    team.authority.restart_with_workpack_dir(&workpack_dir);
    team.authority.app().execute(workpack_id, addendum(1)).unwrap();

    let close = OutcomeRecorded { because: None, outcome: Outcome::Withdrawn, retention_days: 0 };
    team.authority.app().execute(workpack_id, EventBody::OutcomeRecorded(close)).unwrap();
    team.authority.restart();
    team.authority.app().request_retention_shred(workpack_id).unwrap();
}
