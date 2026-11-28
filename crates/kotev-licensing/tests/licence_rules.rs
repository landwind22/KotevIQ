#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! The licensing rules, through the public interface: FR-70, FR-104, C-01, C-02, E-11 and N-14.

use kotev_app::ports::RosterSource as _;
use kotev_crypto::entropy::SeededEntropy;
use kotev_crypto::{SigningKey, VerifyingKey};
use kotev_domain::DomainError;
use kotev_domain::ids::{DeviceId, KeyId};
use kotev_domain::org::{Department, KeyRing, Package, Role};
use kotev_domain::time::UtcMillis;
use kotev_licensing::roster::PACKAGE_MISMATCH;
use kotev_licensing::{
    ActivationChallenge, DeviceHash, KeyRingRoster, Licence, LicenceError, LicenceStanding, MAX_LICENCE_BYTES,
    VerifiedLicence, issue, verify,
};
use kotev_testkit::fixtures::{id, ts, workpack};
use proptest::prelude::*;

const DAY: i64 = 86_400_000;

/// A throwaway vendor key made for this test run. No real vendor key is in the repository.
fn vendor() -> SigningKey {
    SigningKey::generate(&SeededEntropy::new(1)).unwrap()
}

fn vendor_public() -> VerifyingKey {
    vendor().verifying_key()
}

fn this_pc() -> DeviceId {
    id(103)
}

fn expiry() -> UtcMillis {
    ts("2028-01-01T00:00:00Z")
}

fn before_expiry(millis: i64) -> UtcMillis {
    UtcMillis::new(expiry().get() - millis).unwrap()
}

fn licence() -> Licence {
    Licence {
        licence_id: id(900),
        org_id: id(71),
        key_id: id(3),
        device_hash: DeviceHash::of(this_pc()),
        package: Package::Core,
        expires_at: expiry(),
    }
}

fn file() -> Vec<u8> {
    issue(&licence(), &vendor()).unwrap()
}

fn verified(licence: &Licence) -> VerifiedLicence {
    verify(&issue(licence, &vendor()).unwrap(), &vendor_public(), this_pc(), before_expiry(90 * DAY)).unwrap()
}

#[test]
fn fr_70_a_licence_is_checked_offline_on_the_pc_it_names() {
    let checked = verify(&file(), &vendor_public(), this_pc(), ts("2027-06-01T00:00:00Z")).unwrap();
    assert_eq!(checked.licence(), &licence());
}

#[test]
fn fr_70_a_licence_for_one_device_is_refused_on_another() {
    let another_pc: DeviceId = id(104);
    assert_eq!(
        verify(&file(), &vendor_public(), another_pc, ts("2027-06-01T00:00:00Z")),
        Err(LicenceError::WrongDevice)
    );
}

#[test]
fn fr_70_the_vendor_issues_a_licence_from_the_challenge_code_alone() {
    let key_id: KeyId = id(3);
    let shown_on_the_pc = ActivationChallenge::for_device(key_id, this_pc()).code();

    // At the vendor: the typed code is all there is to go on.
    let typed = ActivationChallenge::parse(&shown_on_the_pc.to_lowercase()).unwrap();
    let issued = Licence { key_id: typed.key_id, device_hash: typed.device_hash, ..licence() };
    let file = issue(&issued, &vendor()).unwrap();

    let checked = verify(&file, &vendor_public(), this_pc(), ts("2027-06-01T00:00:00Z")).unwrap();
    assert_eq!(checked.licence().key_id, key_id);
}

#[test]
fn c_02_a_licence_names_exactly_one_key_and_one_pc() {
    let json: serde_json::Value = serde_json::from_slice(&file()).unwrap();
    let fields: Vec<_> = json["licence"].as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(fields, ["device_hash", "expires_at", "key_id", "licence_id", "org_id", "package"]);
    assert_eq!(json["licence"]["key_id"], id::<KeyId>(3).to_string());
    assert_eq!(json["licence"]["device_hash"].as_str().map(str::len), Some(32));
    assert!(!String::from_utf8(file()).unwrap().contains(&this_pc().to_string()), "the device ID is not in the file");
}

