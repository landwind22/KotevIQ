//! Destroying a tender across four PCs: after retention with a second PC's confirmation, and
//! early with the recovery kit.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use common::{NextTime, Pc, Team, copy_dir, open_tender, sign_next, started_with, tender, tender_id};
use kotev_app::AppError;
use kotev_app::ports::{ObjectName, Transport as _, WorkPackStore as _};
use kotev_crypto::directory::DeviceStatus;
use kotev_crypto::enrolment::RePin;
use kotev_crypto::entropy::SeededEntropy;
use kotev_crypto::recovery::{self, RecoveryKey};
use kotev_crypto::{ContentKey, ContentKeyId, KeyVault as _};
use kotev_desktop::app::ONLY_THE_CREATORS_PC_CONFIRMS;
use kotev_desktop::reminders::{Addresses, Routes, WindowTick};
use kotev_desktop::secrets::{SecretName, SecretStore as _};
use kotev_desktop::{App, ErrorCode};
use kotev_domain::DomainError;
use kotev_domain::event::{EventBody, OutcomeRecorded, ShredReason, TenderShredRequested};
use kotev_domain::fold::Rejection;
use kotev_domain::ids::WorkpackId;
use kotev_domain::org::Role;
use kotev_domain::tender::Outcome;
use kotev_sync::FolderTransport;
use kotev_testkit::fixtures::ts;

/// The sequencer's clock says the tender closed a hundred days ago, so by its own word the
/// ninety days of retention are over. An honest PC counts retention from when it first held
/// the close, and confirms only once that time has passed on its own clock.
#[test]
fn a_back_dated_close_by_the_sequencer_does_not_get_this_pcs_confirmation() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let authority = team.authority.app();
    team.authority.set_clock(ts("2026-10-24T10:00:00Z"));
    let close = OutcomeRecorded { because: None, outcome: Outcome::Withdrawn, retention_days: 90 };
    authority.execute(workpack_id, EventBody::OutcomeRecorded(close)).unwrap();
    team.set_clocks("2027-02-01T11:00:00Z");
    authority.request_retention_shred(workpack_id).unwrap();
    team.sync_all();

    assert_eq!(
        team.bid_manager.app().confirm_shred(workpack_id),
        Err(AppError::Domain(DomainError::RetentionNotReached)),
        "retention counts from when this PC first held the close"
    );
    team.sync_all();
    for pc in team.pcs() {
        assert!(pc.app().holds_key(workpack_id, 1).unwrap(), "{:?} still holds the tender", pc.role);
    }

    // Ninety days after the team first held the close, the software confirms by itself.
    team.set_clocks("2027-05-03T09:00:00Z");
    team.sync_all();
    for pc in team.pcs() {
        assert!(!pc.app().holds_key(workpack_id, 1).unwrap(), "{:?} shredded the tender", pc.role);
    }
}

/// The tender, closed ninety days before 1 February 2027 by the sequencer's clock, with the
/// retention shred requested on that day and held by every PC.
fn closed_and_requested(team: &Team) -> WorkpackId {
    let workpack_id = open_tender(team);
    let authority = team.authority.app();
    team.authority.set_clock(ts("2026-10-24T10:00:00Z"));
    let close = OutcomeRecorded { because: None, outcome: Outcome::Withdrawn, retention_days: 90 };
    authority.execute(workpack_id, EventBody::OutcomeRecorded(close)).unwrap();
    team.set_clocks("2027-02-01T11:00:00Z");
    authority.request_retention_shred(workpack_id).unwrap();
    team.sync_all();
    workpack_id
}

#[test]
fn s1_a_pc_that_did_not_create_the_tender_is_told_only_its_creator_confirms_the_deletion() {
    let team = Team::enrolled();
    let workpack_id = closed_and_requested(&team);
    for pc in [&team.hse_lead, &team.finance_lead] {
        assert_eq!(pc.app().confirm_shred(workpack_id), Err(ONLY_THE_CREATORS_PC_CONFIRMS.into()), "{:?}", pc.role);
    }
}

#[test]
fn s1_the_creators_pc_refused_for_another_reason_is_not_told_that_only_the_creators_pc_confirms() {
    let mut team = Team::enrolled();
    let workpack_id = closed_and_requested(&team);
    let creator = team.bid_manager.app().device_id();
    for entry in &mut team.listed.devices {
        if entry.device.device_id == creator {
            entry.status = DeviceStatus::Inactive;
        }
    }
    sign_next(team.authority.app(), &mut team.listed);
    team.authority.app().rotate_key(workpack_id, BTreeSet::from([creator])).unwrap();
    team.set_clocks("2027-05-03T09:00:00Z");
    let creators_pc = team.bid_manager.app();
    creators_pc.sync().unwrap();
    assert_eq!(creators_pc.confirm_shred(workpack_id), Err(AppError::Domain(DomainError::NotAllowed)));
}

