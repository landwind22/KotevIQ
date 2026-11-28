//! A PC's own history: the chain of events it wrote, which a restore from a backup must not fork.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::path::Path;

use common::{Team, open_tender};
use kotev_app::AppError;
use kotev_domain::event::{DocumentAdded, EventBody};
use kotev_domain::tender::{DocKind, ReadabilityReport};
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
    team.bid_manager.restart();
    let restored = team.bid_manager.app();
    assert_eq!(restored.execute(workpack_id, addendum(2)), Err(AppError::OwnHistoryBehind), "sync first");
    restored.sync().unwrap();
    restored.execute(workpack_id, addendum(2)).unwrap();

    for pc in team.pcs().into_iter().chain(team.pcs()) {
        let report = pc.app().sync().unwrap();
        assert!(report.pulled.values().all(|r| r.reports.forked.is_empty()), "{:?}: {report:?}", pc.role);
        assert!(!report.raises_n_17(), "{:?}: {report:?}", pc.role);
    }
}
