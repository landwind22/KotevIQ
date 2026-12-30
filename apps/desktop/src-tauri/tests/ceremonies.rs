//! Ceremony views parse printed shares and refuse a typing error (UC-13).
#![allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::collections::BTreeSet;

use common::{Pc, Team, copy_dir, hse_section, open_tender, sign_next, tender};
use kotev_app::ports::ObjectName;
use kotev_crypto::content_key::ContentKeyId;
use kotev_crypto::directory::{self, DeviceStatus, DirectoryEntry};
use kotev_crypto::enrolment::RePin;
use kotev_crypto::entropy::SeededEntropy;
use kotev_crypto::grant::{self, GrantTo};
use kotev_crypto::recovery::{RecoveryKey, RecoveryPublic, RecoveryShare};
use kotev_crypto::rotation::rotate;
use kotev_crypto::vault::KeyVault as _;
use kotev_crypto::{ContentKey, DeviceIdentity, SigningKey};
use kotev_desktop::ErrorCode;
use kotev_desktop::licence::LicenceState;
use kotev_desktop::reminders::Addresses;
use kotev_desktop::secrets::{SecretName, SecretStore as _};
use kotev_domain::event::{EventBody, OutcomeRecorded};
use kotev_domain::ids::{DeviceId, KeyId, WorkpackId};
use kotev_domain::org::{Package, Role};
use kotev_domain::tender::{Channel, Outcome};
use kotev_licensing::{ActivationChallenge, DeviceHash, Licence, issue};
use kotev_testkit::fixtures::{id, ts};

fn successor_after_loss(team: &mut Team) -> Pc {
    let lost = team.authority.app().device_id();
    let successor =
        Pc::new(team.root.path(), "successor", team.authority.key_id, Role::Authority, &team.workpack_dir, 5);
    successor.set_clock(ts("2027-02-01T10:30:00Z"));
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
    successor.app().sync().unwrap();
    successor
}

#[test]
fn n_01_an_address_reaches_the_authority_pc_that_replaces_the_lost_one() {
    let mut team = Team::enrolled();
    let key = team.bid_manager.key_id;
    let settings = |pc: &Pc| pc.app().save_notification_settings_view(Some("bid@example.org"), None, None, "UTC", true);
    settings(&team.bid_manager).unwrap();
    let path = team.workpack_dir.join(format!("alert-address-{key}.json"));
    let pass = |pc: &Pc| pc.app().deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:30:00Z")).unwrap();
    let sealed = std::fs::read(&path).unwrap();
    pass(&team.bid_manager);
    assert_eq!(std::fs::read(&path).unwrap(), sealed, "nothing changed, so nothing is written");

    let successor = successor_after_loss(&mut team);
    let known = || successor.app().notification_addresses().unwrap().contains_key(&(key, Channel::Email));
    pass(&successor);
    assert!(!known(), "the new PC cannot open what was sealed for the lost one");
    pass(&team.bid_manager);
    pass(&successor);
    assert!(known());
}

#[test]
fn fr_88_request_early_shred_view_refuses_a_mistyped_share() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let error = team.authority.app().request_early_shred_view(wp, "short", "also-short").unwrap_err();
    assert_eq!(error.code, ErrorCode::CodeMistyped);
}

#[test]
fn fr_88_request_early_shred_view_purges_the_tender_with_two_shares() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    team.authority
        .app()
        .execute(
            wp,
            EventBody::OutcomeRecorded(OutcomeRecorded {
                because: None,
                outcome: Outcome::Withdrawn,
                retention_days: 3650,
            }),
        )
        .unwrap();
    let first = team.kit[0].to_printable();
    let second = team.kit[1].to_printable();
    team.authority.app().request_early_shred_view(wp, &first, &second).unwrap();
    team.sync_all();
    assert_eq!(team.authority.app().authority_desk(wp).unwrap_err().code, ErrorCode::Shredded);
}

#[test]
fn uc_13_recover_keys_view_refuses_a_mistyped_share() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let error =
        team.authority.app().recover_keys_view(wp, &team.directory, "not-a-code", "short", "also-short").unwrap_err();
    assert_eq!(error.code, ErrorCode::CodeMistyped);
}

/// Makes a new kit with two shares of the team's, types two of the new ones back, and says whether every tender
/// opens with it.
fn change_kit(team: &Team) -> (Vec<String>, bool) {
    let app = team.authority.app();
    let shares = app.next_recovery_kit_view(&team.kit[0].to_printable(), &team.kit[1].to_printable()).unwrap().shares;
    let every_tender = app.change_recovery_kit_view(&shares[1], &shares[0]).unwrap().every_tender;
    (shares, every_tender)
}

fn listed_kit(team: &Team) -> RecoveryPublic {
    let signed = team.authority.app().sign_directory_view().unwrap().signed;
    directory::verify(&signed, &directory::claimed_authority(&signed).unwrap(), 0).unwrap().recovery_public()
}

/// The recovery grants of the shared folder that a kit opens, and how many files the folder keeps beside them.
fn grants_for(team: &Team, wp: WorkpackId, listed: &RecoveryPublic, kit: [&str; 2]) -> (usize, usize) {
    let [first, second] = kit.map(|share| RecoveryShare::parse(share).unwrap());
    let recovery = RecoveryKey::recover_listed(&first, &second, listed).unwrap();
    let authority = directory::claimed_authority(&team.directory).unwrap();
    let directory = directory::verify(&team.directory, &authority, 0).unwrap();
    let keys = team.workpack_dir.join(wp.to_string()).join("keys");
    let (mut opened, mut set_aside) = (0, 0);
    for file in std::fs::read_dir(keys).unwrap() {
        let file = file.unwrap();
        let Some(name) = ObjectName::parse(&format!("keys/{}", file.file_name().to_str().unwrap())) else {
            set_aside += 1;
            continue;
        };
        let bytes = std::fs::read(file.path()).unwrap();
        opened += usize::from(grant::accept_with_recovery(&bytes, &name, wp, &directory, &recovery).is_ok());
    }
    (opened, set_aside)
}

#[test]
fn uc_13_a_new_kit_counts_only_once_two_of_its_shares_are_typed_back() {
    let mut team = Team::enrolled();
    let wp = open_tender(&team);
    let (old_first, old_second) = (team.kit[0].to_printable().to_string(), team.kit[1].to_printable().to_string());
    let app = team.authority.app();
    let serial = app.directory_view().unwrap().serial;
    let refused = |first: &str, second: &str| app.change_recovery_kit_view(first, second).unwrap_err().code;
    let in_force = app.change_recovery_kit_view(&old_first, &old_second).unwrap().code;
    assert_eq!(in_force, team.listed.recovery_public.kit_code(), "no kit is waiting, so nothing changes");

    let replaced = app.next_recovery_kit_view(&old_first, &old_second).unwrap().shares;
    let kit = app.next_recovery_kit_view(&old_first, &old_second).unwrap().shares;
    assert_eq!(refused(&old_first, &old_second), ErrorCode::CodeMismatch, "the kit in force proves nothing");
    assert_eq!(refused(&replaced[0], &replaced[1]), ErrorCode::CodeMismatch, "an earlier kit");
    assert_eq!(refused(&kit[1], &kit[1]), ErrorCode::CodeMismatch, "one share twice");
    assert_eq!(refused("not a share", &kit[1]), ErrorCode::CodeMistyped);
    assert_eq!(app.directory_view().unwrap().serial, serial, "nothing was signed");

    // The PC stops while the shares are on the screen.
    team.authority.restart();
    let app = team.authority.app();
    assert_eq!(app.change_recovery_kit_view(&kit[0], &kit[1]).unwrap_err().code, ErrorCode::NotFound);
    app.sync().unwrap();
    assert_eq!(
        grants_for(&team, wp, &team.listed.recovery_public, [&old_first, &old_second]).0,
        1,
        "the old kit still opens the tender"
    );
    assert!(change_kit(&team).1);
}

/// A PC that never saw the kit in between must still be able to follow, or it would refuse every later directory.
#[test]
fn uc_13_a_pc_that_heard_of_neither_of_two_changes_of_the_kit_follows_both() {
    let team = Team::enrolled();
    let app = team.authority.app();
    let (kit, _) = change_kit(&team);
    let next = app.next_recovery_kit_view(&kit[0], &kit[2]).unwrap();
    let in_force = app.change_recovery_kit_view(&next.shares[0], &next.shares[1]).unwrap();
    assert_eq!((in_force.code, in_force.every_tender), (next.code, true));
    let wp = app.open_work_pack(tender(app.device_id())).unwrap();
    app.sync().unwrap();
    let report = team.bid_manager.app().sync().unwrap();
    assert!(report.pulled[&wp].refused.is_empty(), "{report:?}");
    let serial = |pc: &Pc| pc.app().directory_view().unwrap().serial;
    assert_eq!(serial(&team.bid_manager), serial(&team.authority));
}

