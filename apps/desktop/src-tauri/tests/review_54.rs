#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, reason = "a panic is a failed assertion")]
//! The adversarial review of ADR-0046 to ADR-0051, finding 4, through the real `App`s on one shared
//! Work Pack folder: someone who can write the folder plants an entry of the wrong kind, and no PC
//! may stop syncing for it (ADR-0054). Each test asserts what the owner asked for; the review's
//! proofs were red on 9cb5d88.

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{Team, answer, hse_section, open_tender, tender};
use kotev_app::AppError;
use kotev_app::ports::PortResult;
use kotev_desktop::reminders::{Addresses, Routes, WindowTick};
use kotev_desktop::secrets::{SECRET_STORE_FAILED, SecretName, SecretStore};
use kotev_desktop::{App, CommandError, SyncReport};
use kotev_domain::event::{CriticalFlagSet, DocumentAdded, EventBody, SectionSeed, TenderCreated};
use kotev_domain::ids::WorkpackId;
use kotev_domain::org::Department;
use kotev_domain::tender::{DocKind, ReadabilityReport};
use kotev_testkit::fixtures::{id, sha, text};
use zeroize::Zeroizing;

/// Names that sort before and after the scripted tender's, `59ff…`.
fn before_and_after() -> [WorkpackId; 2] {
    let planted = [WorkpackId::from_bytes([1; 32]), WorkpackId::from_bytes([0xFF; 32])];
    assert!(planted[0] < common::tender_id() && common::tender_id() < planted[1]);
    planted
}

/// Fable's proofs: after `plant` leaves something in the shared folder, the HSE lead publishes a
/// version and each PC syncs three times. Returns the team, every sync and whether the Finance
/// lead's PC then holds the version.
fn three_rounds_after(plant: impl FnOnce(&Team)) -> (Team, Vec<Result<SyncReport, AppError>>, bool) {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    plant(&team);
    let version_id = answer(&team.hse_lead, workpack_id, hse_section(), "HSE plan, version 1", &[]);
    let mut synced = Vec::new();
    for _ in 0..3 {
        for pc in [&team.hse_lead, &team.authority, &team.finance_lead] {
            synced.push(pc.app().sync());
        }
    }
    let held = team.finance_lead.app().section_draft(workpack_id, version_id).unwrap().is_some();
    (team, synced, held)
}

fn assert_every_sync_is_clean(synced: &[Result<SyncReport, AppError>], planted: WorkpackId) {
    let failed: Vec<&AppError> = synced.iter().filter_map(|sync| sync.as_ref().err()).collect();
    assert!(failed.is_empty(), "{planted}: {} of {} syncs failed: {failed:?}", failed.len(), synced.len());
    for report in synced.iter().flatten() {
        assert!(report.failed.is_empty() && !report.raises_n_17() && !report.offline, "{planted}: {report:?}");
    }
}

#[test]
fn r54_a_file_named_like_a_work_pack_is_not_one_and_stops_no_pc_whether_it_sorts_before_or_after_the_tender() {
    for planted in before_and_after() {
        let (team, synced, held) = three_rounds_after(|team| {
            std::fs::write(team.workpack_dir.join(planted.to_string()), b"planted").unwrap();
        });
        assert_every_sync_is_clean(&synced, planted);
        let pulled = |report: &SyncReport| report.pulled.contains_key(&planted) || report.failed.contains_key(&planted);
        assert!(!synced.iter().flatten().any(pulled), "{planted} is not pulled");
        assert!(held, "{planted}: the Finance lead's PC lacks the HSE lead's version");
        let file = std::fs::read(team.workpack_dir.join(planted.to_string()));
        assert_eq!(file.unwrap(), b"planted", "{planted}: no PC takes the file for a Work Pack");
    }
}

#[test]
fn r54_a_folder_whose_keys_entry_is_a_file_stops_no_pc_whether_it_sorts_before_or_after_the_tender() {
    for planted in before_and_after() {
        let (_team, synced, held) = three_rounds_after(|team| {
            let folder = team.workpack_dir.join(planted.to_string());
            std::fs::create_dir(&folder).unwrap();
            std::fs::write(folder.join("keys"), b"").unwrap();
        });
        assert_every_sync_is_clean(&synced, planted);
        assert!(held, "{planted}: the Finance lead's PC lacks the HSE lead's version");
    }
}

/// An operating system's secret store that refuses to write the own-history record, as a locked
/// keychain may. Only a pull that moves the record forward writes it.
struct RefusesOwnHistory(Arc<dyn SecretStore>);

impl SecretStore for RefusesOwnHistory {
    fn store(&self, name: SecretName, secret: &[u8]) -> PortResult<()> {
        if name == SecretName::OwnHistory {
            return Err(SECRET_STORE_FAILED);
        }
        self.0.store(name, secret)
    }