/// FR-88: the Authority destroys a closed tender before retention ends. Only two shares of the
/// recovery kit make the request final; then every PC purges the tender on its next sync.
#[test]
fn fr_88_an_early_shred_with_two_shares_purges_on_every_pc_and_one_without_them_purges_nowhere() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let authority = team.authority.app();
    let close = OutcomeRecorded { because: None, outcome: Outcome::Withdrawn, retention_days: 3650 };
    authority.execute(workpack_id, EventBody::OutcomeRecorded(close)).unwrap();

    // Without the kit: a request no recovery key attested, as a stolen Authority PC could write.
    let early = EventBody::TenderShredRequested(TenderShredRequested { reason: ShredReason::ClientRequested });
    let unattested = authority.execute(workpack_id, early).unwrap();
    authority.sync().unwrap();
    let report = team.bid_manager.app().sync().unwrap();
    let refused = Rejection { event_id: unattested, reason: DomainError::NotAttested };
    assert_eq!(report.pulled[&workpack_id].rejected, vec![refused], "and N-17 tells the team");
    sync_each(&team);
    for pc in team.pcs() {
        assert!(pc.app().holds_key(workpack_id, 1).unwrap(), "{:?} keeps the tender", pc.role);
    }
    // Two shares of another kit are refused before anything is written.
    let other_kit = RecoveryKey::generate(&SeededEntropy::new(7)).unwrap().split(&SeededEntropy::new(8)).unwrap();
    assert_eq!(
        authority.request_early_shred(workpack_id, &other_kit[0], &other_kit[1]),
        Err(AppError::Port(recovery::WRONG_FINGERPRINT))
    );

    // Two shares of the organisation's kit: this PC purges once the request is uploaded, and
    // every other PC on its next sync.
    authority.request_early_shred(workpack_id, &team.kit[2], &team.kit[0]).unwrap();
    assert!(!authority.holds_key(workpack_id, 1).unwrap(), "the Authority's PC purged at once");
    sync_each(&team);
    for pc in team.pcs() {
        assert!(!pc.app().holds_key(workpack_id, 1).unwrap(), "{:?} purged the tender", pc.role);
        assert_eq!(pc.app().my_section(tender_id(), None).map_err(|e| e.code), Err(ErrorCode::Shredded));
    }
}

/// The PC that opened the tender is gone, so nobody confirms the retention request that waits. The two shares are
/// what is left, and the request that waits must not stand in their way.
#[test]
fn fr_88_two_shares_delete_a_tender_whose_retention_request_nobody_confirms() {
    let team = Team::enrolled();
    let workpack_id = closed_and_requested(&team);
    let authority = team.authority.app();
    assert!(authority.holds_key(workpack_id, 1).unwrap());
    authority.request_early_shred(workpack_id, &team.kit[2], &team.kit[0]).unwrap();
    sync_each(&team);
    assert_eq!(holds(&team, workpack_id), [false; 4]);
    authority.request_early_shred(workpack_id, &team.kit[2], &team.kit[0]).unwrap();
}