/// A tender still waits for the new kit when the Authority's PC is lost. The app said to keep the old sheets for that.
#[test]
fn uc_13_the_old_sheets_get_back_the_keys_of_a_tender_that_a_change_of_kit_did_not_reach() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let away = team.root.path().join("away");
    std::fs::rename(&team.workpack_dir, &away).unwrap();
    let (kit, every_tender) = change_kit(&team);
    assert!(!every_tender);
    let changed = team.authority.app().sign_directory_view().unwrap().signed;
    let code = team.authority.app().fingerprint_code().unwrap();
    std::fs::rename(&away, &team.workpack_dir).unwrap();

    let successor =
        Pc::new(team.root.path(), "successor", team.authority.key_id, Role::Authority, &team.workpack_dir, 5);
    successor.app().replace_authority_pc_view(&changed, &code, &kit[0], &kit[1]).unwrap();
    let old = [team.kit[1].to_printable(), team.kit[2].to_printable()];
    let recovered = successor.app().recover_keys_view(wp, &changed, &code, &old[0], &old[1]).unwrap();
    assert!(recovered.epochs.starts_with(&[1]), "{recovered:?}");
}

/// A grant that another PC made can arrive after the change of the kit, or win over the Authority's in a folder that a
/// sync tool copies. It is sealed to the kit that PC knew.
#[test]
fn uc_13_a_grant_for_the_old_kit_that_another_pc_brings_back_does_not_stay() {
    let team = Team::enrolled();
    let wp = team.bid_manager.app().open_work_pack(tender(team.authority.app().device_id())).unwrap();
    team.bid_manager.app().sync().unwrap();
    let grant = team.workpack_dir.join(wp.to_string()).join("keys").join("1-recovery.json");
    let by_the_bid_manager = std::fs::read(&grant).unwrap();
    team.authority.app().sync().unwrap();
    let (kit, every_tender) = change_kit(&team);
    assert!(every_tender);
    std::fs::write(&grant, by_the_bid_manager).unwrap();
    team.authority.app().sync().unwrap();
    assert_eq!(grants_for(&team, wp, &listed_kit(&team), [&kit[0], &kit[2]]), (1, 0));
}

/// Whoever can write to the folder and is listed can sign a grant for a key that nobody ever made.
#[test]
fn uc_13_a_grant_for_a_key_that_no_rotation_names_does_not_hold_a_tender_back() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    team.authority.app().sync().unwrap();
    let stored = team.hse_lead.secrets.load(SecretName::DeviceIdentity).unwrap().unwrap();
    let identity =
        DeviceIdentity::from_keystore_bytes(team.hse_lead.app().device_id(), stored[16..].try_into().unwrap());
    let entropy = SeededEntropy::new(900);
    let first_key = team.hse_lead.store().load(ContentKeyId { workpack_id: wp, epoch: 1 }).unwrap().unwrap();
    let authority = directory::claimed_authority(&team.directory).unwrap();
    let listed = directory::verify(&team.directory, &authority, 0).unwrap();
    let key = rotate(&first_key, 99, &listed, BTreeSet::new(), &entropy).unwrap().next_key;
    let kit = team.listed.recovery_public;
    let planted = grant::issue(&key, GrantTo::Recovery(&kit), &identity, None, &entropy).unwrap();
    let keys = team.workpack_dir.join(wp.to_string()).join("keys");
    std::fs::write(keys.join("99-recovery.json"), planted.bytes).unwrap();
    std::fs::write(keys.join("98-recovery.json"), vec![b'x'; 1024 * 1024]).unwrap();
    assert!(change_kit(&team).1, "every key of the tender opens with the new kit");
}

/// After a fork that no take-over settled, the Authority's PC can hold a key that is not the one of the tender. The
/// grant in the slot is then the only way back to the right one.
#[test]
fn uc_13_a_change_of_kit_never_replaces_the_only_grant_of_the_right_key() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    team.authority.app().sync().unwrap();
    let first = ContentKeyId { workpack_id: wp, epoch: 1 };
    let vault = team.authority.store();
    vault.delete(first).unwrap();
    vault.store(&ContentKey::from_keystore_bytes(first, &[9; 32])).unwrap();
    let slot = team.workpack_dir.join(wp.to_string()).join("keys").join("1-recovery.json");
    let of_the_right_key = std::fs::read(&slot).unwrap();
    assert!(!change_kit(&team).1, "the tender still needs the old kit");
    assert_eq!(std::fs::read(&slot).unwrap(), of_the_right_key);
}

#[test]
fn uc_13_the_next_sync_moves_the_tenders_that_a_change_of_kit_could_not_reach() {
    let mut team = Team::enrolled();
    let wp = open_tender(&team);
    team.authority.app().sync().unwrap();
    let old = [team.kit[0].to_printable().to_string(), team.kit[1].to_printable().to_string()];
    let away = team.root.path().join("away");
    std::fs::rename(&team.workpack_dir, &away).unwrap();
    let (kit, every_tender) = change_kit(&team);
    assert!(!every_tender, "the folder is out of reach");
    assert!(!team.authority.app().rewrite_recovery_grants_view().unwrap().every_tender);

    std::fs::rename(&away, &team.workpack_dir).unwrap();
    team.authority.restart();
    assert_eq!(grants_for(&team, wp, &team.listed.recovery_public, [&old[0], &old[1]]).0, 1);
    team.authority.app().sync().unwrap();
    let opened = grants_for(&team, wp, &listed_kit(&team), [&kit[1], &kit[2]]);
    assert_eq!(opened, (1, 0), "the new kit opens the tender");
    assert_eq!(
        grants_for(&team, wp, &team.listed.recovery_public, [&old[0], &old[1]]),
        (0, 0),
        "nothing for the old kit is left in the folder"
    );
    assert!(team.authority.app().rewrite_recovery_grants_view().unwrap().every_tender);
}

/// A PC that was restored from a backup can meet the grant of a later key before the event that names it. That grant
/// still opens with the old kit.
#[test]
fn uc_13_a_tender_waits_while_the_folder_holds_a_grant_that_the_pc_cannot_move() {
    let mut team = Team::enrolled();
    let wp = open_tender(&team);
    team.authority.app().sync().unwrap();
    let (backup, later) = (team.root.path().join("backup"), team.root.path().join("later"));
    let events = team.workpack_dir.join(wp.to_string()).join("events");
    copy_dir(&events, &later);
    team.authority.app = None;
    copy_dir(&team.authority.data_dir, &backup);
    team.authority.restart();
    team.authority.app().rotate_key_view(wp, &[]).unwrap();
    team.authority.app().sync().unwrap();

    team.authority.app = None;
    std::fs::remove_dir_all(&team.authority.data_dir).unwrap();
    copy_dir(&backup, &team.authority.data_dir);
    std::fs::rename(&events, team.root.path().join("whole")).unwrap();
    std::fs::rename(&later, &events).unwrap();
    team.authority.restart();
    assert!(!change_kit(&team).1, "the old sheets are still needed");

    copy_dir(&team.root.path().join("whole"), &events);
    assert!(team.authority.app().rewrite_recovery_grants_view().unwrap().every_tender);
}

/// After a restore this PC can hold a later key and its own grant of it, but not the event that names it. Once that
/// grant is deleted, only this PC's own note tells the next sync that a grant for the new kit is still to be written.
#[test]
fn uc_13_a_grant_that_no_event_names_reaches_the_new_kit_also_when_the_pc_stops_after_deleting_the_old_one() {
    let mut team = Team::enrolled();
    let wp = open_tender(&team);
    team.authority.app().sync().unwrap();
    let (backup, later) = (team.root.path().join("backup"), team.root.path().join("later"));
    let pack = team.workpack_dir.join(wp.to_string());
    copy_dir(&pack.join("events"), &later);
    team.authority.app = None;
    copy_dir(&team.authority.data_dir, &backup);
    team.authority.restart();
    team.authority.app().rotate_key_view(wp, &[]).unwrap();
    team.authority.app().sync().unwrap();
    let key = team.authority.store().load(ContentKeyId { workpack_id: wp, epoch: 2 }).unwrap().unwrap();

    team.authority.app = None;
    std::fs::remove_dir_all(&team.authority.data_dir).unwrap();
    copy_dir(&backup, &team.authority.data_dir);
    std::fs::remove_dir_all(pack.join("events")).unwrap();
    std::fs::rename(&later, pack.join("events")).unwrap();
    team.authority.restart();
    team.authority.store().store(&key).unwrap();

    // This PC holds a wrong first key for a while, so the tender goes on waiting after its later grant has moved.
    let (vault, first) = (team.authority.store(), ContentKeyId { workpack_id: wp, epoch: 1 });
    let right = vault.load(first).unwrap().unwrap();
    vault.delete(first).unwrap();
    vault.store(&ContentKey::from_keystore_bytes(first, &[9; 32])).unwrap();
    let (kit, every_tender) = change_kit(&team);
    assert!(!every_tender);
    vault.delete(first).unwrap();
    vault.store(&right).unwrap();
    // Now as if the PC had stopped right after the deletion.
    std::fs::remove_file(pack.join("keys").join("2-recovery.json")).unwrap();
    team.authority.restart();
    assert!(team.authority.app().rewrite_recovery_grants_view().unwrap().every_tender);
    assert_eq!(
        grants_for(&team, wp, &listed_kit(&team), [&kit[0], &kit[1]]),
        (2, 0),
        "both keys open with the new kit"
    );
}