    fn load(&self, name: SecretName) -> PortResult<Option<Zeroizing<Vec<u8>>>> {
        self.0.load(name)
    }

    fn delete(&self, name: SecretName) -> PortResult<()> {
        self.0.delete(name)
    }
}

/// One Work Pack whose pull fails, here because the Bid Manager's PC cannot record its own new
/// event, sorts before another that has news. The other is still pulled, and the failure raises
/// N-17 on every pass and names itself in the sync status.
#[test]
fn r54_one_work_pack_whose_pull_fails_stops_no_other_and_is_reported_on_every_pass() {
    let mut team = Team::enrolled();
    let scripted = open_tender(&team);
    let sections = vec![
        SectionSeed { section_id: id(40), department: Department::Hse, owner_key_id: id(3) },
        SectionSeed { section_id: id(41), department: Department::Finance, owner_key_id: id(4) },
    ];
    let second = TenderCreated {
        title: text("Water Treatment Works, Lot 1"),
        sections,
        ..tender(team.authority.app().device_id())
    };
    let second = team.bid_manager.app().open_work_pack(second).unwrap();
    team.sync_all();
    let (failing, passing) = if scripted < second { (scripted, second) } else { (second, scripted) };

    let annex = DocumentAdded {
        doc_id: id(12),
        file_name: text("Annex B.pdf"),
        sha256: sha(12),
        pages: Some(3),
        kind: DocKind::Annex,
        readability: ReadabilityReport::default(),
    };
    team.bid_manager.app().execute(failing, EventBody::DocumentAdded(annex)).unwrap();
    let flagged =
        team.authority.app().execute(passing, EventBody::CriticalFlagSet(CriticalFlagSet { critical: true })).unwrap();
    team.authority.app().sync().unwrap();

    let pc = &mut team.bid_manager;
    let mut platform = pc.platform();
    platform.secrets = Arc::new(RefusesOwnHistory(platform.secrets));
    pc.app = None;
    let app = Arc::new(App::open(&pc.config(), platform).unwrap());
    let refused = BTreeMap::from([(failing, AppError::Port(SECRET_STORE_FAILED))]);
    for pass in 0..2 {
        let report = app.sync().unwrap();
        assert_eq!(report.failed, refused, "pass {pass}");
        assert!(report.raises_n_17(), "pass {pass}: {report:?}");
        assert!(!report.pulled.contains_key(&failing), "pass {pass}");
        if pass == 0 {
            assert_eq!(report.pulled[&passing].stored, vec![flagged], "the other Work Pack is pulled");
        }
    }

    let window = WindowTick::start(app.clone(), Duration::from_hours(1), Routes::new(), Addresses::new()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while app.sync_status().unwrap().last_pass.is_none() {
        assert!(Instant::now() < deadline, "the window never ran its first pass");
        std::thread::sleep(Duration::from_millis(10));
    }
    window.stop();
    let pass = app.sync_status().unwrap().last_pass.unwrap();
    assert!(pass.n_17, "{pass:?}");
    assert_eq!(pass.failure, Some(CommandError::from(AppError::Port(SECRET_STORE_FAILED))), "{pass:?}");
}

/// The independent review of ADR-0054: a folder named like a Work Pack that no PC may enter, as a
/// folder writer on a share that carries permissions can leave. It is reported as that Work
/// Pack's failed pull on every pass. The shared folder is not reported out of reach, and the
/// tender still syncs.
#[cfg(unix)]
#[test]
fn r54_a_folder_named_like_a_work_pack_that_refuses_every_pc_is_a_failed_pull_and_not_an_outage() {
    use std::os::unix::fs::PermissionsExt as _;

    use kotev_sync::folder::NO_ACCESS;

    let planted = before_and_after()[0];
    let closed = |team: &Team, mode| {
        let folder = team.workpack_dir.join(planted.to_string());
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    let (team, synced, held) = three_rounds_after(|team| {
        std::fs::create_dir(team.workpack_dir.join(planted.to_string())).unwrap();
        closed(team, 0o000);
    });
    // File modes do not bind root, as in the gate's run inside a user namespace; the run outside
    // it covers this test.
    let binds = std::fs::read_dir(team.workpack_dir.join(planted.to_string())).is_err();
    closed(&team, 0o755);
    if !binds {
        return;
    }
    let refused = BTreeMap::from([(planted, AppError::Port(NO_ACCESS))]);
    for sync in synced {
        let report = sync.unwrap();
        assert_eq!(report.failed, refused);
        assert!(report.raises_n_17() && !report.offline && !report.unreachable_for_over_an_hour, "{report:?}");
    }
    assert!(held, "the Finance lead's PC lacks the HSE lead's version");
}