/// The files of the tender's sealed keys in the shared folder.
fn sealed_keys(team: &Team, workpack_id: WorkpackId) -> Vec<String> {
    let keys = team.workpack_dir.join(workpack_id.to_string()).join("keys");
    let mut names: Vec<String> =
        std::fs::read_dir(keys).unwrap().map(|file| file.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

/// Each sealed key opens with a PC's own key or with the recovery kit, and the encrypted files stay in the folder. So a
/// deletion that left the sealed keys there would have deleted nothing for whoever has a PC of the team.
#[test]
fn fr_23_fr_88_a_deletion_leaves_no_sealed_key_of_the_tender_in_the_folder() {
    let mut team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let (gone, away) = (team.finance_lead.app().device_id(), team.hse_lead.app().device_id());
    team.authority.app().record_outcome_view(workpack_id, "withdrawn", "", 3650, 0).unwrap();
    team.sync_all();
    assert_eq!(sealed_keys(&team, workpack_id).len(), 5, "four PCs and the recovery kit");
    let keys = team.workpack_dir.join(workpack_id.to_string()).join("keys");
    let for_the_kit = std::fs::read(keys.join("1-recovery.json")).unwrap();
    FolderTransport::new(team.workpack_dir.clone())
        .unwrap()
        .set_aside(workpack_id, &ObjectName::recovery_grant(1), &for_the_kit)
        .unwrap();
    std::fs::write(keys.join("1-recovery.sync-conflict-20270301-101500-ABCDEFG.json"), &for_the_kit).unwrap();

    for entry in &mut team.listed.devices {
        if entry.device.device_id == gone {
            entry.status = DeviceStatus::Inactive;
        }
    }
    sign_next(team.authority.app(), &mut team.listed);
    let authority = team.authority.app();
    authority.request_early_shred(workpack_id, &team.kit[2], &team.kit[0]).unwrap();
    team.bid_manager.app().sync().unwrap();
    let left = sealed_keys(&team, workpack_id);
    assert!(left.len() == 1 && left[0].contains(&away.to_string()), "{left:?}");

    // The PC that was away still learns of the deletion, and then takes its own key out.
    team.hse_lead.app().sync().unwrap();
    assert!(!team.hse_lead.app().holds_key(workpack_id, 1).unwrap());
    sync_each(&team);
    assert_eq!(sealed_keys(&team, workpack_id), Vec::<String>::new());
    let remembered = |pc: &common::Pc| pc.app().workpacks().unwrap().contains(&workpack_id);
    assert!(!team.pcs().into_iter().any(remembered), "and no PC looks after it any more");

    std::fs::write(keys.join("1-recovery.json"), for_the_kit).unwrap();
    authority.sync().unwrap();
    assert_eq!(sealed_keys(&team, workpack_id), Vec::<String>::new(), "a backup of the folder brought a key back");
}

/// The PC was away while the tender was deleted with two shares and the kit was changed, so it never sees the kit that
/// attested the deletion in force. A replaced Authority PC changes the kit without ever having read the deletion.
#[test]
fn fr_88_a_pc_that_missed_an_early_deletion_and_a_change_of_the_kit_still_deletes() {
    for replaced in [false, true] {
        let team = Team::enrolled();
        let workpack_id = open_tender(&team);
        team.authority.app().record_outcome_view(workpack_id, "withdrawn", "", 3650, 0).unwrap();
        team.sync_all();
        team.authority.app().request_early_shred(workpack_id, &team.kit[2], &team.kit[0]).unwrap();
        let [first, second] = [0, 1].map(|n: usize| team.kit[n].to_printable());
        let successor =
            Pc::new(team.root.path(), "successor", team.authority.key_id, Role::Authority, &team.workpack_dir, 5);
        successor.set_clock(ts("2027-02-01T12:00:00Z"));
        let authority = if replaced {
            let code = team.authority.app().fingerprint_code().unwrap();
            successor.app().replace_authority_pc_view(&team.directory, &code, &first, &second).unwrap();
            &successor
        } else {
            &team.authority
        };
        let sheets = authority.app().next_recovery_kit_view(&first, &second).unwrap().shares;
        authority.app().change_recovery_kit_view(&sheets[0], &sheets[1]).unwrap();
        let away = team.hse_lead.app();
        assert!(away.holds_key(workpack_id, 1).unwrap());
        if replaced {
            let signed = authority.app().sign_directory_view().unwrap().signed;
            away.enrol(&signed, &authority.app().fingerprint_code().unwrap(), RePin::Confirmed).unwrap();
        }
        away.sync().unwrap();
        assert!(!away.holds_key(workpack_id, 1).unwrap(), "the Authority's PC was replaced: {replaced}");
        let own = away.device_id().to_string();
        assert!(!sealed_keys(&team, workpack_id).iter().any(|name| name.contains(&own)));
    }
}

/// Another program can hold a file of the tender open. The PC deletes it at a later sync, as it does with a sealed key.
#[test]
fn fr_88_a_release_file_that_could_not_be_deleted_goes_with_a_later_sync() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    team.authority.app().record_outcome_view(workpack_id, "withdrawn", "", 3650, 0).unwrap();
    team.sync_all();
    let releases = team.hse_lead.data_dir.join("releases");
    // `remove_file` refuses a folder on every system, as it refuses a file in use on Windows.
    let in_use = releases.join(format!("{workpack_id}-round-1.docx"));
    std::fs::create_dir_all(&in_use).unwrap();
    team.authority.app().request_early_shred(workpack_id, &team.kit[2], &team.kit[0]).unwrap();
    team.bid_manager.app().sync().unwrap();
    team.finance_lead.app().sync().unwrap();
    let app = team.hse_lead.app();
    let report = app.sync().unwrap();
    assert!(report.failed.contains_key(&workpack_id) && report.raises_n_17(), "{report:?}");
    assert_eq!(sealed_keys(&team, workpack_id), Vec::<String>::new());
    assert!(!app.holds_key(workpack_id, 1).unwrap());
    assert!(app.workpacks().unwrap().contains(&workpack_id));
    std::fs::remove_dir(&in_use).unwrap();
    std::fs::write(&in_use, "the text of the bid").unwrap();
    assert_eq!(app.sync().unwrap().failed, BTreeMap::new());
    assert!(!in_use.exists());
    assert!(!app.workpacks().unwrap().contains(&workpack_id));
}

/// The two sheets that `authority` typed back, of a kit that it put in force with `sheets` of the one before.
fn change_the_kit(authority: &Pc, sheets: [&str; 2]) -> [String; 2] {
    let next = authority.app().next_recovery_kit_view(sheets[0], sheets[1]).unwrap().shares;
    authority.app().change_recovery_kit_view(&next[0], &next[1]).unwrap();
    [next[0].clone(), next[1].clone()]
}

/// The shared folder was out of reach during the change of the kit, so the deletion is the first thing that the new kit
/// attests for the other PCs.
#[test]
fn fr_88_a_deletion_with_a_kit_that_no_other_pc_knows_yet_deletes_on_every_pc() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    team.authority.app().record_outcome_view(workpack_id, "withdrawn", "", 3650, 0).unwrap();
    team.sync_all();
    let [first, second] = [0, 1].map(|n: usize| team.kit[n].to_printable());
    let away = team.root.path().join("away");
    std::fs::rename(&team.workpack_dir, &away).unwrap();
    let [first, second] = change_the_kit(&team.authority, [&first, &second]);
    std::fs::rename(&away, &team.workpack_dir).unwrap();
    team.authority.app().request_early_shred_view(workpack_id, &first, &second).unwrap();
    for pc in [&team.bid_manager, &team.hse_lead, &team.finance_lead] {
        pc.app().sync().unwrap();
        assert!(!pc.app().holds_key(workpack_id, 1).unwrap(), "{:?} still holds the tender", pc.role);
    }
}