/// A grant that was damaged and set aside may still open with the old kit, also when nothing has taken its place yet.
#[test]
fn uc_13_a_grant_that_was_set_aside_before_the_change_of_kit_does_not_outlive_it() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    team.authority.app().sync().unwrap();
    let keys = team.workpack_dir.join(wp.to_string()).join("keys");
    std::fs::rename(keys.join("1-recovery.json"), keys.join(".set-aside.1-recovery.json.0")).unwrap();
    let (kit, every_tender) = change_kit(&team);
    assert!(every_tender);
    assert_eq!(grants_for(&team, wp, &listed_kit(&team), [&kit[0], &kit[1]]), (1, 0));
}

/// The answer can be lost after the change took effect. The same sheets typed again must not be refused as sheets of
/// no known kit, because a person would then destroy the kit in force.
#[test]
fn uc_13_a_change_of_kit_whose_answer_was_lost_can_be_confirmed_again() {
    let mut team = Team::enrolled();
    let (kit, _) = change_kit(&team);
    let serial = team.authority.app().directory_view().unwrap().serial;
    let code = listed_kit(&team).kit_code();
    for _ in 0..2 {
        let again = team.authority.app().change_recovery_kit_view(&kit[2], &kit[0]).unwrap();
        assert_eq!((&again.code, again.every_tender), (&code, true));
        team.authority.restart();
    }
    assert_eq!(team.authority.app().directory_view().unwrap().serial, serial + 1, "only `listed_kit` signed one");
    let old = team.kit.each_ref().map(|share| share.to_printable().to_string());
    let error = team.authority.app().change_recovery_kit_view(&old[0], &old[1]).unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound, "the sheets of the old kit are of no use now");
}

/// The window can load again during the change and send the same sheets once more.
#[test]
fn uc_13_the_same_change_of_kit_sent_twice_at_once_succeeds_twice() {
    let team = Team::enrolled();
    let app = team.authority.app();
    let mut kit = [team.kit[0].to_printable().to_string(), team.kit[1].to_printable().to_string()];
    for turn in 0..5 {
        let next = app.next_recovery_kit_view(&kit[0], &kit[1]).unwrap();
        kit = [next.shares[0].clone(), next.shares[1].clone()];
        std::thread::scope(|scope| {
            let sent = [0, 1].map(|_| scope.spawn(|| app.change_recovery_kit_view(&kit[0], &kit[1])));
            for answer in sent {
                assert_eq!(answer.join().unwrap().map(|in_force| in_force.code), Ok(next.code.clone()), "turn {turn}");
            }
        });
    }
}

/// Two changes that start from the same directory would both sign the next serial, and one would be lost.
#[test]
fn uc_13_changes_of_the_directory_at_the_same_time_each_count() {
    let team = Team::enrolled();
    let app = team.authority.app();
    let before = app.directory_view().unwrap().serial;
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| (0..10).for_each(|_| drop(app.sign_directory_view().unwrap())));
        }
    });
    assert_eq!(app.directory_view().unwrap().serial, before + 40);
}

#[test]
fn uc_13_a_tender_that_a_pc_opened_before_it_heard_of_the_new_kit_moves_to_it_too() {
    let team = Team::enrolled();
    let (kit, every_tender) = change_kit(&team);
    assert!(every_tender, "there is none yet");
    let old = [team.kit[0].to_printable().to_string(), team.kit[1].to_printable().to_string()];
    let wp = team.bid_manager.app().open_work_pack(tender(team.authority.app().device_id())).unwrap();
    team.bid_manager.app().sync().unwrap();
    assert_eq!(grants_for(&team, wp, &team.listed.recovery_public, [&old[0], &old[1]]).0, 1, "sealed for the old kit");

    team.authority.app().sync().unwrap();
    assert_eq!(grants_for(&team, wp, &team.listed.recovery_public, [&old[0], &old[1]]), (0, 0));
    assert_eq!(grants_for(&team, wp, &listed_kit(&team), [&kit[0], &kit[2]]), (1, 0));
}

#[test]
fn uc_13_the_authority_changes_the_recovery_kit_when_two_current_shares_attest_it() {
    let mut team = Team::enrolled();
    let wp = open_tender(&team);
    let (shares, every_tender) = change_kit(&team);
    assert_eq!(shares.len(), 3);
    assert!(every_tender);
    assert!(team.authority.app().rewrite_recovery_grants_view().unwrap().every_tender);
    team.sync_all();

    let signed = team.authority.app().sign_directory_view().unwrap().signed;
    let authority = directory::claimed_authority(&signed).unwrap();
    let verified = directory::verify(&signed, &authority, 0).unwrap();
    team.listed.recovery_public = verified.recovery_public();
    team.listed.recovery_change = verified.recovery_change();
    team.listed.earlier_attested = verified.earlier_attested().cloned();
    team.listed.serial = verified.serial();
    team.directory = signed;
    for pc in [&team.bid_manager, &team.hse_lead, &team.finance_lead] {
        pc.app().enrol(&team.directory, &team.authority.app().fingerprint_code().unwrap(), RePin::Refuse).unwrap();
    }

    let old_directory = team.directory.clone();
    let old_code = team.authority.app().fingerprint_code().unwrap();
    let successor = successor_after_loss(&mut team);
    let old_first = team.kit[0].to_printable();
    let old_second = team.kit[2].to_printable();
    let old = successor.app().recover_keys_view(wp, &old_directory, &old_code, &old_first, &old_second).unwrap_err();
    assert_eq!(old.code, ErrorCode::Corrupt);

    let recovered = successor.app().recover_keys_view(wp, &old_directory, &old_code, &shares[0], &shares[2]).unwrap();
    assert!(recovered.epochs.starts_with(&[1]), "{recovered:?}");
    assert_eq!(recovered.refused_count, 0);
}

#[test]
fn uc_13_changing_the_recovery_kit_rewrites_the_grant_of_a_rotated_epoch() {
    let mut team = Team::enrolled();
    let wp = open_tender(&team);
    team.authority.app().rotate_key_view(wp, &[]).unwrap();
    let (shares, every_tender) = change_kit(&team);
    assert!(every_tender);
    team.sync_all();

    let signed = team.authority.app().sign_directory_view().unwrap().signed;
    let authority = directory::claimed_authority(&signed).unwrap();
    let verified = directory::verify(&signed, &authority, 0).unwrap();
    team.listed.recovery_public = verified.recovery_public();
    team.listed.recovery_change = verified.recovery_change();
    team.listed.earlier_attested = verified.earlier_attested().cloned();
    team.listed.serial = verified.serial();
    team.directory = signed;
    for pc in [&team.bid_manager, &team.hse_lead, &team.finance_lead] {
        pc.app().enrol(&team.directory, &team.authority.app().fingerprint_code().unwrap(), RePin::Refuse).unwrap();
    }

    let old_directory = team.directory.clone();
    let old_code = team.authority.app().fingerprint_code().unwrap();
    let successor = successor_after_loss(&mut team);
    let recovered = successor.app().recover_keys_view(wp, &old_directory, &old_code, &shares[0], &shares[2]).unwrap();
    assert!(recovered.epochs.contains(&1) && recovered.epochs.contains(&2), "{recovered:?}");
    assert_eq!(recovered.refused_count, 0);
}

#[test]
fn uc_13_a_department_lead_cannot_change_the_recovery_kit() {
    let team = Team::enrolled();
    let first = team.kit[0].to_printable();
    let second = team.kit[1].to_printable();
    let lead = team.hse_lead.app();
    assert_eq!(lead.next_recovery_kit_view(&first, &second).unwrap_err().code, ErrorCode::NotAllowed);
    assert_eq!(lead.change_recovery_kit_view(&first, &second).unwrap_err().code, ErrorCode::NotAllowed);
}

#[test]
fn uc_13_next_recovery_kit_view_refuses_a_mistyped_share() {
    let team = Team::enrolled();
    let error = team.authority.app().next_recovery_kit_view("short", "also-short").unwrap_err();
    assert_eq!(error.code, ErrorCode::CodeMistyped);
}

