#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::collections::BTreeSet;

use common::{Pc, Team, copy_dir, open_tender, replace_the_authority, sign_next, tender, tender_id};
use kotev_app::ports::{ObjectName, Transport as _};
use kotev_app::{AppError, TakeOverProposal};
use kotev_crypto::DeviceIdentity;
use kotev_crypto::directory::{DeviceStatus, DirectoryEntry};
use kotev_crypto::enrolment::RePin;
use kotev_crypto::entropy::SeededEntropy;
use kotev_desktop::app::{ALREADY_THE_SEQUENCER, REANCHOR_INSTEAD, keep_code, keep_from_code};
use kotev_desktop::{CommandError, ErrorCode};
use kotev_domain::event::{
    CriticalFlagSet, DeadlineChanged, DocumentAdded, EventBody, KeyEpochRotated, OutcomeRecorded, SectionSeed,
    TenderCreated,
};
use kotev_domain::ids::{DeviceId, DocId, EventId, WorkpackId};
use kotev_domain::org::{Department, Role};
use kotev_domain::tender::{DocKind, Outcome, PageNo, ReadabilityReport, Tender, TenderStatus};
use kotev_domain::time::{Deadline, UtcMillis};
use kotev_sync::FolderTransport;
use kotev_testkit::fixtures::{id, sha, text, ts, tz};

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
        Role::DepartmentLead => pc.app().my_section(tender_id(), None).unwrap().tender,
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

fn proposal(
    team: &Team,
    successor: &Pc,
    lost_at: UtcMillis,
) -> (Option<EventId>, BTreeSet<DeviceId>, BTreeSet<DeviceId>) {
    let lost = team.authority.app().device_id();
    let TakeOverProposal { keep, removed, review } =
        team.bid_manager.app().take_over_proposal(tender_id(), lost, lost_at, successor.app().device_id()).unwrap();
    let read_aloud = keep_code(keep.known().expect("the bid manager's PC held the tender before the loss"));
    (keep_from_code(&read_aloud).unwrap(), removed, review)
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
    let (keep, removed, review) = proposal(&team, &successor, lost_at);
    assert_eq!(keep, Some(flagged), "the stolen PC's last event before the loss");
    assert_eq!(review, BTreeSet::from([puppet.device_id()]), "the puppet the thief listed after the loss");
    let removed: BTreeSet<DeviceId> = removed.union(&review).copied().collect();
    let of_another_tender = keep_from_code(&keep_code(Some(EventId::from_bytes([5; 32])))).unwrap();
    let refused =
        successor.app().take_over(workpack_id, of_another_tender, removed.clone(), &team.kit[0], &team.kit[2]);
    assert!(refused.is_err(), "a code typed for an event this tender does not hold is refused");
    let take_over = successor.app().take_over(workpack_id, keep, removed.clone(), &team.kit[0], &team.kit[2]).unwrap();
    let pulled = team.bid_manager.app().sync().unwrap();
    assert!(pulled.pulled[&workpack_id].stored.contains(&take_over), "the take-over is uploaded at once");
    let pcs = [&successor, &team.bid_manager, &team.hse_lead, &team.finance_lead];
    sync_each(&pcs);
    for pc in pcs {
        assert_eq!(tender_on(pc), before, "{:?}: the tender as it was before the theft", pc.role);
    }

    assert_eq!(
        successor.app().take_over(workpack_id, keep, removed, &team.kit[0], &team.kit[2]),
        Err(ALREADY_THE_SEQUENCER.into()),
        "a second take-over would cut back the new PC's own acts"
    );
    successor.app().execute(workpack_id, critical(false)).unwrap();
    sync_each(&pcs);
    for pc in pcs {
        assert!(!tender_on(pc).critical, "{:?}: the new PC acts as the sequencer", pc.role);
    }
}