/// A sync client can bring the deletion before the directory that names the new kit, and whoever can write to the folder
/// can hold the directory back. The PC decides again once it knows the kit, also when a take-over put another key in the
/// place of the one that opened the deletion.
#[test]
fn fr_88_a_pc_that_reads_the_deletion_before_the_new_kit_deletes_once_it_knows_the_kit() {
    for another_key in [false, true] {
        a_pc_reads_the_deletion_before_the_new_kit(another_key);
    }
}

fn a_pc_reads_the_deletion_before_the_new_kit(another_key: bool) {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    team.authority.app().record_outcome_view(workpack_id, "withdrawn", "", 3650, 0).unwrap();
    team.sync_all();
    let [first, second] = [0, 1].map(|n: usize| team.kit[n].to_printable());
    let [first, second] = change_the_kit(&team.authority, [&first, &second]);
    team.authority.app().request_early_shred_view(workpack_id, &first, &second).unwrap();
    let directories = team.workpack_dir.join(workpack_id.to_string()).join("directory");
    let held_back = team.root.path().join("held-back");
    std::fs::rename(&directories, &held_back).unwrap();
    let away = team.hse_lead.app();
    away.sync().unwrap();
    assert!(away.holds_key(workpack_id, 1).unwrap(), "it cannot tell the new kit from one of a stranger");
    if another_key {
        let store = team.hse_lead.store();
        store.delete(ContentKeyId { workpack_id, epoch: 1 }).unwrap();
        store.store(&ContentKey::first(workpack_id, &SeededEntropy::new(710)).unwrap()).unwrap();
    }

    for file in std::fs::read_dir(&held_back).unwrap().map(Result::unwrap) {
        std::fs::create_dir_all(&directories).unwrap();
        std::fs::copy(file.path(), directories.join(file.file_name())).unwrap();
    }
    away.sync().unwrap();
    assert!(!away.holds_key(workpack_id, 1).unwrap(), "another key took its place: {another_key}");
}