#[test]
fn a_licence_signed_by_anyone_but_the_vendor_is_refused() {
    let someone_else = SigningKey::generate(&SeededEntropy::new(2)).unwrap();
    let forged = issue(&licence(), &someone_else).unwrap();
    assert_eq!(
        verify(&forged, &vendor_public(), this_pc(), ts("2027-06-01T00:00:00Z")),
        Err(LicenceError::BadSignature)
    );
}

/// A named change to one licence field.
type Change = (&'static str, fn(&mut Licence));

#[test]
fn changing_any_signed_field_breaks_the_signature() {
    let alterations: [Change; 6] = [
        ("licence_id", |l| l.licence_id = id(901)),
        ("org_id", |l| l.org_id = id(72)),
        ("key_id", |l| l.key_id = id(4)),
        ("device_hash", |l| l.device_hash = DeviceHash::of(id(104))),
        ("package", |l| l.package = Package::Extended),
        ("expires_at", |l| l.expires_at = ts("2038-01-01T00:00:00Z")),
    ];
    let original: serde_json::Value = serde_json::from_slice(&file()).unwrap();
    for (field, alter) in alterations {
        let mut altered = licence();
        alter(&mut altered);
        // The altered licence in a file that still carries the signature of the original.
        let mut tampered: serde_json::Value = serde_json::from_slice(&issue(&altered, &vendor()).unwrap()).unwrap();
        tampered["signature"] = original["signature"].clone();
        let tampered = issue_text(&tampered);

        // On the PC the altered licence would suit, so only the signature can refuse it.
        let pc = if field == "device_hash" { id(104) } else { this_pc() };
        assert_eq!(
            verify(tampered.as_bytes(), &vendor_public(), pc, ts("2027-06-01T00:00:00Z")),
            Err(LicenceError::BadSignature),
            "{field}"
        );
    }
}

/// Writes a licence file from JSON in the field order the issuer uses.
fn issue_text(json: &serde_json::Value) -> String {
    let l = &json["licence"];
    format!(
        r#"{{"v":{},"licence":{{"licence_id":{},"org_id":{},"key_id":{},"device_hash":{},"package":{},"expires_at":{}}},"signature":{}}}"#,
        json["v"],
        l["licence_id"],
        l["org_id"],
        l["key_id"],
        l["device_hash"],
        l["package"],
        l["expires_at"],
        json["signature"]
    )
}

#[test]
fn the_helper_that_rewrites_a_file_reproduces_an_untouched_one() {
    let json: serde_json::Value = serde_json::from_slice(&file()).unwrap();
    assert_eq!(issue_text(&json).as_bytes(), file());
}

#[test]
fn a_licence_is_refused_from_the_instant_it_expires() {
    let check = |now| verify(&file(), &vendor_public(), this_pc(), now).map(|_| ());
    assert_eq!(check(before_expiry(1)), Ok(()));
    assert_eq!(check(expiry()), Err(LicenceError::Expired));
    assert_eq!(check(before_expiry(-DAY)), Err(LicenceError::Expired));
}

#[test]
fn a_file_the_vendor_did_not_sign_says_nothing_about_devices_or_dates() {
    let someone_else = SigningKey::generate(&SeededEntropy::new(2)).unwrap();
    let forged = issue(&licence(), &someone_else).unwrap();
    let long_after: UtcMillis = before_expiry(-400 * DAY);
    assert_eq!(verify(&forged, &vendor_public(), id(104), long_after), Err(LicenceError::BadSignature));
    // A genuine one on the wrong PC is reported as that, even once it has also expired.
    assert_eq!(verify(&file(), &vendor_public(), id(104), long_after), Err(LicenceError::WrongDevice));
}

#[test]
fn fr_104_a_licence_carries_the_organisations_package_and_so_its_key_limit() {
    for (package, limit) in [(Package::Core, 5), (Package::Extended, 7)] {
        let checked = verified(&Licence { package, ..licence() });
        assert_eq!(checked.licence().package, package);
        assert_eq!(checked.licence().package.key_limit(), limit);
    }
}

#[test]
fn e_11_n_14_the_licence_is_flagged_30_days_and_7_days_before_it_expires() {
    let checked = verified(&licence());
    let standing = |millis_left| checked.standing(before_expiry(millis_left));

    assert_eq!(standing(90 * DAY), LicenceStanding::Current);
    assert_eq!(standing(30 * DAY + 1), LicenceStanding::Current);
    assert_eq!(standing(30 * DAY), LicenceStanding::ExpiresWithin30Days);
    assert_eq!(standing(7 * DAY + 1), LicenceStanding::ExpiresWithin30Days);
    assert_eq!(standing(7 * DAY), LicenceStanding::ExpiresWithin7Days);
    assert_eq!(standing(1), LicenceStanding::ExpiresWithin7Days);
    assert_eq!(standing(0), LicenceStanding::Expired);
    assert_eq!(standing(-DAY), LicenceStanding::Expired);
}

#[test]
fn days_to_expiry_counts_whole_days_left_and_goes_negative_after_expiry() {
    let checked = verified(&licence());
    let days = |millis_left| checked.days_to_expiry(before_expiry(millis_left));

    assert_eq!(days(30 * DAY), 30);
    assert_eq!(days(30 * DAY - 1), 29);
    assert_eq!(days(7 * DAY), 7);
    assert_eq!(days(DAY - 1), 0);
    assert_eq!(days(0), 0);
    assert_eq!(days(-1), -1);
    assert_eq!(days(-DAY - 1), -2);
}

#[test]
fn a_licence_file_has_one_byte_form_apart_from_white_space_around_it() {
    let file = file();
    let now = ts("2027-06-01T00:00:00Z");
    let padded = [&b"\n  "[..], &file, &b"\r\n"[..]].concat();
    assert!(verify(&padded, &vendor_public(), this_pc(), now).is_ok(), "an email client may add a line break");

    for position in 0..file.len() {
        let mut changed = file.clone();
        changed[position] ^= 0x20;
        assert!(verify(&changed, &vendor_public(), this_pc(), now).is_err(), "byte {position}");
    }
    let json: serde_json::Value = serde_json::from_slice(&file).unwrap();
    for respelled in [serde_json::to_vec_pretty(&json).unwrap(), serde_json::to_vec(&json).unwrap()] {
        assert_eq!(verify(&respelled, &vendor_public(), this_pc(), now), Err(LicenceError::Malformed));
    }
}

#[test]
fn input_that_is_not_a_licence_is_malformed_and_never_panics() {
    let good = String::from_utf8(file()).unwrap();
    let oversized = format!("{good}{}", " ".repeat(MAX_LICENCE_BYTES));
    let deeply_nested = "[".repeat(2_000);
    let cases: [(&str, String); 15] = [
        ("empty", String::new()),
        ("white space", "  \n".to_owned()),
        ("not json", "licence".to_owned()),
        ("null", "null".to_owned()),
        ("another json shape", "[1,2,3]".to_owned()),
        ("an empty object", "{}".to_owned()),
        ("deep nesting", deeply_nested),
        ("truncated", good[..good.len() / 2].to_owned()),
        ("too large", oversized),
        ("a later format version", good.replacen("\"v\":1", "\"v\":2", 1)),
        ("an extra field", good.replacen("\"v\":1", "\"v\":1,\"seats\":99", 1)),
        ("an extra licence field", good.replacen("\"licence_id\"", "\"seats\":99,\"licence_id\"", 1)),
        ("an unknown package", good.replacen("\"core\"", "\"unlimited\"", 1)),
        ("an expiry outside the calendar", good.replacen(&expiry().get().to_string(), "9223372036854775807", 1)),
        ("an upper-case device hash", good.replacen(&device_hash_text(), &device_hash_text().to_uppercase(), 1)),
    ];
    for (case, text) in cases {
        assert_ne!(text.as_bytes(), file(), "{case}: the case must differ from a good file");
        assert_eq!(
            verify(text.as_bytes(), &vendor_public(), this_pc(), ts("2027-06-01T00:00:00Z")),
            Err(LicenceError::Malformed),
            "{case}"
        );
    }
    assert_eq!(
        verify(&[0xff, 0xfe, 0x00], &vendor_public(), this_pc(), ts("2027-06-01T00:00:00Z")),
        Err(LicenceError::Malformed)
    );
}

fn device_hash_text() -> String {
    let json: serde_json::Value = serde_json::from_slice(&file()).unwrap();
    json["licence"]["device_hash"].as_str().unwrap().to_owned()
}

proptest! {
    #[test]
    fn arbitrary_bytes_never_panic_and_are_never_a_licence(bytes in proptest::collection::vec(any::<u8>(), 0..600)) {
        prop_assert!(verify(&bytes, &vendor_public(), this_pc(), ts("2027-06-01T00:00:00Z")).is_err());
    }

    #[test]
    fn a_good_file_with_any_stretch_overwritten_never_panics_and_is_never_accepted(
        start in 0usize..400, garbage in proptest::collection::vec(any::<u8>(), 1..40)
    ) {
        let mut bytes = file();
        let start = start % bytes.len();
        let end = (start + garbage.len()).min(bytes.len());
        let original = bytes[start..end].to_vec();
        bytes[start..end].copy_from_slice(&garbage[..end - start]);
        prop_assume!(bytes[start..end] != original[..]);
        prop_assert!(verify(&bytes, &vendor_public(), this_pc(), ts("2027-06-01T00:00:00Z")).is_err());
    }
}

fn ring(package: Package) -> KeyRing {
    let mut ring = KeyRing::new(package);
    ring.issue(id(1), "authority", Role::Authority, None).unwrap();
    ring.issue(id(3), "hse lead", Role::DepartmentLead, Some(Department::Hse)).unwrap();
    ring
}

#[test]
fn the_roster_is_every_pc_the_key_ring_ever_bound_and_follows_every_change() {
    let roster = KeyRingRoster::new(ring(Package::Core), &verified(&licence())).unwrap();
    let (key, pc): (KeyId, DeviceId) = (id(3), this_pc());
    assert!(roster.roster(workpack(50)).unwrap().author(key, pc).is_none(), "issued, not yet activated");

    roster.edit(|ring| ring.activate(key, pc, ts("2027-01-10T09:00:00Z"))).unwrap().unwrap();
    let actor = roster.roster(workpack(50)).unwrap().author(key, pc).unwrap();
    assert_eq!((actor.role, actor.device_id), (Role::DepartmentLead, pc));
    assert_eq!(
        roster.roster(workpack(51)).unwrap(),
        roster.roster(workpack(50)).unwrap(),
        "one roster for every Work Pack"
    );

    let rotation = roster.edit(|ring| ring.revoke(key, ts("2027-02-01T09:00:00Z"))).unwrap().unwrap();
    assert_eq!(rotation.removed_device, Some(pc));
    let after = roster.roster(workpack(50)).unwrap();
    assert_eq!(after.author(key, pc), Some(actor), "revoked, and still the author of what it wrote before");
    assert!(after.author(id(1), pc).is_none(), "and of nothing under another key");
}

#[test]
fn c_01_the_key_limit_comes_from_the_licensed_package() {
    let core = verified(&licence());
    assert_eq!(KeyRingRoster::new(ring(Package::Extended), &core).map(|_| ()), Err(PACKAGE_MISMATCH));

    let roster = KeyRingRoster::new(ring(Package::Core), &core).unwrap();
    let issue_lead = |n: u64| {
        roster
            .edit(|ring| ring.issue(id(10 + n), &format!("lead {n}"), Role::DepartmentLead, Some(Department::Finance)))
            .unwrap()
    };
    assert_eq!([issue_lead(1), issue_lead(2), issue_lead(3)], [Ok(()), Ok(()), Ok(())], "keys three to five");
    assert_eq!(issue_lead(4), Err(DomainError::KeyLimitReached), "a sixth key on a Core licence");
}