#[test]
fn uc_13_recover_keys_view_accepts_printed_shares() {
    let mut team = Team::enrolled();
    let wp = open_tender(&team);
    let old_directory = team.directory.clone();
    let old_code = team.authority.app().fingerprint_code().unwrap();
    let successor = successor_after_loss(&mut team);
    let first = team.kit[0].to_printable();
    let second = team.kit[2].to_printable();
    let recovered = successor.app().recover_keys_view(wp, &old_directory, &old_code, &first, &second).unwrap();
    assert!(recovered.epochs.starts_with(&[1]), "{recovered:?}");
    assert_eq!(recovered.refused_count, 0);
}

#[test]
fn uc_13_take_over_proposal_view_returns_a_keep_code() {
    let mut team = Team::enrolled();
    let wp = open_tender(&team);
    team.set_clocks("2027-02-01T10:10:00Z");
    team.sync_all();
    let lost = team.authority.app().device_id();
    let successor = successor_after_loss(&mut team);
    let proposal = team
        .bid_manager
        .app()
        .take_over_proposal_view(wp, lost, ts("2027-02-01T10:20:00Z"), successor.app().device_id())
        .unwrap();
    assert_ne!(proposal.keep_code, "");
    assert!(proposal.removed.iter().any(|id| id == &lost.to_string()));
}

#[test]
fn uc_13_rotate_key_view_writes_a_rotation_event() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let ack = team.authority.app().rotate_key_view(wp, &[]).unwrap();
    assert_eq!(ack.event_id.len(), 64);
    assert!(ack.event_id.chars().all(|c| c.is_ascii_hexdigit()));
}

#[test]
fn uc_13_a_department_lead_cannot_rotate_the_tender_key() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let error = team.hse_lead.app().rotate_key_view(wp, &[]).unwrap_err();
    assert_eq!(error.code, ErrorCode::NotAllowed);
}

#[test]
fn uc_13_the_authority_marks_a_pc_inactive_and_signs_the_next_directory() {
    let team = Team::enrolled();
    let hse = team.hse_lead.app().device_id();
    let listed = team.authority.app().mark_directory_inactive_view(hse).unwrap();
    assert!(listed.devices.iter().any(|row| row.device_id == hse.to_string() && row.status == "inactive"));
    let signed = team.authority.app().sign_directory_view().unwrap();
    assert!(signed.serial > listed.serial);
    assert_ne!(signed.signed.len(), 0);
}

#[test]
fn uc_16_the_authority_adds_a_pc_after_the_typed_code_matches() {
    let team = Team::enrolled();
    let extra =
        Pc::new(team.root.path(), "spare", team.finance_lead.key_id, Role::DepartmentLead, &team.workpack_dir, 9);
    let public = extra.app().this_pc().unwrap();
    let error = team
        .authority
        .app()
        .add_directory_device_view(
            &public.public_keys,
            Some(&team.finance_lead.key_id.to_string()),
            None,
            "department_lead",
            "short",
        )
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::CodeMistyped);
    let listed = team
        .authority
        .app()
        .add_directory_device_view(
            &public.public_keys,
            Some(&team.finance_lead.key_id.to_string()),
            None,
            "department_lead",
            &public.fingerprint_code,
        )
        .unwrap();
    let extra_id = extra.app().device_id().to_string();
    assert!(listed.devices.iter().any(|row| row.device_id == extra_id && row.status == "active"));
    assert!(
        listed.devices.iter().any(|row| {
            row.device_id == team.finance_lead.app().device_id().to_string() && row.status == "inactive"
        })
    );
}

#[test]
fn uc_13_a_team_pc_re_pins_only_after_confirm_repin() {
    let team = Team::enrolled();
    let lost = team.authority.app().device_id();
    let successor =
        Pc::new(team.root.path(), "successor", team.authority.key_id, Role::Authority, &team.workpack_dir, 5);
    let mut listed = team.listed.clone();
    for entry in &mut listed.devices {
        if entry.device.device_id == lost {
            entry.status = DeviceStatus::Inactive;
        }
    }
    listed.devices.push(kotev_crypto::directory::DirectoryEntry {
        device: successor.app().device_public().unwrap(),
        key_id: successor.key_id,
        role: Role::Authority,
        status: DeviceStatus::Active,
    });
    let signed = sign_next(successor.app(), &mut listed);
    let code = successor.app().fingerprint_code().unwrap();
    let refused = team.bid_manager.app().pin_authority(&signed, &code).unwrap_err();
    assert_eq!(refused.code, ErrorCode::AlreadyPinned);
    team.bid_manager.app().confirm_repin(&signed, &code).unwrap();
    assert_eq!(team.bid_manager.app().actor().unwrap().device_id, team.bid_manager.app().device_id());
}

#[test]
fn enrol_deliver_keys_grants_the_epoch_in_use() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    team.authority.app().deliver_keys(wp).unwrap();
    assert!(team.hse_lead.app().holds_key(wp, 1).unwrap());
}

#[test]
fn f9_reanchor_view_refuses_a_mistyped_share() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let error = team.authority.app().reanchor_view(wp, "short", "also-short").unwrap_err();
    assert_eq!(error.code, ErrorCode::CodeMistyped);
}

#[test]
fn uc_13_the_bid_manager_reads_the_pc_list_to_propose_a_take_over_and_a_lead_does_not() {
    let team = Team::enrolled();
    let listed = team.authority.app().directory_view().unwrap();
    let read = team.bid_manager.app().directory_view().unwrap();
    assert_eq!(read.authority_code, listed.authority_code);
    assert_eq!(read.devices.len(), listed.devices.len());
    assert_eq!(team.hse_lead.app().directory_view().unwrap_err().code, ErrorCode::NotAllowed);
}

#[test]
fn a_department_lead_cannot_sign_the_directory() {
    let team = Team::enrolled();
    let error = team.hse_lead.app().sign_directory_view().unwrap_err();
    assert_eq!(error.code, ErrorCode::NotAllowed);
}

#[test]
fn uc_13_the_authority_revokes_a_key_and_marks_its_pc_inactive() {
    let team = Team::enrolled();
    let key = team.hse_lead.key_id.to_string();
    let change = team.authority.app().revoke_key_view(&key).unwrap();
    assert_eq!(change.key_id, key);
    assert!(change.removed_device.is_some());
    let listed = team.authority.app().directory_view().unwrap();
    assert!(listed.devices.iter().any(|row| row.key_id == key && row.status == "inactive"));
    let ring = team.authority.app().key_ring_view().unwrap();
    assert!(ring.holders.iter().any(|holder| holder.key_id == key && holder.status == "revoked"));
}

#[test]
fn uc_16_the_authority_reassigns_a_key_to_a_named_successor() {
    let team = Team::enrolled();
    let key = team.hse_lead.key_id.to_string();
    let change = team.authority.app().reassign_key_view(&key, "Successor").unwrap();
    assert!(change.removed_device.is_some());
    let ring = team.authority.app().key_ring_view().unwrap();
    assert!(ring.holders.iter().any(|holder| holder.key_id == key
        && holder.person.as_deref() == Some("Successor")
        && holder.status == "issued"));
    let listed = team.authority.app().directory_view().unwrap();
    assert!(listed.devices.iter().any(|row| row.key_id == key && row.status == "inactive"));
}

/// The key ring that a removal wrote, beside a directory that still lists the PC: what a crash between the two leaves.
fn cut_short(team: &mut Team) -> DeviceId {
    let removed = team.hse_lead.app().device_id();
    team.listed.serial = team.authority.app().directory_view().unwrap().serial;
    sign_next(team.authority.app(), &mut team.listed);
    assert!(is_active(team, removed));
    removed
}

fn is_active(team: &Team, device_id: DeviceId) -> bool {
    let listed = team.authority.app().directory_view().unwrap().devices;
    listed.iter().any(|row| row.device_id == device_id.to_string() && row.status == "active")
}

#[test]
fn uc_13_the_next_sync_ends_a_revoke_or_a_hand_over_that_was_cut_short() {
    for successor in [None, Some("Successor")] {
        let mut team = Team::enrolled();
        let key = team.hse_lead.key_id.to_string();
        let app = team.authority.app();
        match successor {
            None => app.revoke_key_view(&key).unwrap(),
            Some(person) => app.reassign_key_view(&key, person).unwrap(),
        };
        let removed = cut_short(&mut team);
        team.hse_lead.app().sync().unwrap();
        assert!(is_active(&team, removed), "only the Authority's PC ends it");
        team.authority.app().sync().unwrap();
        assert!(!is_active(&team, removed), "{successor:?}");
        let serial = team.authority.app().directory_view().unwrap().serial;
        team.authority.app().sync().unwrap();
        assert_eq!(team.authority.app().directory_view().unwrap().serial, serial, "once is enough");
    }
}

#[test]
fn uc_13_a_key_ring_that_the_lost_pc_left_in_the_folder_removes_nobody_by_itself() {
    let mut team = Team::enrolled();
    team.authority.app().revoke_key_view(&team.hse_lead.key_id.to_string()).unwrap();
    let listed_again = cut_short(&mut team);
    let successor = successor_after_loss(&mut team);
    successor.app().key_ring_view().unwrap();
    successor.app().sync().unwrap();
    let listed = successor.app().directory_view().unwrap().devices;
    assert!(
        listed.iter().any(|row| row.device_id == listed_again.to_string() && row.status == "active"),
        "the thief with the lost PC can write such a file, so only a person acts on it"
    );
}