/// The new PC of the Authority never saw the deletion, not even its sealed event. The list that it was handed names it.
#[test]
fn adr_0091_a_second_change_of_the_kit_keeps_what_only_the_list_before_names() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    team.authority.app().record_outcome_view(workpack_id, "withdrawn", "", 3650, 0).unwrap();
    team.sync_all();
    let [first, second] = [0, 1].map(|n: usize| team.kit[n].to_printable());
    team.authority.app().request_early_shred_view(workpack_id, &first, &second).unwrap();
    let [first, second] = change_the_kit(&team.authority, [&first, &second]);
    let signed = team.authority.app().sign_directory_view().unwrap().signed;
    let code = team.authority.app().fingerprint_code().unwrap();

    let away = team.root.path().join("away");
    std::fs::rename(&team.workpack_dir, &away).unwrap();
    let successor =
        Pc::new(team.root.path(), "successor", team.authority.key_id, Role::Authority, &team.workpack_dir, 5);
    successor.set_clock(ts("2027-02-01T12:00:00Z"));
    successor.app().replace_authority_pc_view(&signed, &code, &first, &second).unwrap();
    change_the_kit(&successor, [&first, &second]);
    if team.workpack_dir.exists() {
        std::fs::remove_dir_all(&team.workpack_dir).unwrap();
    }
    std::fs::rename(&away, &team.workpack_dir).unwrap();

    let late = team.hse_lead.app();
    let signed = successor.app().sign_directory_view().unwrap().signed;
    late.enrol(&signed, &successor.app().fingerprint_code().unwrap(), RePin::Confirmed).unwrap();
    late.sync().unwrap();
    assert!(!late.holds_key(workpack_id, 1).unwrap());
}

/// A pull has opened the deletion and not yet stored it when the folder goes out of reach and the kit changes. A list that
/// is signed at that moment would miss the deletion for ever.
#[test]
fn adr_0091_a_change_of_the_kit_waits_for_a_pull_that_is_under_way() {
    a_change_of_the_kit_waits_for(1, |new_pc, workpack_id| new_pc.join_work_pack(workpack_id).unwrap_err());
}

/// The proposal of a take-over pulls twice, and the deletion comes in between.
#[test]
fn adr_0091_a_change_of_the_kit_waits_for_the_second_pull_of_a_proposal() {
    a_change_of_the_kit_waits_for(2, |new_pc, workpack_id| {
        let lost = new_pc.device_id();
        new_pc.take_over_proposal(workpack_id, lost, ts("2027-02-01T10:00:00Z"), lost).unwrap_err()
    });
}

fn a_change_of_the_kit_waits_for(pulls: usize, pull: impl Fn(&App, WorkpackId) -> AppError) {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    team.sync_all();
    let [first, second] = [0, 1].map(|n: usize| team.kit[n].to_printable());
    let code = team.authority.app().fingerprint_code().unwrap();
    let [before, closed, after] = ["before", "closed", "after"].map(|name| team.root.path().join(name));
    copy_dir(&team.workpack_dir, &before);
    team.authority.app().record_outcome_view(workpack_id, "withdrawn", "", 3650, 0).unwrap();
    team.sync_all();
    copy_dir(&team.workpack_dir, &closed);
    team.authority.app().request_early_shred_view(workpack_id, &first, &second).unwrap();

    swap(&team.workpack_dir, &after);
    swap(&before, &team.workpack_dir);
    let mut successor =
        Pc::new(team.root.path(), "successor", team.authority.key_id, Role::Authority, &team.workpack_dir, 5);
    successor.set_clock(ts("2027-02-01T12:00:00Z"));
    let new_pc = successor.app();
    new_pc.replace_authority_pc_view(&team.directory, &code, &first, &second).unwrap();
    new_pc.recover_keys(workpack_id, &team.directory, &code, &team.kit[0], &team.kit[1]).unwrap();
    swap(if pulls == 1 { &after } else { &closed }, &team.workpack_dir);
    successor.app = None;
    let clock = NextTime::at("2027-02-01T12:00:00Z");
    let new_pc = started_with(&successor, &clock);

    let next = new_pc.next_recovery_kit_view(&first, &second).unwrap().shares;
    let (window, folder, away) = (new_pc.clone(), team.workpack_dir.clone(), team.root.path().join("away"));
    let (tell, change) = mpsc::channel();
    let (hand_out, later) = mpsc::channel();
    let change_the_kit = move || {
        swap(&folder, &away);
        std::thread::spawn(move || tell.send(window.change_recovery_kit_view(&next[0], &next[1]).map(|_| ())));
        let at_once = change.recv_timeout(Duration::from_secs(3)).ok();
        swap(&away, &folder);
        hand_out.send((at_once, change)).unwrap();
    };
    if pulls == 1 {
        clock.then(change_the_kit);
    } else {
        let (later, folder, store) = (clock.clone(), team.workpack_dir.clone(), successor.store());
        // The first pull brings the close. A PC that holds it is in the second one.
        let is_closed = move || !store.events_of_type(workpack_id, "OutcomeRecorded").unwrap().is_empty();
        clock.then(move || {
            swap(&after, &folder);
            once(&later, is_closed, change_the_kit);
        });
    }
    let error = pull(&new_pc, workpack_id);
    assert!(!new_pc.holds_key(workpack_id, 1).unwrap(), "it read the deletion: {error:?}");
    let (at_once, change) = later.recv().unwrap();
    at_once.unwrap_or_else(|| change.recv().unwrap()).unwrap();

    let late = team.hse_lead.app();
    let signed = new_pc.sign_directory_view().unwrap().signed;
    late.enrol(&signed, &new_pc.fingerprint_code().unwrap(), RePin::Confirmed).unwrap();
    late.sync().unwrap();
    assert!(!late.holds_key(workpack_id, 1).unwrap());
}

