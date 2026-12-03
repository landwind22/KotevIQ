#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::collections::BTreeSet;
use std::path::Path;

use common::{Pc, Team, open_tender, sign_next, tender_id};
use kotev_app::AppError;
use kotev_app::ports::{ObjectName, Transport as _};
use kotev_crypto::DeviceIdentity;
use kotev_crypto::directory::{DeviceStatus, DirectoryEntry};
use kotev_crypto::enrolment::RePin;
use kotev_crypto::entropy::SeededEntropy;
use kotev_desktop::app::{ALREADY_THE_SEQUENCER, REANCHOR_INSTEAD};
use kotev_domain::event::{CriticalFlagSet, DeadlineChanged, EventBody, KeyEpochRotated};
use kotev_domain::ids::{DeviceId, EventId, WorkpackId};
use kotev_domain::org::Role;
use kotev_domain::tender::Tender;
use kotev_domain::time::{Deadline, UtcMillis};
use kotev_sync::FolderTransport;
use kotev_testkit::fixtures::{id, ts, tz};

fn critical(critical: bool) -> EventBody {
    EventBody::CriticalFlagSet(CriticalFlagSet { critical })
}

fn rotation_removing_a_device_the_directory_does_not_list(device: DeviceId) -> EventBody {
    EventBody::KeyEpochRotated(KeyEpochRotated { new_epoch: 2, removed: BTreeSet::from([device]) })
}

fn deadline_a_week_earlier() -> EventBody {
    let earlier = Deadline { at: ts("2027-03-03T15:00:00Z"), tz: tz("Africa/Lagos") };
    EventBody::DeadlineChanged(DeadlineChanged { change_id: id(800), deadline: earlier, source_doc_id: None })
}

fn tender_on(pc: &Pc) -> Tender {
    match pc.role {
        Role::DepartmentLead => pc.app().my_section(tender_id()).unwrap().tender,
        _ => pc.app().authority_desk(tender_id()).unwrap().tender,
    }
}

fn sync_each(pcs: &[&Pc]) {
    for pc in pcs.iter().chain(pcs) {
        pc.app().sync().unwrap();
    }
}

fn last_event_before_the_loss(team: &Team, workpack_id: WorkpackId) -> (EventId, UtcMillis) {
    team.set_clocks("2027-02-01T10:10:00Z");
    let flagged = team.authority.app().execute(workpack_id, critical(true)).unwrap();
    team.sync_all();
    team.set_clocks("2027-02-01T10:30:00Z");
    (flagged, ts("2027-02-01T10:20:00Z"))
}

fn replace_the_authority(team: &mut Team, old_directory: &[u8]) -> Pc {
    let lost = team.authority.app().device_id();
    let successor =
        Pc::new(team.root.path(), "successor", team.authority.key_id, Role::Authority, &team.workpack_dir, 5);
    for entry in &mut team.listed.devices {
        if entry.device.device_id == lost {
            entry.status = DeviceStatus::Inactive;
        }
    }
    team.listed.devices.push(DirectoryEntry {
        device: successor.app().device_public().unwrap(),
        key_id: successor.key_id,
        role: Role::Authority,
        status: DeviceStatus::Active,
    });
    let signed = sign_next(successor.app(), &mut team.listed);
    let code = successor.app().fingerprint_code().unwrap();
    for pc in [&team.bid_manager, &team.hse_lead, &team.finance_lead] {
        pc.app().enrol(&signed, &code, RePin::Confirmed).unwrap();
    }
    let old_code = team.authority.app().fingerprint_code().unwrap();
    let app = successor.app();
    assert!(
        app.recover_keys(tender_id(), old_directory, &code, &team.kit[0], &team.kit[2]).is_err(),
        "the old directory is checked against the code of the old key"
    );
    let recovered = app.recover_keys(tender_id(), old_directory, &old_code, &team.kit[0], &team.kit[2]).unwrap();
    assert_eq!(recovered.epochs, vec![1]);
    app.sync().unwrap();
    successor
}

