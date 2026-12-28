//! Ceremony views parse printed shares and refuse a typing error (UC-13).
#![allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

mod common;

use common::{Pc, Team, open_tender, sign_next};
use kotev_crypto::SigningKey;
use kotev_crypto::directory::{self, DeviceStatus, DirectoryEntry};
use kotev_crypto::enrolment::RePin;
use kotev_crypto::entropy::SeededEntropy;
use kotev_desktop::ErrorCode;
use kotev_desktop::licence::LicenceState;
use kotev_desktop::reminders::Addresses;
use kotev_domain::event::{EventBody, OutcomeRecorded};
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

#[test]
fn uc_13_the_authority_changes_the_recovery_kit_when_two_current_shares_attest_it() {
    let mut team = Team::enrolled();
    let wp = open_tender(&team);
    let first = team.kit[0].to_printable();
    let second = team.kit[1].to_printable();
    let changed = team.authority.app().change_recovery_kit_view(&first, &second).unwrap();
    assert_eq!(changed.shares.len(), 3);
    assert!(changed.grants_rewritten, "{changed:?}");
    assert!(team.authority.app().rewrite_recovery_grants_view().unwrap());
    team.sync_all();

    let signed = team.authority.app().sign_directory_view().unwrap().signed;
    let authority = directory::claimed_authority(&signed).unwrap();
    let verified = directory::verify(&signed, &authority, 0).unwrap();
    team.listed.recovery_public = verified.recovery_public();
    team.listed.recovery_change = verified.recovery_change();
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

    let recovered = successor
        .app()
        .recover_keys_view(wp, &old_directory, &old_code, &changed.shares[0], &changed.shares[2])
        .unwrap();
    assert!(recovered.epochs.starts_with(&[1]), "{recovered:?}");
    assert_eq!(recovered.refused_count, 0);
}

#[test]
fn uc_13_changing_the_recovery_kit_rewrites_the_grant_of_a_rotated_epoch() {
    let mut team = Team::enrolled();
    let wp = open_tender(&team);
    team.authority.app().rotate_key_view(wp, &[]).unwrap();
    let first = team.kit[0].to_printable();
    let second = team.kit[1].to_printable();
    let changed = team.authority.app().change_recovery_kit_view(&first, &second).unwrap();
    assert!(changed.grants_rewritten, "{changed:?}");
    team.sync_all();

    let signed = team.authority.app().sign_directory_view().unwrap().signed;
    let authority = directory::claimed_authority(&signed).unwrap();
    let verified = directory::verify(&signed, &authority, 0).unwrap();
    team.listed.recovery_public = verified.recovery_public();
    team.listed.recovery_change = verified.recovery_change();
    team.listed.serial = verified.serial();
    team.directory = signed;
    for pc in [&team.bid_manager, &team.hse_lead, &team.finance_lead] {
        pc.app().enrol(&team.directory, &team.authority.app().fingerprint_code().unwrap(), RePin::Refuse).unwrap();
    }

    let old_directory = team.directory.clone();
    let old_code = team.authority.app().fingerprint_code().unwrap();
    let successor = successor_after_loss(&mut team);
    let recovered = successor
        .app()
        .recover_keys_view(wp, &old_directory, &old_code, &changed.shares[0], &changed.shares[2])
        .unwrap();
    assert!(recovered.epochs.contains(&1) && recovered.epochs.contains(&2), "{recovered:?}");
    assert_eq!(recovered.refused_count, 0);
}

#[test]
fn uc_13_a_department_lead_cannot_change_the_recovery_kit() {
    let team = Team::enrolled();
    let first = team.kit[0].to_printable();
    let second = team.kit[1].to_printable();
    let error = team.hse_lead.app().change_recovery_kit_view(&first, &second).unwrap_err();
    assert_eq!(error.code, ErrorCode::NotAllowed);
}

#[test]
fn uc_13_change_recovery_kit_view_refuses_a_mistyped_share() {
    let team = Team::enrolled();
    let error = team.authority.app().change_recovery_kit_view("short", "also-short").unwrap_err();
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
    let error = team.authority.app().destroy_local_data_view("no").unwrap_err();
    assert_eq!(error.code, ErrorCode::Invalid);
    assert!(store.is_file());
    assert!(team.authority.app().destroy_local_data_view("DESTROY").unwrap());
    assert!(!store.is_file());
    for file in ["local.json", "key-ring.json", "key-ring.accepted", "revoked-keys.json", "notification-routes.json"] {
        assert!(!team.authority.data_dir.join(file).is_file(), "{file} must be gone after destroy");
    }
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
fn uc_13_a_replacement_authority_pc_needs_its_own_extended_licence_to_list_a_sixth_key() {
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
    let refused = successor.app().replace_authority_pc_view(&directory, &old_code, &first, &second);
    assert!(refused.is_err(), "a replacement PC with no Extended licence must not sign a sixth active key");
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
    successor.app().replace_authority_pc_view(&directory, &old_code, &first, &second).unwrap();
    let listed = successor.app().directory_view().unwrap();
    let successor_id = successor.app().device_id().to_string();
    assert!(listed.devices.iter().any(|row| row.device_id == successor_id && row.status == "active"));
    assert_eq!(listed.devices.iter().filter(|row| row.status == "active").count(), 6);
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