/// Does it the first time that somebody asks for the time and `is_time`. One command asks several times.
fn once(clock: &Arc<NextTime>, is_time: impl Fn() -> bool + Send + 'static, does: impl FnOnce() + Send + 'static) {
    let again = Arc::clone(clock);
    clock.then(move || if is_time() { does() } else { once(&again, is_time, does) });
}

/// Puts a folder in the place of another one, which a sync can have made again.
fn swap(from: &std::path::Path, to: &std::path::Path) {
    if to.exists() {
        std::fs::remove_dir_all(to).unwrap();
    }
    std::fs::rename(from, to).unwrap();
}

/// The new PC of the Authority asks for the tender by its name, gets no key for it, and changes the kit with the folder out
/// of reach. All that it saw of the deletion is the sealed event.
#[test]
fn adr_0091_a_pc_that_could_not_join_a_deleted_tender_still_hands_its_deletion_on() {
    a_deletion_that_the_new_pc_cannot_open(|_, successor, workpack_id| {
        successor.app().join_work_pack(workpack_id).unwrap_err();
    });
}

/// The same, when that PC recovers the tender with the kit and the shared folder gives it only the key of the first epoch.
#[test]
fn adr_0091_a_pc_that_recovered_an_early_key_of_a_deleted_tender_still_hands_its_deletion_on() {
    a_deletion_that_the_new_pc_cannot_open(|team, successor, workpack_id| {
        let code = team.authority.app().fingerprint_code().unwrap();
        let (first, second) = (&team.kit[0], &team.kit[1]);
        let recovered = successor.app().recover_keys(workpack_id, &team.directory, &code, first, second).unwrap();
        assert_eq!(recovered.epochs, vec![1]);
    });
}

/// The disk was full at the moment at which that PC saw the deletion. The folder is out of reach since, so only that PC can
/// still put the deletion on the list, and a list without it must not be signed.
#[test]
fn adr_0091_no_kit_takes_over_before_the_store_noted_every_attested_event() {
    a_deletion_that_the_new_pc_cannot_open(|team, successor, workpack_id| {
        let store = raw(successor);
        let full = "CREATE TRIGGER full BEFORE INSERT ON attested_event BEGIN SELECT RAISE(ABORT, 'full'); END;";
        store.execute_batch(full).unwrap();
        successor.app().join_work_pack(workpack_id).unwrap_err();
        let away = team.root.path().join("away");
        swap(&team.workpack_dir, &away);
        let [first, second] = [0, 1].map(|n: usize| team.kit[n].to_printable());
        let next = successor.app().next_recovery_kit_view(&first, &second).unwrap().shares;
        successor.app().change_recovery_kit_view(&next[0], &next[1]).unwrap_err();
        store.execute_batch("DROP TRIGGER full;").unwrap();
        swap(&away, &team.workpack_dir);
    });
}

/// A connection to this PC's store that can make it fail.
fn raw(pc: &Pc) -> rusqlite::Connection {
    let key = pc.secrets.load(SecretName::StoreKey).unwrap().unwrap();
    let hex = key.iter().fold(String::new(), |mut hex, byte| {
        write!(hex, "{byte:02x}").unwrap();
        hex
    });
    let store = rusqlite::Connection::open(pc.data_dir.join("kotev.db")).unwrap();
    store.execute_batch(&format!("PRAGMA key = \"x'{hex}'\";")).unwrap();
    store
}