#[test]
fn uc_13_a_take_over_from_the_sequencer_this_pc_sees_cuts_a_thiefs_hand_over_to_a_puppet_on_every_pc() {
    let mut team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let (flagged, lost_at) = last_event_before_the_loss(&team, workpack_id);
    let before = tender_on(&team.bid_manager);

    let puppet = DeviceIdentity::generate(id(302), &SeededEntropy::new(302)).unwrap();
    team.listed.devices.push(DirectoryEntry {
        device: puppet.public().unwrap(),
        key_id: team.authority.key_id,
        role: Role::Authority,
        status: DeviceStatus::Inactive,
    });
    let thief = team.authority.app();
    let thiefs_directory = sign_next(thief, &mut team.listed);
    let folder = FolderTransport::new(team.workpack_dir.clone()).unwrap();
    folder.put(workpack_id, &ObjectName::directory(team.listed.serial), &thiefs_directory).unwrap();
    thief.execute(workpack_id, deadline_a_week_earlier()).unwrap();
    thief.hand_over(workpack_id, puppet.device_id()).unwrap();
    for pc in [&team.bid_manager, &team.hse_lead, &team.finance_lead] {
        pc.app().sync().unwrap();
        assert_ne!(tender_on(pc), before, "{:?}: the thief's change counts until the take-over", pc.role);
    }

    let successor = replace_the_authority(&mut team, &thiefs_directory);
    let keep = successor.app().proposed_keep(workpack_id, team.authority.app().device_id(), lost_at).unwrap();
    assert_eq!(keep, Some(flagged), "the stolen PC's last event before the loss");
    let take_over = successor.app().take_over(workpack_id, keep, &team.kit[0], &team.kit[2]).unwrap();
    let pulled = team.bid_manager.app().sync().unwrap();
    assert!(pulled.pulled[&workpack_id].stored.contains(&take_over), "the take-over is uploaded at once");
    let pcs = [&successor, &team.bid_manager, &team.hse_lead, &team.finance_lead];
    sync_each(&pcs);
    for pc in pcs {
        assert_eq!(tender_on(pc), before, "{:?}: the tender as it was before the theft", pc.role);
    }

    assert_eq!(
        successor.app().take_over(workpack_id, keep, &team.kit[0], &team.kit[2]),
        Err(ALREADY_THE_SEQUENCER.into()),
        "a second take-over would cut back the new PC's own acts"
    );
    successor.app().execute(workpack_id, critical(false)).unwrap();
    sync_each(&pcs);
    for pc in pcs {
        assert!(!tender_on(pc).critical, "{:?}: the new PC acts as the sequencer", pc.role);
    }
}

#[test]
fn uc_13_a_thief_that_rotates_the_new_pc_out_first_still_loses_everything_after_the_kept_event() {
    let mut team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let (flagged, lost_at) = last_event_before_the_loss(&team, workpack_id);
    let before = tender_on(&team.bid_manager);

    let old_directory = team.directory.clone();
    let successor = replace_the_authority(&mut team, &old_directory);
    let thief = team.authority.app();
    thief.execute(workpack_id, deadline_a_week_earlier()).unwrap();
    thief
        .execute(workpack_id, rotation_removing_a_device_the_directory_does_not_list(successor.app().device_id()))
        .unwrap();
    thief.sync().unwrap();
    let pcs = [&successor, &team.bid_manager, &team.hse_lead, &team.finance_lead];
    sync_each(&pcs);
    assert_eq!(tender_on(&team.bid_manager).key_epoch, 2, "the thief's rotation counts until the take-over");

    let keep = successor.app().proposed_keep(workpack_id, thief.device_id(), lost_at).unwrap();
    assert_eq!(keep, Some(flagged));
    successor.app().take_over(workpack_id, keep, &team.kit[1], &team.kit[2]).unwrap();
    sync_each(&pcs);
    for pc in pcs {
        assert_eq!(tender_on(pc), before, "{:?}: the deadline and the key as before the theft", pc.role);
    }
    successor.app().execute(workpack_id, critical(false)).unwrap();
    sync_each(&pcs);
    for pc in pcs {
        assert!(!tender_on(pc).critical, "{:?}: the new PC acts as the sequencer", pc.role);
    }
}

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

#[test]
fn f9_a_restored_sequencer_whose_last_event_is_lost_everywhere_re_anchors_with_two_shares_and_writes_on() {
    let mut team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let backup = team.root.path().join("authority-backup");
    team.authority.app = None;
    copy_dir(&team.authority.data_dir, &backup);
    team.authority.restart();
    team.authority.app().sync().unwrap();
    let lost = team.authority.app().execute(workpack_id, critical(true)).unwrap();
    team.authority.app().sync().unwrap();
    let lost_file = team.workpack_dir.join(workpack_id.to_string()).join(ObjectName::event(lost).as_str());
    let lost_bytes = std::fs::read(&lost_file).unwrap();
    std::fs::remove_file(&lost_file).unwrap();

    team.authority.app = None;
    std::fs::remove_dir_all(&team.authority.data_dir).unwrap();
    copy_dir(&backup, &team.authority.data_dir);
    team.authority.restart();
    team.sync_all();
    let authority = team.authority.app();
    assert_eq!(authority.execute(workpack_id, critical(false)), Err(AppError::OwnHistoryBehind));
    assert_eq!(
        authority.continue_without_own_event(workpack_id),
        Err(REANCHOR_INSTEAD.into()),
        "the sequencer is pointed to the re-anchor"
    );

    let anchor = authority.reanchor(workpack_id, &team.kit[1], &team.kit[2]).unwrap();
    let pulled = team.bid_manager.app().sync().unwrap();
    assert!(pulled.pulled[&workpack_id].stored.contains(&anchor), "the re-anchor is uploaded at once");
    authority.execute(workpack_id, critical(false)).unwrap();
    sync_each(&team.pcs());

    std::fs::write(&lost_file, lost_bytes).unwrap();
    for pc in team.pcs() {
        let report = pc.app().sync().unwrap();
        assert_eq!(report.pulled[&workpack_id].removed, vec![lost], "{:?}: the lost event turns up", pc.role);
        assert!(!tender_on(pc).critical, "{:?}: and changes nothing", pc.role);
    }
}
