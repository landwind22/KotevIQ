//! An organisation's first day: one PC with nothing on it becomes the Authority's, lists a second
//! person, and the two share a tender through a folder. Every step is one the window offers.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::path::{Path, PathBuf};

use common::Pc;
use kotev_desktop::{App, ErrorCode};
use kotev_domain::org::Role;
use kotev_testkit::fixtures::id;
use tempfile::TempDir;

/// A PC as an installer leaves it: its Work Pack folder is a private one in its own data folder.
fn fresh_pc(root: &TempDir, name: &str, n: u64) -> Pc {
    let private = root.path().join(name).join("workpacks");
    std::fs::create_dir_all(&private).unwrap();
    Pc::new(root.path(), name, id(n), Role::Authority, &private, n)
}

fn shared_folder(root: &TempDir) -> PathBuf {
    let shared = root.path().join("Bids share");
    std::fs::create_dir(&shared).unwrap();
    shared
}

fn start_organisation(app: &App, person: &str) -> Vec<String> {
    let kit = app.first_recovery_kit_view().unwrap().shares;
    app.start_organisation_view(person, &kit[0], &kit[2]).unwrap();
    kit
}

fn add_person(authority: &App, pc: &App, person: &str, role: &str) {
    let shown = pc.this_pc().unwrap();
    authority.add_directory_device_view(&shown.public_keys, None, Some(person), role, &shown.fingerprint_code).unwrap();
    let signed = authority.sign_directory_view().unwrap().signed;
    pc.pin_authority(&signed, &authority.fingerprint_code().unwrap()).unwrap();
}

fn use_folder(app: &App, dir: &Path) {
    let place = app.use_work_pack_folder(dir).unwrap();
    assert_eq!(
        (place.kind, place.folder_name.as_deref(), place.reachable),
        ("shared_folder", Some("Bids share"), true)
    );
}

#[test]
fn uc_13_a_pc_with_nothing_on_it_becomes_the_authoritys_and_shares_a_tender_with_a_second_person() {
    let root = tempfile::tempdir().unwrap();
    let (first, second) = (fresh_pc(&root, "first", 1), fresh_pc(&root, "second", 2));
    let (authority, bid_manager) = (first.app(), second.app());

    start_organisation(authority, "Ngozi Eze");
    let session = authority.session().unwrap();
    assert_eq!((session.role, session.person.as_str()), (Role::Authority, "Ngozi Eze"));
    assert_eq!(session.current_tender_id, None);

    // The tender and the alert address are written before the PC is pointed at the shared folder,
    // and both move with it.
    authority.save_notification_settings_view(Some("ngozi@example.com"), None, None, "Africa/Lagos", false).unwrap();
    let tender = authority.create_workpack_view("Coastal pipeline", None, None, None, &[]).unwrap().tender_id;
    assert!(!authority.sync_workpack_view().unwrap().offline);

    add_person(authority, bid_manager, "Ibrahim Sule", "bid_manager");
    let shared = shared_folder(&root);
    use_folder(authority, &shared);
    use_folder(bid_manager, &shared);
    for app in [authority, bid_manager, authority, bid_manager] {
        let round = app.sync_workpack_view().unwrap();
        assert!(!round.offline && round.failed_workpacks == 0, "{round:?}");
    }

    let session = bid_manager.session().unwrap();
    assert_eq!((session.role, session.person.as_str()), (Role::BidManager, "Ibrahim Sule"));
    assert_eq!(session.current_tender_id, Some(tender), "the second person sees the tender by itself");
    let loose = |dir: &Path| {
        let mut names: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name.starts_with("alert-address-"))
            .collect();
        names.sort();
        names
    };
    assert_eq!(loose(&shared), loose(&first.workpack_dir));
    assert_eq!(loose(&shared).len(), 1, "the Authority's own alert address");
    let listed: Vec<_> = authority.directory_view().unwrap().devices.into_iter().map(|row| row.person).collect();
    assert!(listed.contains(&Some("Ibrahim Sule".to_owned())), "{listed:?}");
}