fn a_deletion_that_the_new_pc_cannot_open(meet: impl Fn(&Team, &Pc, WorkpackId)) {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let early_key = team.workpack_dir.join(workpack_id.to_string()).join(ObjectName::recovery_grant(1).as_str());
    let kept = std::fs::read(&early_key).unwrap();
    team.authority.app().rotate_key_view(workpack_id, &[]).unwrap();
    team.authority.app().record_outcome_view(workpack_id, "withdrawn", "", 3650, 0).unwrap();
    team.sync_all();
    let [first, second] = [0, 1].map(|n: usize| team.kit[n].to_printable());
    team.authority.app().request_early_shred_view(workpack_id, &first, &second).unwrap();
    let code = team.authority.app().fingerprint_code().unwrap();

    let away = team.root.path().join("away");
    swap(&team.workpack_dir, &away);
    let successor =
        Pc::new(team.root.path(), "successor", team.authority.key_id, Role::Authority, &team.workpack_dir, 5);
    successor.set_clock(ts("2027-02-01T12:00:00Z"));
    successor.app().replace_authority_pc_view(&team.directory, &code, &first, &second).unwrap();
    swap(&away, &team.workpack_dir);
    // A sync client can bring a deleted file back.
    std::fs::write(&early_key, kept).unwrap();
    meet(&team, &successor, workpack_id);
    swap(&team.workpack_dir, &away);
    change_the_kit(&successor, [&first, &second]);
    swap(&away, &team.workpack_dir);

    let late = team.hse_lead.app();
    let signed = successor.app().sign_directory_view().unwrap().signed;
    late.enrol(&signed, &successor.app().fingerprint_code().unwrap(), RePin::Confirmed).unwrap();
    late.sync().unwrap();
    assert!(!late.holds_key(workpack_id, 1).unwrap());
}

/// The PC knows of the deletion, and a sealed key of another PC is left. What keeps it from the keys is told, and a
/// folder that is out of reach is no failure of the deletion.
#[test]
fn fr_88_what_keeps_a_sealed_key_in_the_folder_is_reported() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    team.authority.app().record_outcome_view(workpack_id, "withdrawn", "", 3650, 0).unwrap();
    team.sync_all();
    let authority = team.authority.app();
    authority.request_early_shred(workpack_id, &team.kit[2], &team.kit[0]).unwrap();
    let report = authority.sync().unwrap();
    assert!(report.failed.is_empty() && !report.offline, "the other PCs still need theirs: {report:?}");

    let away = team.root.path().join("away");
    std::fs::rename(&team.workpack_dir, &away).unwrap();
    let report = authority.sync().unwrap();
    assert!(report.failed.is_empty() && report.offline, "{report:?}");
    std::fs::write(&team.workpack_dir, "no folder").unwrap();
    let report = authority.sync().unwrap();
    assert!(report.failed.contains_key(&workpack_id) && report.raises_n_17() && !report.offline, "{report:?}");
    std::fs::remove_file(&team.workpack_dir).unwrap();
    std::fs::rename(&away, &team.workpack_dir).unwrap();
    assert_eq!(authority.sync().unwrap().failed, BTreeMap::new());
}

/// One pass of the open window on each PC, twice, so what one PC writes reaches the others.
fn pass_each(team: &Team) {
    for pc in team.pcs().into_iter().chain(team.pcs()) {
        let hour = Duration::from_secs(3600);
        WindowTick::start(pc.app_arc(), hour, Routes::new(), Addresses::new()).unwrap().stop();
    }
}

fn close(team: &Team, workpack_id: WorkpackId) {
    team.authority.app().record_outcome_view(workpack_id, "withdrawn", "", 0, 0).unwrap();
    team.sync_all();
}

fn holds(team: &Team, workpack_id: WorkpackId) -> Vec<bool> {
    team.pcs().iter().map(|pc| pc.app().holds_key(workpack_id, 1).unwrap()).collect()
}

fn warnings(team: &Team, workpack_id: WorkpackId) -> Vec<kotev_desktop::alert_detail::AlertDetail> {
    let alerts = team.authority.app().operations_overview(workpack_id).unwrap().in_app_alerts;
    alerts.into_iter().filter(|alert| alert.code == "N-18").map(|alert| alert.detail).collect()
}