/// A person changes the kit once a take-over used its sheets, here twice. A PC that joins the team afterwards never held the kit
/// before, and still sees the tender that the others see.
#[test]
fn uc_13_a_pc_that_joins_after_a_take_over_and_a_change_of_the_kit_sees_the_same_tender() {
    let mut team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let (_, lost_at) = last_event_before_the_loss(&team, workpack_id);
    let before = tender_on(&team.bid_manager);
    let old_directory = team.directory.clone();
    team.authority.app().execute(workpack_id, deadline_a_week_earlier()).unwrap();
    team.authority.app().sync().unwrap();
    let successor = replace_the_authority(&mut team, &old_directory);
    let (keep, removed, _) = proposal(&team, &successor, lost_at);
    successor.app().take_over(workpack_id, keep, removed, &team.kit[0], &team.kit[2]).unwrap();
    let pcs = [&successor, &team.bid_manager, &team.hse_lead, &team.finance_lead];
    sync_each(&pcs);

    let mut sheets = [0, 1].map(|n: usize| team.kit[n].to_printable());
    for _ in 0..2 {
        let next = successor.app().next_recovery_kit_view(&sheets[0], &sheets[1]).unwrap().shares;
        successor.app().change_recovery_kit_view(&next[0], &next[2]).unwrap();
        sheets = [next[0].clone().into(), next[2].clone().into()];
    }
    sync_each(&pcs);

    let newcomer = Pc::new(team.root.path(), "newcomer", id(9), Role::BidManager, &team.workpack_dir, 9);
    newcomer.set_clock(ts("2027-02-01T11:00:00Z"));
    let this_pc = newcomer.app().this_pc().unwrap();
    let key = newcomer.key_id.to_string();
    successor
        .app()
        .add_directory_device_view(&this_pc.public_keys, Some(&key), None, "bid_manager", &this_pc.fingerprint_code)
        .unwrap();
    let signed = successor.app().sign_directory_view().unwrap().signed;
    newcomer.app().enrol(&signed, &successor.app().fingerprint_code().unwrap(), RePin::Refuse).unwrap();
    sync_each(&[&successor, &newcomer]);
    for pc in [&successor, &team.bid_manager, &newcomer] {
        assert_eq!(tender_on(pc), before, "{:?}: the tender as it was before the theft", pc.role);
    }
}