#[test]
fn uc_13_an_organisation_starts_only_when_two_shares_of_this_pcs_own_kit_are_typed_back() {
    let root = tempfile::tempdir().unwrap();
    let pc = fresh_pc(&root, "first", 1);
    let app = pc.app();
    let refused = |person: &str, first: &str, second: &str| {
        let code = app.start_organisation_view(person, first, second).unwrap_err().code;
        assert_eq!(app.session().unwrap_err().code, ErrorCode::NotEnrolled, "nothing was pinned");
        code
    };

    let forgotten = fresh_pc(&root, "other", 2).app().first_recovery_kit_view().unwrap().shares;
    assert_eq!(refused("Ngozi Eze", &forgotten[0], &forgotten[1]), ErrorCode::NotFound, "no kit was made here");
    let replaced = app.first_recovery_kit_view().unwrap().shares;
    let kit = app.first_recovery_kit_view().unwrap().shares;
    assert_eq!(refused("Ngozi Eze", &replaced[0], &replaced[1]), ErrorCode::CodeMismatch, "an earlier kit");
    assert_eq!(refused("Ngozi Eze", &kit[0], &replaced[1]), ErrorCode::CodeMismatch, "shares of two kits");
    assert_eq!(refused("Ngozi Eze", &kit[1], &kit[1]), ErrorCode::CodeMismatch, "one share twice");
    assert_eq!(refused("Ngozi Eze", "not a share", &kit[1]), ErrorCode::CodeMistyped);
    assert_eq!(refused("  ", &kit[0], &kit[1]), ErrorCode::Invalid, "the Authority needs a name");

    app.start_organisation_view("Ngozi Eze", &kit[2], &kit[1]).unwrap();
}

#[test]
fn uc_13_the_kit_of_the_first_day_replaces_the_authority_pc_later() {
    let root = tempfile::tempdir().unwrap();
    let (first, spare) = (fresh_pc(&root, "first", 1), fresh_pc(&root, "spare", 3));
    let kit = start_organisation(first.app(), "Ngozi Eze");
    let directory = first.app().sign_directory_view().unwrap().signed;
    let code = first.app().fingerprint_code().unwrap();
    spare.app().replace_authority_pc_view(&directory, &code, &kit[1], &kit[2]).unwrap();
    assert_eq!(spare.app().session().unwrap().role, Role::Authority);
}

#[test]
fn uc_13_a_pc_that_already_has_an_authority_starts_no_second_organisation() {
    let root = tempfile::tempdir().unwrap();
    let pc = fresh_pc(&root, "first", 1);
    let kit = start_organisation(pc.app(), "Ngozi Eze");
    assert_eq!(pc.app().first_recovery_kit_view().unwrap_err().code, ErrorCode::AlreadyPinned);
    let again = pc.app().start_organisation_view("Someone Else", &kit[0], &kit[1]).unwrap_err();
    assert_eq!(again.code, ErrorCode::AlreadyPinned);
    assert_eq!(pc.app().session().unwrap().person.as_str(), "Ngozi Eze");
}

#[test]
fn uc_16_a_new_person_needs_a_name_nobody_else_has_and_a_refusal_lists_no_pc() {
    let root = tempfile::tempdir().unwrap();
    let (first, second) = (fresh_pc(&root, "first", 1), fresh_pc(&root, "second", 2));
    start_organisation(first.app(), "Ngozi Eze");
    let shown = second.app().this_pc().unwrap();
    let add = |person: Option<&str>| {
        first
            .app()
            .add_directory_device_view(&shown.public_keys, None, person, "bid_manager", &shown.fingerprint_code)
            .unwrap_err()
            .code
    };
    assert_eq!(add(None), ErrorCode::Invalid);
    assert_eq!(add(Some(" ")), ErrorCode::Invalid);
    assert_eq!(add(Some("Ngozi Eze")), ErrorCode::Conflict);
    std::fs::rename(&first.workpack_dir, root.path().join("unmounted")).unwrap();
    assert_eq!(add(Some("Ibrahim Sule")), ErrorCode::Unavailable, "the name could not be saved");
    std::fs::rename(root.path().join("unmounted"), &first.workpack_dir).unwrap();
    assert_eq!(first.app().directory_view().unwrap().devices.len(), 1);
}