#[test]
fn a_department_lead_cannot_revoke_a_key() {
    let team = Team::enrolled();
    let error = team.hse_lead.app().revoke_key_view(&team.hse_lead.key_id.to_string()).unwrap_err();
    assert_eq!(error.code, ErrorCode::NotAllowed);
}

#[test]
fn a_team_pc_reads_the_pinned_authority_code() {
    let team = Team::enrolled();
    let shown = team.hse_lead.app().pinned_authority_code_view().unwrap();
    assert_eq!(shown, team.authority.app().fingerprint_code().unwrap());
}

#[test]
fn uc_16_a_pc_added_after_the_key_ring_is_first_read_can_still_be_revoked() {
    let team = Team::enrolled();
    let before = team.authority.app().key_ring_view().unwrap();
    assert!(before.holders.iter().all(|holder| holder.person.is_none()));
    let extra_key = id(9);
    let extra = Pc::new(team.root.path(), "new-lead", extra_key, Role::DepartmentLead, &team.workpack_dir, 9);
    let public = extra.app().this_pc().unwrap();
    team.authority
        .app()
        .add_directory_device_view(
            &public.public_keys,
            Some(&extra_key.to_string()),
            None,
            "department_lead",
            &public.fingerprint_code,
        )
        .unwrap();
    let ring = team.authority.app().key_ring_view().unwrap();
    let extra_id = extra.app().device_id().to_string();
    assert!(
        ring.holders.iter().any(|holder| {
            holder.key_id == extra_key.to_string()
                && holder.status == "active"
                && holder.device_id.as_deref() == Some(extra_id.as_str())
        }),
        "a PC added after the first key-ring read must appear on the ring: {ring:?}"
    );
    let change = team.authority.app().revoke_key_view(&extra_key.to_string()).unwrap();
    assert_eq!(change.removed_device.as_deref(), Some(extra_id.as_str()));
    let listed = team.authority.app().directory_view().unwrap();
    assert!(listed.devices.iter().any(|row| row.device_id == extra_id && row.status == "inactive"));
}

#[test]
fn uc_16_a_successor_enrolled_after_reassign_is_bound_and_can_be_revoked() {
    let team = Team::enrolled();
    let key = team.hse_lead.key_id.to_string();
    team.authority.app().key_ring_view().unwrap();
    team.authority.app().reassign_key_view(&key, "Successor").unwrap();
    let successor =
        Pc::new(team.root.path(), "hse-successor", team.hse_lead.key_id, Role::DepartmentLead, &team.workpack_dir, 8);
    let public = successor.app().this_pc().unwrap();
    team.authority
        .app()
        .add_directory_device_view(&public.public_keys, Some(&key), None, "department_lead", &public.fingerprint_code)
        .unwrap();
    let successor_id = successor.app().device_id().to_string();
    let ring = team.authority.app().key_ring_view().unwrap();
    assert!(
        ring.holders.iter().any(|holder| {
            holder.key_id == key
                && holder.person.as_deref() == Some("Successor")
                && holder.status == "active"
                && holder.device_id.as_deref() == Some(successor_id.as_str())
        }),
        "the successor PC must bind to the reassigned key: {ring:?}"
    );
    let change = team.authority.app().revoke_key_view(&key).unwrap();
    assert_eq!(change.removed_device.as_deref(), Some(successor_id.as_str()));
    let listed = team.authority.app().directory_view().unwrap();
    assert!(listed.devices.iter().any(|row| row.device_id == successor_id && row.status == "inactive"));
}

#[test]
fn uc_13_a_revoked_key_stays_revoked_when_the_local_ring_file_is_gone() {
    let team = Team::enrolled();
    let key = team.hse_lead.key_id.to_string();
    team.authority.app().revoke_key_view(&key).unwrap();
    std::fs::remove_file(team.authority.data_dir.join("key-ring.json")).unwrap();
    let ring = team.authority.app().key_ring_view().unwrap();
    assert!(
        ring.holders.iter().any(|holder| holder.key_id == key && holder.status == "revoked"),
        "a missing local ring file must not restore a revoked key from the directory: {ring:?}"
    );
}

#[test]
fn uc_13_a_replacement_authority_pc_reads_the_revoked_key_from_the_shared_ring() {
    let mut team = Team::enrolled();
    let key = team.hse_lead.key_id.to_string();
    team.authority.app().revoke_key_view(&key).unwrap();
    let successor = successor_after_loss(&mut team);
    assert!(!successor.data_dir.join("key-ring.json").is_file());
    let ring = successor.app().key_ring_view().unwrap();
    assert!(
        ring.holders.iter().any(|holder| holder.key_id == key && holder.status == "revoked"),
        "the replacement Authority PC must keep the revoked key revoked: {ring:?}"
    );
}

#[test]
fn uc_13_the_key_ring_still_opens_after_a_revoked_key_is_replaced_and_both_ring_files_are_gone() {
    let team = Team::enrolled();
    let fifth_key = id(8);
    let fifth = Pc::new(team.root.path(), "fifth-lead", fifth_key, Role::DepartmentLead, &team.workpack_dir, 8);
    let fifth_public = fifth.app().this_pc().unwrap();
    team.authority
        .app()
        .add_directory_device_view(
            &fifth_public.public_keys,
            Some(&fifth_key.to_string()),
            None,
            "department_lead",
            &fifth_public.fingerprint_code,
        )
        .unwrap();
    team.authority.app().revoke_key_view(&fifth_key.to_string()).unwrap();
    let extra_key = id(9);
    let extra = Pc::new(team.root.path(), "replacement-lead", extra_key, Role::DepartmentLead, &team.workpack_dir, 9);
    let public = extra.app().this_pc().unwrap();
    team.authority
        .app()
        .add_directory_device_view(
            &public.public_keys,
            Some(&extra_key.to_string()),
            None,
            "department_lead",
            &public.fingerprint_code,
        )
        .unwrap();
    std::fs::remove_file(team.authority.data_dir.join("key-ring.json")).unwrap();
    std::fs::remove_file(team.workpack_dir.join("key-ring.json")).unwrap();
    let ring = team.authority.app().key_ring_view().unwrap();
    assert!(
        ring.holders.iter().any(|holder| holder.key_id == extra_key.to_string() && holder.status == "active"),
        "the replacement key must still open after both ring files are gone: {ring:?}"
    );
    assert!(
        ring.holders.iter().any(|holder| holder.key_id == fifth_key.to_string() && holder.status == "revoked"),
        "a revoked key must stay revoked after both ring files are gone: {ring:?}"
    );
    assert!(
        ring.holders.iter().all(|holder| holder.key_id != fifth_key.to_string() || holder.status != "issued"),
        "a revoked key must not come back as issued: {ring:?}"
    );
}

#[test]
fn uc_13_a_revoked_key_cannot_be_added_back_as_an_active_pc() {
    let team = Team::enrolled();
    let key = team.hse_lead.key_id.to_string();
    team.authority.app().revoke_key_view(&key).unwrap();
    let again =
        Pc::new(team.root.path(), "hse-again", team.hse_lead.key_id, Role::DepartmentLead, &team.workpack_dir, 11);
    let public = again.app().this_pc().unwrap();
    let error = team
        .authority
        .app()
        .add_directory_device_view(&public.public_keys, Some(&key), None, "department_lead", &public.fingerprint_code)
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::NotAllowed);
    let listed = team.authority.app().directory_view().unwrap();
    let again_id = again.app().device_id().to_string();
    assert!(listed.devices.iter().all(|row| row.device_id != again_id));
    assert!(listed.devices.iter().any(|row| row.key_id == key && row.status == "inactive"));
    let ring = team.authority.app().key_ring_view().unwrap();
    assert!(ring.holders.iter().any(|holder| holder.key_id == key && holder.status == "revoked"));
}

#[test]
fn uc_16_a_successor_can_still_be_enrolled_after_both_ring_files_are_gone() {
    let team = Team::enrolled();
    let key = team.hse_lead.key_id.to_string();
    team.authority.app().reassign_key_view(&key, "Successor").unwrap();
    std::fs::remove_file(team.authority.data_dir.join("key-ring.json")).unwrap();
    std::fs::remove_file(team.workpack_dir.join("key-ring.json")).unwrap();
    let successor =
        Pc::new(team.root.path(), "hse-successor", team.hse_lead.key_id, Role::DepartmentLead, &team.workpack_dir, 8);
    let public = successor.app().this_pc().unwrap();
    team.authority
        .app()
        .add_directory_device_view(&public.public_keys, Some(&key), None, "department_lead", &public.fingerprint_code)
        .unwrap();
    let successor_id = successor.app().device_id().to_string();
    let ring = team.authority.app().key_ring_view().unwrap();
    assert!(
        ring.holders.iter().any(|holder| {
            holder.key_id == key
                && holder.status == "active"
                && holder.device_id.as_deref() == Some(successor_id.as_str())
        }),
        "a reassigned key must still bind its successor after both ring files are gone: {ring:?}"
    );
}