#[test]
fn uc_13_an_authority_pc_that_still_works_hands_over_to_the_pc_that_signed_the_new_directory() {
    let mut team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let _ = last_event_before_the_loss(&team, workpack_id);
    let before = tender_on(&team.bid_manager);

    let old_directory = team.directory.clone();
    let successor = replace_the_authority(&mut team, &old_directory);
    let signed = sign_next(successor.app(), &mut team.listed);
    let code = successor.app().fingerprint_code().unwrap();
    let old = team.authority.app();
    let own_code = old.fingerprint_code().unwrap();
    let code_of = |refused: Result<_, CommandError>| refused.map(|_| ()).map_err(|error| error.code);
    assert_eq!(
        code_of(old.hand_over_view(workpack_id, &signed, &own_code)),
        Err(ErrorCode::CodeMismatch),
        "a file that another PC signed"
    );
    assert_eq!(
        code_of(old.hand_over_view(workpack_id, &old_directory, &own_code)),
        Err(ErrorCode::DirectoryRefused),
        "this PC's own directory names no other PC"
    );
    assert_eq!(code_of(old.hand_over_view(workpack_id, b"{}", &code)), Err(ErrorCode::DirectoryRefused));
    assert_eq!(
        code_of(team.bid_manager.app().hand_over_view(workpack_id, &signed, &code)),
        Err(ErrorCode::NotAllowed),
        "only an Authority hands over"
    );

    old.hand_over_view(workpack_id, &signed, &code).unwrap();
    let everyone = [&team.authority, &successor, &team.bid_manager, &team.hse_lead, &team.finance_lead];
    sync_each(&everyone);
    for pc in everyone {
        assert_eq!(tender_on(pc), before, "{:?}: a hand-over loses nothing", pc.role);
    }

    // The old PC keeps its own directory, so it does not follow the new Authority. It is retired next.
    successor.app().execute(workpack_id, critical(false)).unwrap();
    successor.app().rotate_key(workpack_id, BTreeSet::from([old.device_id()])).unwrap();
    let team_pcs = [&successor, &team.bid_manager, &team.hse_lead, &team.finance_lead];
    sync_each(&team_pcs);
    for pc in team_pcs {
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

    let (keep, removed, review) = proposal(&team, &successor, lost_at);
    assert_eq!((keep, &removed, review.len()), (Some(flagged), &BTreeSet::from([thief.device_id()]), 0));
    successor.app().take_over(workpack_id, keep, removed, &team.kit[1], &team.kit[2]).unwrap();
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

fn annex(n: u8) -> (DocId, EventBody) {
    let doc_id: DocId = id(7_200_000 + u64::from(n));
    let body = EventBody::DocumentAdded(DocumentAdded {
        doc_id,
        file_name: text("Annex.pdf"),
        sha256: sha(90 + n),
        pages: Some(4),
        kind: DocKind::Annex,
        readability: ReadabilityReport::default(),
    });
    (doc_id, body)
}

fn counts_on(pc: &Pc, doc_id: DocId) -> bool {
    pc.app().open_source(doc_id, PageNo::new(1).unwrap()) != Err(CommandError::new(ErrorCode::NotFound))
}

#[test]
fn p1_one_take_over_through_the_app_naming_a_puppet_member_and_a_puppet_authority_cuts_all_three_on_every_pc() {
    let mut team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let (flagged, lost_at) = last_event_before_the_loss(&team, workpack_id);
    let before = tender_on(&team.bid_manager);

    let member = Pc::new(team.root.path(), "puppet-member", id(9), Role::DepartmentLead, &team.workpack_dir, 6);
    let mut copy =
        Pc::new(team.root.path(), "puppet-authority", team.authority.key_id, Role::Authority, &team.workpack_dir, 7);
    for (pc, status) in [(&member, DeviceStatus::Active), (&copy, DeviceStatus::Inactive)] {
        team.listed.devices.push(DirectoryEntry {
            device: pc.app().device_public().unwrap(),
            key_id: pc.key_id,
            role: pc.role,
            status,
        });
    }
    let thief = team.authority.app();
    let thiefs_directory = sign_next(thief, &mut team.listed);
    let folder = FolderTransport::new(team.workpack_dir.clone()).unwrap();
    folder.put(workpack_id, &ObjectName::directory(team.listed.serial), &thiefs_directory).unwrap();
    member.app().enrol(&thiefs_directory, &thief.fingerprint_code().unwrap(), RePin::Refuse).unwrap();
    thief.execute(workpack_id, deadline_a_week_earlier()).unwrap();
    thief.hand_over(workpack_id, copy.app().device_id()).unwrap();
    thief.sync().unwrap();
    copy.become_a_copy_of(&mut team.authority);
    for pc in [&member, &copy] {
        pc.set_clock(ts("2027-02-01T10:40:00Z"));
        pc.app().sync().unwrap();
    }
    let (early, add_early) = annex(1);
    member.app().execute(workpack_id, add_early).unwrap();
    copy.app().execute(workpack_id, critical(false)).unwrap();
    for pc in [&member, &copy] {
        pc.app().sync().unwrap();
    }
    for pc in [&team.bid_manager, &team.hse_lead, &team.finance_lead] {
        pc.app().sync().unwrap();
        assert!(counts_on(pc, early), "{:?}: the puppet member's document counts until the take-over", pc.role);
        assert!(!tender_on(pc).critical, "{:?}: the puppet Authority's change counts until the take-over", pc.role);
    }

    let successor = replace_the_authority(&mut team, &thiefs_directory);
    let lost = team.authority.app().device_id();
    let (keep, removed, review) = proposal(&team, &successor, lost_at);
    assert_eq!(keep, Some(flagged), "the stolen PC's last event before the loss");
    assert_eq!(removed, BTreeSet::from([lost]), "the stolen PC");
    let puppets = BTreeSet::from([member.app().device_id(), copy.app().device_id()]);
    assert_eq!(review, puppets, "both puppets, for the person to review");
    let removed = removed.union(&review).copied().collect();
    successor.app().take_over(workpack_id, keep, removed, &team.kit[0], &team.kit[2]).unwrap();

    let (late, add_late) = annex(2);
    member.app().execute(workpack_id, add_late).unwrap();
    let two_weeks_earlier = Deadline { at: ts("2027-02-24T15:00:00Z"), tz: tz("Africa/Lagos") };
    let moved = DeadlineChanged { change_id: id(801), deadline: two_weeks_earlier, source_doc_id: None };
    copy.app().execute(workpack_id, EventBody::DeadlineChanged(moved)).unwrap();
    for pc in [&member, &copy] {
        pc.app().sync().unwrap();
    }
    let pcs = [&successor, &team.bid_manager, &team.hse_lead, &team.finance_lead];
    sync_each(&pcs);
    for pc in pcs {
        assert_eq!(tender_on(pc), before, "{:?}: the tender as it was before the theft", pc.role);
        assert!(!counts_on(pc, early) && !counts_on(pc, late), "{:?}: the puppet member's documents count", pc.role);
    }
}

#[test]
fn k1_after_a_take_over_cut_the_thiefs_rotation_a_rotation_through_the_app_gives_a_key_the_stolen_pc_cannot_open() {
    let mut team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let (flagged, lost_at) = last_event_before_the_loss(&team, workpack_id);
    let thief = team.authority.app();
    thief.rotate_key(workpack_id, BTreeSet::new()).unwrap();
    for pc in [&team.bid_manager, &team.hse_lead, &team.finance_lead] {
        pc.app().sync().unwrap();
        assert!(pc.app().holds_key(workpack_id, 2).unwrap(), "{:?} holds the thief's epoch-2 key", pc.role);
    }

    let old_directory = team.directory.clone();
    let successor = replace_the_authority(&mut team, &old_directory);
    let lost = team.authority.app().device_id();
    let (keep, removed, _) = proposal(&team, &successor, lost_at);
    assert_eq!(keep, Some(flagged), "the stolen PC's last event before the loss");
    successor.app().take_over(workpack_id, keep, removed, &team.kit[0], &team.kit[2]).unwrap();
    let pcs = [&successor, &team.bid_manager, &team.hse_lead, &team.finance_lead];
    sync_each(&pcs);
    assert_eq!(tender_on(&team.bid_manager).key_epoch, 1, "the take-over cuts the thief's rotation");

    let rotation = successor.app().rotate_key(workpack_id, BTreeSet::from([lost])).unwrap();
    let pulled = team.bid_manager.app().sync().unwrap();
    assert!(pulled.pulled[&workpack_id].stored.contains(&rotation), "the rotation is uploaded at once");
    sync_each(&pcs);
    let (written_after, add) = annex(3);
    team.bid_manager.app().execute(workpack_id, add).unwrap();
    sync_each(&pcs);
    team.authority.app().sync().unwrap();
    for pc in pcs {
        assert_eq!(tender_on(pc).key_epoch, 3, "{:?}: the new key skips the thief's epoch 2", pc.role);
        assert!(pc.app().holds_key(workpack_id, 3).unwrap(), "{:?} holds the new key", pc.role);
        assert!(counts_on(pc, written_after), "{:?}: the document written under the new key counts", pc.role);
    }
    assert!(!team.authority.app().holds_key(workpack_id, 3).unwrap(), "the stolen PC holds the new key");
    assert!(!counts_on(&team.authority, written_after), "the stolen PC opened a document written under the new key");
}

#[test]
fn uc_16_a_rotation_through_the_app_pulls_first_so_the_removed_pc_keeps_what_it_wrote_before() {
    let mut team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let lost = team.hse_lead.app().device_id();
    let (before, add_before) = annex(4);
    team.hse_lead.app().execute(workpack_id, add_before).unwrap();
    team.hse_lead.app().sync().unwrap();
    for entry in &mut team.listed.devices {
        if entry.device.device_id == lost {
            entry.status = DeviceStatus::Inactive;
        }
    }
    sign_next(team.authority.app(), &mut team.listed);
    team.authority.app().rotate_key(workpack_id, BTreeSet::from([lost])).unwrap();
    let (after, add_after) = annex(5);
    team.hse_lead.app().execute(workpack_id, add_after).unwrap();
    team.hse_lead.app().sync().unwrap();
    let pcs = [&team.authority, &team.bid_manager, &team.finance_lead];
    sync_each(&pcs);
    for pc in pcs {
        assert!(counts_on(pc, before), "{:?}: the lost PC's document from before the rotation counts", pc.role);
        assert!(!counts_on(pc, after), "{:?}: the lost PC's document from after the rotation counts", pc.role);
    }
}

#[test]
fn a_tender_the_new_authority_pc_opened_before_this_pc_re_pinned_appears_once_it_does() {
    let mut team = Team::enrolled();
    open_tender(&team);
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
    let created = TenderCreated {
        title: text("Water Treatment Works"),
        sections: vec![
            SectionSeed { section_id: id(40), department: Department::Hse, owner_key_id: id(3) },
            SectionSeed { section_id: id(41), department: Department::Finance, owner_key_id: id(4) },
        ],
        ..tender(successor.app().device_id())
    };
    let workpack_id = successor.app().open_work_pack(created).unwrap();
    successor.app().sync().unwrap();

    let hse = team.hse_lead.app();
    hse.sync().unwrap();
    assert!(!hse.workpacks().unwrap().contains(&workpack_id), "control: nothing checks under the old key");
    hse.enrol(&signed, &code, RePin::Confirmed).unwrap();
    hse.sync().unwrap();
    assert!(hse.workpacks().unwrap().contains(&workpack_id), "the tender appears once this PC re-pins");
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

fn withdraw(pc: &Pc, workpack_id: WorkpackId) -> EventId {
    let close = OutcomeRecorded { because: None, outcome: Outcome::Withdrawn, retention_days: 0 };
    pc.app().execute(workpack_id, EventBody::OutcomeRecorded(close)).unwrap()
}

#[test]
fn b1_a_withdrawal_the_thief_back_dated_to_before_the_loss_is_not_kept_and_stands_on_no_pc() {
    let mut team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let (flagged, lost_at) = last_event_before_the_loss(&team, workpack_id);
    let before = tender_on(&team.bid_manager);
    let back_dated = ts("2027-02-01T10:15:00Z");
    assert!(back_dated < lost_at);
    team.authority.set_clock(back_dated);
    let withdrawn = withdraw(&team.authority, workpack_id);
    team.authority.app().sync().unwrap();
    for pc in [&team.hse_lead, &team.finance_lead] {
        pc.app().sync().unwrap();
        assert_eq!(tender_on(pc).status, TenderStatus::Closed, "{:?}: control, the withdrawal counts", pc.role);
    }

    let old_directory = team.directory.clone();
    let successor = replace_the_authority(&mut team, &old_directory);
    let lost = team.authority.app().device_id();
    let on_the_new_pc = successor.app().take_over_proposal(workpack_id, lost, lost_at, successor.app().device_id());
    assert_eq!(
        on_the_new_pc.map_err(CommandError::from),
        Err(CommandError::new(ErrorCode::NotSyncedBeforeTheLoss)),
        "the new PC first held the thief's withdrawal after the loss"
    );
    let (keep, removed, review) = proposal(&team, &successor, lost_at);
    let raised = team.bid_manager.app().sync().unwrap().earlier_pulls;
    assert!(raised.iter().any(|(_, pulled)| pulled.stored.contains(&withdrawn)), "the proposal's pull is raised");
    let removed: BTreeSet<DeviceId> = removed.union(&review).copied().collect();
    successor.app().take_over(workpack_id, keep, removed, &team.kit[0], &team.kit[2]).unwrap();
    let pcs = [&successor, &team.bid_manager, &team.hse_lead, &team.finance_lead];
    sync_each(&pcs);
    for pc in pcs {
        assert_eq!(tender_on(pc), before, "{:?}: the thief's back-dated withdrawal stands", pc.role);
    }
    assert_eq!(keep, Some(flagged), "the stolen PC's last event before the loss, not the thief's");
}

#[test]
fn b3_a_retention_request_the_thief_back_dated_is_not_kept_and_91_days_later_no_sync_purges_the_tender() {
    let mut team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let (_, lost_at) = last_event_before_the_loss(&team, workpack_id);
    let (back_dated_close, back_dated_request) = (ts("2027-02-01T10:15:00Z"), ts("2027-02-01T10:16:00Z"));
    assert!(back_dated_request < lost_at);
    team.authority.set_clock(back_dated_close);
    withdraw(&team.authority, workpack_id);
    team.authority.set_clock(back_dated_request);
    team.authority.app().request_retention_shred(workpack_id).unwrap();
    for pc in [&team.bid_manager, &team.hse_lead, &team.finance_lead] {
        pc.app().sync().unwrap();
    }

    let old_directory = team.directory.clone();
    let successor = replace_the_authority(&mut team, &old_directory);
    let (keep, removed, review) = proposal(&team, &successor, lost_at);
    let removed: BTreeSet<DeviceId> = removed.union(&review).copied().collect();
    successor.app().take_over(workpack_id, keep, removed, &team.kit[0], &team.kit[2]).unwrap();
    let pcs = [&successor, &team.bid_manager, &team.hse_lead, &team.finance_lead];
    sync_each(&pcs);

    let ninety_one_days_after_the_team_held_the_close = ts("2027-05-03T10:30:00Z");
    for pc in pcs {
        pc.set_clock(ninety_one_days_after_the_team_held_the_close);
    }
    let creator = &team.bid_manager;
    creator.app().sync().unwrap();
    sync_each(&pcs);
    for pc in pcs {
        assert!(pc.app().holds_key(workpack_id, 1).unwrap(), "{:?} purged the tender with no share used", pc.role);
        assert_ne!(tender_on(pc).status, TenderStatus::Closed, "{:?}: the thief's withdrawal stands", pc.role);
    }
}

#[test]
fn p2_an_honest_pc_that_first_wrote_after_the_loss_is_never_proposed_for_removal_at_most_listed_for_review() {
    let mut team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let (_, lost_at) = last_event_before_the_loss(&team, workpack_id);
    let new_lead = Pc::new(team.root.path(), "new-lead", id(9), Role::DepartmentLead, &team.workpack_dir, 6);
    team.listed.devices.push(DirectoryEntry {
        device: new_lead.app().device_public().unwrap(),
        key_id: new_lead.key_id,
        role: new_lead.role,
        status: DeviceStatus::Active,
    });
    let (shortly_before_the_loss, after_the_loss) = (ts("2027-02-01T10:15:00Z"), ts("2027-02-01T10:30:00Z"));
    assert!(shortly_before_the_loss < lost_at && lost_at < after_the_loss);
    team.authority.set_clock(shortly_before_the_loss);
    let listing = sign_next(team.authority.app(), &mut team.listed);
    team.authority.app().sync().unwrap();
    new_lead.app().enrol(&listing, &team.authority.app().fingerprint_code().unwrap(), RePin::Refuse).unwrap();

    new_lead.set_clock(after_the_loss);
    let (finance_doc, add) = annex(6);
    team.finance_lead.app().execute(workpack_id, add).unwrap();
    team.finance_lead.app().sync().unwrap();
    new_lead.app().sync().unwrap();
    let (new_lead_doc, add) = annex(7);
    new_lead.app().execute(workpack_id, add).unwrap();
    new_lead.app().sync().unwrap();
    team.bid_manager.app().sync().unwrap();

    let successor = replace_the_authority(&mut team, &listing);
    let folder = FolderTransport::new(team.workpack_dir.clone()).unwrap();
    let signed = folder.get(workpack_id, &ObjectName::directory(team.listed.serial)).unwrap();
    new_lead.app().enrol(&signed, &successor.app().fingerprint_code().unwrap(), RePin::Confirmed).unwrap();
    let lost = team.authority.app().device_id();
    let (keep, removed, review) = proposal(&team, &successor, lost_at);
    successor.app().take_over(workpack_id, keep, removed.clone(), &team.kit[0], &team.kit[2]).unwrap();
    let pcs = [&successor, &team.bid_manager, &team.hse_lead, &team.finance_lead];
    sync_each(&[&successor, &team.bid_manager, &team.hse_lead, &team.finance_lead, &new_lead]);
    for pc in pcs {
        assert!(counts_on(pc, finance_doc), "{:?}: the finance lead's document is gone", pc.role);
        assert!(counts_on(pc, new_lead_doc), "{:?}: the new lead's document is gone", pc.role);
    }
    assert_eq!(removed, BTreeSet::from([lost]), "only the stolen PC is proposed for removal");
    assert_eq!(review, BTreeSet::from([new_lead.app().device_id()]), "the PC first seen after the loss");
    for (pc, n) in [(&team.finance_lead, 8), (&new_lead, 9)] {
        pc.app().execute(workpack_id, annex(n).1).unwrap();
    }
}