/// Nobody asks for anything here: the open windows warn, ask, confirm and delete.
#[test]
fn fr_23_the_window_warns_for_a_week_and_then_deletes_a_closed_tender_on_every_pc() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    close(&team, workpack_id);
    let retention = team.authority.app().operations_overview(workpack_id).unwrap().retention;
    assert_eq!((retention.days, retention.by_itself), (90, true));
    assert_eq!(retention.ends_at, Some(ts("2027-05-02T10:00:00Z")));

    team.set_clocks("2027-04-20T09:00:00Z");
    pass_each(&team);
    assert!(warnings(&team, workpack_id).is_empty(), "more than a week is left");
    team.set_clocks("2027-04-25T11:00:00Z");
    pass_each(&team);
    let warned = warnings(&team, workpack_id);
    assert_eq!(warned.len(), 1);
    assert!(
        matches!(
            &warned[0],
            kotev_desktop::alert_detail::AlertDetail::RetentionEnding { ends_on, auto_delete: true, .. }
                if *ends_on == kotev_testkit::fixtures::date("2027-05-02")
        ),
        "{warned:?}"
    );
    team.set_clocks("2027-05-02T09:59:00Z");
    pass_each(&team);
    assert_eq!(holds(&team, workpack_id), [true; 4], "the retention period runs for one more minute");

    team.set_clocks("2027-05-02T11:01:00Z");
    pass_each(&team);
    assert_eq!(holds(&team, workpack_id), [false; 4]);
    let gone = team.authority.app().authority_desk(workpack_id).map_err(|e| e.code);
    assert_eq!(gone.unwrap_err(), ErrorCode::Shredded);
}

/// The Authority's PC was off while the period ended. It deletes nothing before people there have
/// had the same week to save what they need.
#[test]
fn fr_23_a_pc_that_was_off_when_the_period_ended_warns_for_a_week_first() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    close(&team, workpack_id);
    team.set_clocks("2027-06-01T09:00:00Z");
    pass_each(&team);
    assert_eq!(warnings(&team, workpack_id).len(), 1);
    team.set_clocks("2027-06-08T08:59:00Z");
    pass_each(&team);
    assert_eq!(holds(&team, workpack_id), [true; 4]);
    team.set_clocks("2027-06-08T09:01:00Z");
    pass_each(&team);
    assert_eq!(holds(&team, workpack_id), [false; 4]);
}

/// ADR-0044: nobody can confirm the deletion of a tender that the Authority's own PC opened. The
/// app says so instead of asking, and two shares still delete it. This tender never had a
/// confirmed deadline, so it has no reminders, and it warns all the same.
#[test]
fn fr_23_a_tender_the_authoritys_pc_opened_says_that_only_two_shares_delete_it() {
    let team = Team::enrolled();
    let authority = team.authority.app();
    let workpack_id = authority.open_work_pack(tender(authority.device_id())).unwrap();
    team.sync_all();
    close(&team, workpack_id);
    team.set_clocks("2028-01-01T09:00:00Z");
    pass_each(&team);
    team.set_clocks("2028-01-09T09:00:00Z");
    pass_each(&team);
    assert!(!authority.operations_overview(workpack_id).unwrap().retention.by_itself);
    let warned = warnings(&team, workpack_id);
    assert_eq!(warned.len(), 1);
    assert!(
        matches!(&warned[0], kotev_desktop::alert_detail::AlertDetail::RetentionEnding { auto_delete: false, .. }),
        "{warned:?}"
    );
    let requests = team.authority.store().events_of_type(workpack_id, "TenderShredRequested").unwrap();
    assert!(requests.is_empty(), "no request that nobody can confirm");
    assert_eq!(holds(&team, workpack_id), [true; 4]);
    authority.request_early_shred(workpack_id, &team.kit[2], &team.kit[0]).unwrap();
    pass_each(&team);
    assert_eq!(holds(&team, workpack_id), [false; 4]);
}

/// Every PC syncs twice, without asserting that nothing was refused.
fn sync_each(team: &Team) {
    for pc in team.pcs().into_iter().chain(team.pcs()) {
        pc.app().sync().unwrap();
    }
}

/// A retry of the Authority's retention request writes no second request while one is
/// pending, so the set never holds two final requests, and two tombstone times, from one close.
#[test]
fn a_retried_retention_request_is_written_once() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let authority = team.authority.app();
    let close = OutcomeRecorded { because: None, outcome: Outcome::Withdrawn, retention_days: 0 };
    authority.execute(workpack_id, EventBody::OutcomeRecorded(close)).unwrap();
    authority.request_retention_shred(workpack_id).unwrap();
    authority.request_retention_shred(workpack_id).unwrap();
    let report = team.bid_manager.app().sync().unwrap();
    assert_eq!(report.pulled[&workpack_id].stored.len(), 2, "the close and one request: {report:?}");
}