#[test]
fn uc_13_the_key_ring_opens_after_eight_listed_keys_and_both_ring_files_are_gone() {
    let team = Team::enrolled();
    for n in 8..14 {
        let key = id(n);
        let pc = Pc::new(team.root.path(), &format!("lead-{n}"), key, Role::DepartmentLead, &team.workpack_dir, n);
        let public = pc.app().this_pc().unwrap();
        team.authority
            .app()
            .add_directory_device_view(
                &public.public_keys,
                Some(&key.to_string()),
                None,
                "department_lead",
                &public.fingerprint_code,
            )
            .unwrap();
        team.authority.app().revoke_key_view(&key.to_string()).unwrap();
    }
    std::fs::remove_file(team.authority.data_dir.join("key-ring.json")).unwrap();
    std::fs::remove_file(team.workpack_dir.join("key-ring.json")).unwrap();
    let ring = team.authority.app().key_ring_view().unwrap();
    let live = ring.holders.iter().filter(|holder| holder.status != "revoked").count();
    assert_eq!(live, 4, "historical revoked keys must not fill the package: {ring:?}");
    assert!(
        ring.holders
            .iter()
            .any(|holder| holder.key_id == team.hse_lead.key_id.to_string() && holder.status == "active")
    );
}

#[test]
fn uc_13_an_inactive_authority_cannot_replace_the_shared_ring_after_the_new_pc_has_read_it() {
    let mut team = Team::enrolled();
    team.authority.app().key_ring_view().unwrap();
    let before_revoke = std::fs::read(team.workpack_dir.join("key-ring.json")).unwrap();
    let key = team.hse_lead.key_id.to_string();
    team.authority.app().revoke_key_view(&key).unwrap();
    let successor = successor_after_loss(&mut team);
    let ring = successor.app().key_ring_view().unwrap();
    assert!(ring.holders.iter().any(|holder| holder.key_id == key && holder.status == "revoked"));
    std::fs::remove_file(successor.data_dir.join("key-ring.json")).unwrap();
    std::fs::write(team.workpack_dir.join("key-ring.json"), before_revoke).unwrap();
    let ring = successor.app().key_ring_view().unwrap();
    assert!(
        ring.holders.iter().any(|holder| holder.key_id == key && holder.status == "revoked"),
        "an inactive Authority signature must not put a revoked key back: {ring:?}"
    );
}

#[test]
fn uc_13_reading_the_key_ring_twice_leaves_an_unchanged_shared_ring_alone() {
    let team = Team::enrolled();
    team.authority.app().key_ring_view().unwrap();
    let path = team.workpack_dir.join("key-ring.json");
    let before = std::fs::metadata(&path).unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    team.authority.app().key_ring_view().unwrap();
    let after = std::fs::metadata(&path).unwrap().modified().unwrap();
    assert_eq!(before, after);
}

#[test]
fn uc_13_an_older_shared_ring_cannot_undo_a_revocation() {
    let team = Team::enrolled();
    team.authority.app().key_ring_view().unwrap();
    let before_revoke = std::fs::read(team.workpack_dir.join("key-ring.json")).unwrap();
    let key = team.hse_lead.key_id.to_string();
    team.authority.app().revoke_key_view(&key).unwrap();
    std::fs::remove_file(team.authority.data_dir.join("key-ring.json")).unwrap();
    std::fs::write(team.workpack_dir.join("key-ring.json"), before_revoke).unwrap();
    let ring = team.authority.app().key_ring_view().unwrap();
    assert!(
        ring.holders.iter().any(|holder| holder.key_id == key && holder.status == "revoked"),
        "an older shared ring must not put a revoked key back: {ring:?}"
    );
    let again =
        Pc::new(team.root.path(), "hse-again", team.hse_lead.key_id, Role::DepartmentLead, &team.workpack_dir, 12);
    let public = again.app().this_pc().unwrap();
    let error = team
        .authority
        .app()
        .add_directory_device_view(&public.public_keys, Some(&key), None, "department_lead", &public.fingerprint_code)
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::NotAllowed);
}

#[test]
fn uc_13_a_damaged_shared_ring_does_not_stop_a_revoke() {
    let team = Team::enrolled();
    team.authority.app().key_ring_view().unwrap();
    std::fs::write(team.workpack_dir.join("key-ring.json"), b"{").unwrap();
    let key = team.hse_lead.key_id.to_string();
    let change = team.authority.app().revoke_key_view(&key).unwrap();
    assert_eq!(change.key_id, key);
    let ring = team.authority.app().key_ring_view().unwrap();
    assert!(ring.holders.iter().any(|holder| holder.key_id == key && holder.status == "revoked"));
}

#[test]
fn uc_16_a_reassigned_key_stays_issued_when_both_ring_files_are_gone() {
    let team = Team::enrolled();
    let key = team.hse_lead.key_id.to_string();
    team.authority.app().reassign_key_view(&key, "Successor").unwrap();
    std::fs::remove_file(team.authority.data_dir.join("key-ring.json")).unwrap();
    std::fs::remove_file(team.workpack_dir.join("key-ring.json")).unwrap();
    let ring = team.authority.app().key_ring_view().unwrap();
    assert!(
        ring.holders.iter().any(|holder| holder.key_id == key && holder.status == "issued"),
        "a reassigned key must stay issued until its successor is added: {ring:?}"
    );
    let change = team.authority.app().revoke_key_view(&key).unwrap();
    assert_eq!(change.key_id, key);
}

#[test]
fn c_01_marking_a_pc_inactive_does_not_free_its_key_slot() {
    let team = Team::enrolled();
    let fifth_key = id(8);
    let fifth = Pc::new(team.root.path(), "fifth-lead", fifth_key, Role::DepartmentLead, &team.workpack_dir, 8);
    let fifth_public = fifth.app().this_pc().unwrap();
    team.authority
        .app()
        .add_directory_device_view(
            &fifth_public.public_keys,
            Some(&fifth_key.to_string()),
            None,
            "department_lead",
            &fifth_public.fingerprint_code,
        )
        .unwrap();
    team.authority.app().key_ring_view().unwrap();
    team.authority.app().mark_directory_inactive_view(fifth.app().device_id()).unwrap();
    let extra_key = id(9);
    let extra = Pc::new(team.root.path(), "sixth-lead", extra_key, Role::DepartmentLead, &team.workpack_dir, 9);
    let public = extra.app().this_pc().unwrap();
    let error = team
        .authority
        .app()
        .add_directory_device_view(
            &public.public_keys,
            Some(&extra_key.to_string()),
            None,
            "department_lead",
            &public.fingerprint_code,
        )
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::Refused);
    let ring = team.authority.app().key_ring_view().unwrap();
    assert!(
        ring.holders.iter().all(|holder| holder.key_id != extra_key.to_string()),
        "a refused add must leave the key ring readable: {ring:?}"
    );
    assert!(ring.holders.iter().any(|holder| holder.key_id == fifth_key.to_string()));
}

#[test]
fn destroy_local_data_deletes_the_store_file_only_after_the_typed_confirm() {
    let team = Team::enrolled();
    team.authority.app().key_ring_view().unwrap();
    let store = team.authority.data_dir.join("kotev.db");
    assert!(store.is_file());
    let error = team.authority.app().destroy_local_data_view("no", Some(0)).unwrap_err();
    assert_eq!(error.code, ErrorCode::Invalid);
    assert!(store.is_file());
    assert!(team.authority.app().destroy_local_data_view("DESTROY", Some(0)).unwrap());
    assert!(!store.is_file());
    for file in ["local.json", "key-ring.json", "key-ring.accepted", "revoked-keys.json", "notification-routes.json"] {
        assert!(!team.authority.data_dir.join(file).is_file(), "{file} must be gone after destroy");
    }
}

/// A sync that stops for another reason than a folder out of reach leaves changes behind that nobody else has.
#[test]
fn uc_13_changes_that_never_reached_the_work_pack_are_told_before_the_local_data_is_destroyed() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    team.sync_all();
    let lead = team.hse_lead.app();
    assert_eq!(lead.sync_status().unwrap().unsent, 0);
    lead.set_section_publishable(hse_section(), true).unwrap();
    let version = lead.publish_version(wp, hse_section(), b"6.1 Our certificate").unwrap();
    team.hse_lead.store().forget_section(wp, version).unwrap();

    let synced = lead.sync_workpack_view().unwrap();
    assert!(!synced.offline);
    assert_eq!(synced.sync.unsent, 1);
    assert_eq!(synced.sync.last_pass.unwrap().failure.unwrap().code, ErrorCode::NotFound);
    assert_eq!(lead.destroy_local_data_view("DESTROY", Some(0)).unwrap_err().code, ErrorCode::Conflict);
    assert!(team.hse_lead.data_dir.join("kotev.db").is_file());
    assert!(lead.destroy_local_data_view("DESTROY", Some(1)).unwrap());
    assert!(
        lead.destroy_local_data_view("DESTROY", Some(0)).unwrap(),
        "a second try goes on where the first one stopped"
    );
}

