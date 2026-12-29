#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use common::{Pc, Team};
use kotev_crypto::DevicePublic;
use kotev_crypto::directory::{self, DeviceStatus, Directory, DirectoryEntry, MAX_DIRECTORY_BYTES};
use kotev_crypto::entropy::SeededEntropy;
use kotev_crypto::recovery::RecoveryKey;
use kotev_desktop::{App, CommandError, ErrorCode};
use kotev_domain::org::{Package, Role};
use kotev_testkit::fixtures::id;

fn newcomer(team: &Team) -> Pc {
    Pc::new(team.root.path(), "newcomer", id(9), Role::DepartmentLead, &team.workpack_dir, 9)
}

fn register(team: &Team, public_keys: &str) -> Vec<u8> {
    let authority = team.authority.app();
    let held = directory::verify(&team.directory, &authority.device_public().unwrap().ed25519_public, 0).unwrap();
    let device: DevicePublic = serde_json::from_str(public_keys).unwrap();
    let mut devices = held.entries().to_vec();
    devices.push(DirectoryEntry { device, key_id: id(9), role: Role::DepartmentLead, status: DeviceStatus::Active });
    let listed = Directory {
        org_id: held.org_id(),
        serial: 2,
        recovery_public: held.recovery_public(),
        recovery_change: held.recovery_change(),
        earlier_recovery_changes: Vec::new(),
        earlier_attested: None,
        devices,
    };
    authority.sign_directory(&listed, Package::Core).unwrap()
}

fn refused(result: Result<(), CommandError>) -> ErrorCode {
    result.unwrap_err().code
}

fn assert_not_enrolled(app: &App) {
    assert_eq!(app.session().unwrap_err().code, ErrorCode::NotEnrolled, "nothing was pinned");
}

fn as_heard(code: &str) -> String {
    code.to_lowercase().replace('-', " ")
}

#[test]
fn uc_16_this_pc_shows_the_public_keys_the_authority_lists_and_the_code_that_checks_them() {
    let team = Team::enrolled();
    let pc = newcomer(&team);
    assert_not_enrolled(pc.app());
    let shown = pc.app().this_pc().unwrap();
    let sent: DevicePublic = serde_json::from_str(&shown.public_keys).unwrap();
    assert_eq!(sent, pc.app().device_public().unwrap(), "the text is exactly this PC's public keys");
    assert_eq!(shown.fingerprint_code, sent.fingerprint_code(), "the code is of the keys sent");
}

#[test]
fn adr_0015_a_pc_the_authority_listed_pins_its_key_with_the_code_read_aloud() {
    let team = Team::enrolled();
    let pc = newcomer(&team);
    let signed = register(&team, &pc.app().this_pc().unwrap().public_keys);
    let code = team.authority.app().fingerprint_code().unwrap();
    pc.app().pin_authority(&signed, &as_heard(&code)).unwrap();
    let session = pc.app().session().unwrap();
    assert_eq!((session.key_id, session.role), (id(9), Role::DepartmentLead));
}

#[test]
fn adr_0015_each_refusal_crosses_as_its_own_code_and_pins_nothing() {
    let team = Team::enrolled();
    let pc = newcomer(&team);
    let shown = pc.app().this_pc().unwrap();
    let signed = register(&team, &shown.public_keys);
    let code = team.authority.app().fingerprint_code().unwrap();
    let slip = code.replacen(&code[..1], if code.starts_with('A') { "B" } else { "A" }, 1);
    let tampered = String::from_utf8(signed.clone()).unwrap().replacen("\"serial\":2", "\"serial\":3", 1);
    let other_key = team.hse_lead.app().fingerprint_code().unwrap();
    let cases: [(&str, &[u8], &str, ErrorCode); 7] = [
        ("a slip of the hand", &signed, &slip, ErrorCode::CodeMistyped),
        ("a code too short", &signed, "ABCDE-FGHJK", ErrorCode::CodeMistyped),
        ("another key's code", &signed, &other_key, ErrorCode::CodeMismatch),
        ("a directory that does not list this PC", &team.directory, &code, ErrorCode::NotListed),
        ("a file that is not a directory", shown.public_keys.as_bytes(), &code, ErrorCode::DirectoryRefused),
        ("a directory changed after signing", tampered.as_bytes(), &code, ErrorCode::DirectoryRefused),
        ("an empty file", b"", &code, ErrorCode::DirectoryRefused),
    ];
    for (case, bytes, typed, expected) in cases {
        assert_eq!(refused(pc.app().pin_authority(bytes, typed)), expected, "{case}");
        assert_not_enrolled(pc.app());
    }
}

#[test]
fn adr_0015_a_pc_that_trusts_one_authority_refuses_another_authoritys_key() {
    let team = Team::enrolled();
    let lead = team.hse_lead.app();
    let rival = Pc::new(team.root.path(), "rival", id(8), Role::Authority, &team.workpack_dir, 8);
    let recovery = RecoveryKey::generate(&SeededEntropy::new(97)).unwrap();
    let listed = Directory {
        org_id: id(6),
        serial: 1,
        recovery_public: recovery.public().unwrap(),
        recovery_change: None,
        earlier_recovery_changes: Vec::new(),
        earlier_attested: None,
        devices: [
            (rival.app().device_public().unwrap(), id(8), Role::Authority),
            (lead.device_public().unwrap(), id(3), Role::DepartmentLead),
        ]
        .map(|(device, key_id, role)| DirectoryEntry { device, key_id, role, status: DeviceStatus::Active })
        .to_vec(),
    };
    let signed = rival.app().sign_directory(&listed, Package::Core).unwrap();
    let before = lead.session().unwrap();
    let rival_code = rival.app().fingerprint_code().unwrap();
    assert_eq!(refused(lead.pin_authority(&signed, &rival_code)), ErrorCode::AlreadyPinned);
    assert_eq!(lead.session().unwrap(), before, "the pinned Authority is unchanged");
}

#[test]
fn adr_0015_a_file_over_the_directory_size_limit_is_refused_as_invalid_and_pins_nothing() {
    let team = Team::enrolled();
    let pc = newcomer(&team);
    let mut oversized = register(&team, &pc.app().this_pc().unwrap().public_keys);
    oversized.resize(MAX_DIRECTORY_BYTES + 1, b' ');
    let code = team.authority.app().fingerprint_code().unwrap();
    assert_eq!(refused(pc.app().pin_authority(&oversized, &code)), ErrorCode::Invalid);
    assert_not_enrolled(pc.app());
}