#[test]
fn adr_0039_a_key_swapped_on_the_way_to_the_authority_is_refused_and_lists_no_pc() {
    let root = tempfile::tempdir().unwrap();
    let (first, second, thief) =
        (fresh_pc(&root, "first", 1), fresh_pc(&root, "second", 2), fresh_pc(&root, "thief", 3));
    start_organisation(first.app(), "Ngozi Eze");
    let shown = second.app().this_pc().unwrap();
    // The signing key is left alone, so only a code of every key can tell.
    let mut altered = second.app().device_public().unwrap();
    altered.x25519_public = thief.app().device_public().unwrap().x25519_public;
    let altered = serde_json::to_string(&altered).unwrap();
    let add = |keys: &str| {
        first.app().add_directory_device_view(keys, None, Some("Ibrahim Sule"), "bid_manager", &shown.fingerprint_code)
    };
    assert_eq!(add(&altered).unwrap_err().code, ErrorCode::CodeMismatch);
    assert_eq!(first.app().directory_view().unwrap().devices.len(), 1);
    add(&shown.public_keys).unwrap();
}

#[test]
fn c_19_only_signed_files_move_to_a_new_work_pack_folder() {
    let root = tempfile::tempdir().unwrap();
    let pc = fresh_pc(&root, "first", 1);
    start_organisation(pc.app(), "Ngozi Eze");
    pc.app().save_notification_settings_view(Some("ngozi@example.com"), None, None, "Africa/Lagos", false).unwrap();
    pc.app().set_with_authority_visible_view(true).unwrap();
    for (name, text) in [
        ("payroll.json", "{}"),
        ("alert-address-notes.json", "{}"),
        ("proven-set-handover.json", r#"{"items":[]}"#),
        // Whoever can write to the old folder can write this one, so the new folder gets the
        // Authority's own setting and not what the file says.
        ("kotev-status.json", r#"{"with_authority_status_visible":false}"#),
    ] {
        std::fs::write(pc.workpack_dir.join(name), text).unwrap();
    }
    let shared = shared_folder(&root);
    use_folder(pc.app(), &shared);

    let mut moved: Vec<_> =
        std::fs::read_dir(&shared).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    moved.sort();
    let address = format!("alert-address-{}.json", pc.app().session().unwrap().key_id);
    assert_eq!(moved, [address.as_str(), "key-ring.json", "kotev-status.json", "revoked-keys.json"]);
    assert!(pc.app().with_authority_visible_view().unwrap().visible);
}

#[test]
fn c_19_the_work_pack_folder_survives_a_restart_and_the_window_sees_its_name_but_no_path() {
    let root = tempfile::tempdir().unwrap();
    let mut pc = fresh_pc(&root, "first", 1);
    assert_eq!(pc.app().work_pack_place_view().kind, "private_folder");
    let shared = shared_folder(&root);
    use_folder(pc.app(), &shared);
    let sent = serde_json::to_string(&pc.app().work_pack_place_view()).unwrap();
    assert!(!sent.contains(&*root.path().to_string_lossy()), "{sent}");

    pc.workpack_dir = kotev_desktop::Config::load(&pc.data_dir).unwrap().workpack_dir;
    assert_eq!(pc.workpack_dir, shared, "settings.json names the folder");
    pc.restart();
    assert_eq!(pc.app().work_pack_place_view().folder_name.as_deref(), Some("Bids share"));
}

#[test]
fn c_19_a_folder_no_other_pc_can_use_is_refused_and_the_old_one_stays() {
    let root = tempfile::tempdir().unwrap();
    let pc = fresh_pc(&root, "first", 1);
    let inside = pc.data_dir.join("elsewhere");
    std::fs::create_dir(&inside).unwrap();
    let missing = root.path().join("missing");
    for (dir, expected) in [
        (inside.as_path(), ErrorCode::Invalid),
        (Path::new("relative"), ErrorCode::Invalid),
        (missing.as_path(), ErrorCode::Denied),
    ] {
        assert_eq!(pc.app().use_work_pack_folder(dir).unwrap_err().code, expected, "{}", dir.display());
        assert_eq!(pc.app().work_pack_place_view().kind, "private_folder");
    }
}