#[test]
fn uc_13_a_damaged_local_ring_still_opens_from_the_shared_ring() {
    let team = Team::enrolled();
    let key = team.hse_lead.key_id.to_string();
    team.authority.app().reassign_key_view(&key, "Named Successor").unwrap();
    std::fs::write(team.authority.data_dir.join("key-ring.json"), b"{").unwrap();
    let ring = team.authority.app().key_ring_view().unwrap();
    assert!(
        ring.holders.iter().any(|holder| holder.key_id == key && holder.person.as_deref() == Some("Named Successor")),
        "a damaged local ring must fall back to the shared ring, not a directory rebuild: {ring:?}"
    );
}

#[test]
fn uc_13_a_rolled_back_shared_revoked_list_cannot_undo_a_revocation() {
    let team = Team::enrolled();
    team.authority.app().key_ring_view().unwrap();
    let before_revoked = std::fs::read(team.authority.data_dir.join("revoked-keys.json")).unwrap();
    let key = team.hse_lead.key_id.to_string();
    team.authority.app().revoke_key_view(&key).unwrap();
    std::fs::write(team.workpack_dir.join("revoked-keys.json"), &before_revoked).unwrap();
    std::fs::write(team.authority.data_dir.join("revoked-keys.json"), before_revoked).unwrap();
    std::fs::remove_file(team.authority.data_dir.join("key-ring.json")).unwrap();
    let ring = team.authority.app().key_ring_view().unwrap();
    assert!(
        ring.holders.iter().any(|holder| holder.key_id == key && holder.status == "revoked"),
        "a rolled-back revoked list must not undo a revocation the shared ring still records: {ring:?}"
    );
}

#[test]
fn uc_13_marking_a_pc_inactive_releases_that_device_on_the_key_ring() {
    let team = Team::enrolled();
    team.authority.app().key_ring_view().unwrap();
    let device = team.hse_lead.app().device_id();
    team.authority.app().mark_directory_inactive_view(device).unwrap();
    let ring = team.authority.app().key_ring_view().unwrap();
    let holder = ring.holders.iter().find(|holder| holder.key_id == team.hse_lead.key_id.to_string()).unwrap();
    assert_eq!(holder.status, "issued", "an inactive PC must leave the key waiting for a replacement: {ring:?}");
    assert_eq!(holder.device_id, None);
}

#[test]
fn uc_13_a_rolled_back_local_revoked_list_cannot_hide_the_shared_list() {
    let team = Team::enrolled();
    team.authority.app().key_ring_view().unwrap();
    let before_ring = std::fs::read(team.workpack_dir.join("key-ring.json")).unwrap();
    let before_revoked = std::fs::read(team.authority.data_dir.join("revoked-keys.json")).unwrap();
    let key = team.hse_lead.key_id.to_string();
    team.authority.app().revoke_key_view(&key).unwrap();
    std::fs::write(team.workpack_dir.join("key-ring.json"), before_ring).unwrap();
    std::fs::write(team.authority.data_dir.join("revoked-keys.json"), before_revoked).unwrap();
    std::fs::remove_file(team.authority.data_dir.join("key-ring.json")).unwrap();
    let ring = team.authority.app().key_ring_view().unwrap();
    assert!(
        ring.holders.iter().any(|holder| holder.key_id == key && holder.status == "revoked"),
        "the shared revoked list must still revoke a key when the local list was rolled back: {ring:?}"
    );
}

#[test]
fn uc_13_revoke_after_mark_inactive_still_names_the_removed_pc() {
    let team = Team::enrolled();
    team.authority.app().key_ring_view().unwrap();
    let device = team.hse_lead.app().device_id();
    team.authority.app().mark_directory_inactive_view(device).unwrap();
    let change = team.authority.app().revoke_key_view(&team.hse_lead.key_id.to_string()).unwrap();
    assert_eq!(change.removed_device.as_deref(), Some(device.to_string().as_str()));
}

#[test]
fn uc_13_the_key_ring_opens_when_the_shared_folder_is_missing() {
    let mut team = Team::enrolled();
    team.authority.app().key_ring_view().unwrap();
    let missing = team.root.path().join("missing-workpack");
    team.authority.restart_with_workpack_dir(&missing);
    let ring = team.authority.app().key_ring_view().unwrap();
    assert!(
        ring.holders.iter().any(|holder| holder.key_id == team.authority.key_id.to_string()),
        "the local key ring must open while the shared folder is missing: {ring:?}"
    );
}

#[test]
fn uc_13_revoke_refuses_when_the_shared_folder_is_missing() {
    let mut team = Team::enrolled();
    team.authority.app().key_ring_view().unwrap();
    let missing = team.root.path().join("missing-workpack");
    team.authority.restart_with_workpack_dir(&missing);
    let key = team.hse_lead.key_id.to_string();
    let error = team.authority.app().revoke_key_view(&key).unwrap_err();
    assert_eq!(error.code, ErrorCode::Unavailable);
    let ring = team.authority.app().key_ring_view().unwrap();
    assert!(
        ring.holders.iter().any(|holder| holder.key_id == key && holder.status == "active"),
        "a revoke that cannot write the shared folder must leave the key active: {ring:?}"
    );
}

#[test]
fn uc_13_a_failed_revoke_does_not_leave_the_key_issued() {
    let team = Team::enrolled();
    team.authority.app().key_ring_view().unwrap();
    // unshare -rn maps this process to uid 0, and root can still write a read-only directory.
    // A directory in place of revoked-keys.json makes the rename fail for every uid.
    let path = team.authority.data_dir.join("revoked-keys.json");
    let backup = team.authority.data_dir.join("revoked-keys.json.bak");
    if path.exists() {
        std::fs::rename(&path, &backup).unwrap();
    }
    std::fs::create_dir(&path).unwrap();
    let key = team.hse_lead.key_id.to_string();
    let revoked = team.authority.app().revoke_key_view(&key);
    std::fs::remove_dir(&path).unwrap();
    if backup.exists() {
        std::fs::rename(&backup, &path).unwrap();
    }
    let error = revoked.unwrap_err();
    assert_eq!(error.code, ErrorCode::Unavailable);
    let ring = team.authority.app().key_ring_view().unwrap();
    let holder = ring.holders.iter().find(|holder| holder.key_id == key).unwrap();
    assert_ne!(holder.status, "issued", "a failed revoke must not leave the key waiting for a successor: {ring:?}");
    assert_eq!(holder.status, "active");

    // A sync does not carry out half of it: a PC that is off the list while its key is not revoked frees the key.
    let status = || {
        team.authority.app().sync().unwrap();
        let ring = team.authority.app().key_ring_view().unwrap();
        let listed = team.authority.app().directory_view().unwrap();
        let device = team.hse_lead.app().device_id().to_string();
        let of_the_pc = listed.devices.into_iter().find(|row| row.device_id == device).unwrap().status;
        (ring.holders.into_iter().find(|holder| holder.key_id == key).unwrap().status, of_the_pc)
    };
    assert_eq!(status(), ("active".to_owned(), "active".to_owned()));
    team.authority.app().revoke_key_view(&key).unwrap();
    assert_eq!(status(), ("revoked".to_owned(), "inactive".to_owned()));
}

#[test]
fn c_01_an_extended_licence_lets_the_directory_list_a_sixth_key() {
    let team = Team::enrolled();
    let authority = team.authority.app();
    let entropy = SeededEntropy::new(77);
    let vendor = SigningKey::generate(&entropy).unwrap();
    let licence = Licence {
        licence_id: id::<kotev_domain::ids::Uuid7>(501).into(),
        org_id: id(5),
        key_id: authority.actor().unwrap().key_id,
        device_hash: DeviceHash::of(authority.device_id()),
        package: Package::Extended,
        expires_at: ts("2028-02-20T00:00:00Z"),
    };
    let signed = issue(&licence, &vendor).unwrap();
    authority.install_licence(&signed, &vendor.verifying_key()).unwrap().unwrap();
    for (n, name) in [(9, "fifth-lead"), (10, "sixth-lead")] {
        let extra_key = id(n);
        let extra = Pc::new(team.root.path(), name, extra_key, Role::DepartmentLead, &team.workpack_dir, n);
        let public = extra.app().this_pc().unwrap();
        team.authority
            .app()
            .add_directory_device_view(
                &public.public_keys,
                Some(&extra_key.to_string()),
                None,
                "department_lead",
                &public.fingerprint_code,
            )
            .unwrap();
    }
    let listed = team.authority.app().directory_view().unwrap();
    assert_eq!(listed.devices.iter().filter(|row| row.status == "active").count(), 6);
}

#[test]
fn fr_70_the_licence_panel_says_where_the_licence_stands_and_why_a_file_was_refused() {
    let team = Team::enrolled();
    let authority = team.authority.app();
    let vendor = SigningKey::from_seed(&[70; 32]);
    let vendor_key = vendor.verifying_key();
    let code = ActivationChallenge::parse(&authority.activation_challenge().unwrap()).unwrap();
    let file = |licence: Licence, key: &SigningKey| {
        let path = team.root.path().join("from-the-vendor.licence");
        std::fs::write(&path, issue(&licence, key).unwrap()).unwrap();
        authority.install_licence_file_view(&path, &vendor_key)
    };
    let good = Licence {
        licence_id: id::<kotev_domain::ids::Uuid7>(501).into(),
        org_id: id(5),
        key_id: code.key_id,
        device_hash: code.device_hash,
        package: Package::Extended,
        expires_at: ts("2028-02-20T00:00:00Z"),
    };
    let standing = || {
        let view = authority.licence_from(Some(&vendor_key)).unwrap();
        (view.state, view.package)
    };
    assert_eq!(authority.licence_from(None).unwrap().state, LicenceState::NoVendorKey);
    assert_eq!(standing(), (LicenceState::NotInstalled, None));

    let refused = |licence: Licence, key: &SigningKey| file(licence, key).unwrap_err().code;
    let elsewhere = Licence { device_hash: DeviceHash::of(team.finance_lead.app().device_id()), ..good };
    let ended = Licence { expires_at: ts("2026-02-20T00:00:00Z"), ..good };
    assert_eq!(refused(good, &SigningKey::from_seed(&[71; 32])), ErrorCode::LicenceNotGenuine);
    assert_eq!(refused(elsewhere, &vendor), ErrorCode::LicenceForAnotherPc);
    assert_eq!(refused(ended, &vendor), ErrorCode::LicenceExpired);
    let photo = team.root.path().join("photo.jpg");
    for bytes in [b"not a licence".to_vec(), vec![b' '; 1_000_000]] {
        std::fs::write(&photo, bytes).unwrap();
        let error = authority.install_licence_file_view(&photo, &vendor_key).unwrap_err();
        assert_eq!(error.code, ErrorCode::LicenceUnreadable);
    }
    assert_eq!(standing(), (LicenceState::NotInstalled, None), "a refused file changes nothing");

    assert_eq!(file(good, &vendor).unwrap().state, LicenceState::Current);
    assert_eq!(standing(), (LicenceState::Current, Some(Package::Extended)));
    let another_vendor = SigningKey::from_seed(&[71; 32]).verifying_key();
    assert_eq!(authority.licence_from(Some(&another_vendor)).unwrap().state, LicenceState::Refused);
    team.set_clocks("2028-02-01T00:00:00Z");
    assert_eq!(standing().0, LicenceState::ExpiresSoon);
    team.set_clocks("2028-02-20T00:00:00Z");
    assert_eq!(standing().0, LicenceState::Expired);
}

#[test]
fn uc_13_a_replacement_authority_pc_lists_itself_with_the_recovery_kit() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let old_code = team.authority.app().fingerprint_code().unwrap();
    let successor =
        Pc::new(team.root.path(), "successor", team.authority.key_id, Role::Authority, &team.workpack_dir, 5);
    let first = team.kit[0].to_printable();
    let second = team.kit[2].to_printable();
    let signed = successor.app().replace_authority_pc_view(&team.directory, &old_code, &first, &second).unwrap();
    let listed = successor.app().directory_view().unwrap();
    let successor_id = successor.app().device_id().to_string();
    let lost_id = team.authority.app().device_id().to_string();
    assert!(listed.devices.iter().any(|row| row.device_id == successor_id && row.status == "active"));
    assert!(listed.devices.iter().any(|row| row.device_id == lost_id && row.status == "inactive"));
    assert_eq!(signed.serial, listed.serial);
    let recovered = successor.app().recover_keys_view(wp, &team.directory, &old_code, &first, &second).unwrap();
    assert!(recovered.epochs.starts_with(&[1]), "{recovered:?}");
}

#[test]
fn uc_13_a_replacement_authority_pc_lists_six_keys_without_a_licence_and_needs_one_for_a_seventh() {
    let team = Team::enrolled();
    let authority = team.authority.app();
    let entropy = SeededEntropy::new(77);
    let vendor = SigningKey::generate(&entropy).unwrap();
    let authority_licence = Licence {
        licence_id: id::<kotev_domain::ids::Uuid7>(501).into(),
        org_id: id(5),
        key_id: authority.actor().unwrap().key_id,
        device_hash: DeviceHash::of(authority.device_id()),
        package: Package::Extended,
        expires_at: ts("2028-02-20T00:00:00Z"),
    };
    let signed = issue(&authority_licence, &vendor).unwrap();
    authority.install_licence(&signed, &vendor.verifying_key()).unwrap().unwrap();
    for (n, name) in [(9, "fifth-lead"), (10, "sixth-lead")] {
        let extra_key = id(n);
        let extra = Pc::new(team.root.path(), name, extra_key, Role::DepartmentLead, &team.workpack_dir, n);
        let public = extra.app().this_pc().unwrap();
        team.authority
            .app()
            .add_directory_device_view(
                &public.public_keys,
                Some(&extra_key.to_string()),
                None,
                "department_lead",
                &public.fingerprint_code,
            )
            .unwrap();
    }
    let old_code = team.authority.app().fingerprint_code().unwrap();
    let directory = team.authority.app().sign_directory_view().unwrap().signed;
    let successor =
        Pc::new(team.root.path(), "successor", team.authority.key_id, Role::Authority, &team.workpack_dir, 5);
    let first = team.kit[0].to_printable();
    let second = team.kit[2].to_printable();
    successor.app().replace_authority_pc_view(&directory, &old_code, &first, &second).unwrap();
    let active = || {
        let listed = successor.app().directory_view().unwrap().devices;
        listed.iter().filter(|row| row.status == "active").map(|row| row.device_id.clone()).collect::<Vec<_>>()
    };
    assert_eq!(active().len(), 6, "an organisation keeps the keys it has when it loses the PC with the licence");
    assert!(active().contains(&successor.app().device_id().to_string()));

    let seventh = Pc::new(team.root.path(), "seventh-lead", id(11), Role::DepartmentLead, &team.workpack_dir, 11);
    let public = seventh.app().this_pc().unwrap();
    let add = || {
        let (keys, code) = (&public.public_keys, &public.fingerprint_code);
        successor.app().add_directory_device_view(
            keys,
            Some(&id::<KeyId>(11).to_string()),
            None,
            "department_lead",
            code,
        )
    };
    assert_eq!(add().unwrap_err().code, ErrorCode::Refused);
    assert_eq!(active().len(), 6);
    let successor_licence = Licence {
        licence_id: id::<kotev_domain::ids::Uuid7>(502).into(),
        org_id: id(5),
        key_id: successor.key_id,
        device_hash: DeviceHash::of(successor.app().device_id()),
        package: Package::Extended,
        expires_at: ts("2028-02-20T00:00:00Z"),
    };
    let successor_signed = issue(&successor_licence, &vendor).unwrap();
    successor.app().install_licence(&successor_signed, &vendor.verifying_key()).unwrap().unwrap();
    add().unwrap();
    assert_eq!(active().len(), 7);
    successor.app().mark_directory_inactive_view(seventh.app().device_id()).unwrap();
    assert_eq!(active().len(), 6);
}

#[test]
fn uc_16_the_authority_names_a_key_holder_and_the_name_survives_a_reload() {
    let team = Team::enrolled();
    let key = team.hse_lead.key_id.to_string();
    team.authority.app().rename_key_view(&key, "Amina HSE").unwrap();
    let ring = team.authority.app().key_ring_view().unwrap();
    assert!(ring.holders.iter().any(|holder| holder.key_id == key && holder.person.as_deref() == Some("Amina HSE")));
    assert_eq!(team.hse_lead.app().session().unwrap().person.as_str(), "Amina HSE");
    let refused = team.hse_lead.app().rename_key_view(&key, "Someone").unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotAllowed);
    let empty = team.authority.app().rename_key_view(&key, "   ").unwrap_err();
    assert_eq!(empty.code, ErrorCode::Invalid);
    let taken = team.authority.app().key_ring_view().unwrap();
    let other = taken.holders.iter().find(|holder| holder.key_id != key && holder.status != "revoked").unwrap();
    team.authority.app().rename_key_view(&other.key_id, "Tunde Bakare").unwrap();
    let duplicate = team.authority.app().rename_key_view(&key, "Tunde Bakare").unwrap_err();
    assert_eq!(duplicate.code, ErrorCode::Refused);
}
