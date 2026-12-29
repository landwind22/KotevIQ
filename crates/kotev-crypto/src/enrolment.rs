//! Enrolment: how a PC comes to trust one Authority key, and how it keeps its directory current.
//!
//! Every tender key is sealed to the devices of a directory the Authority signed. So the one
//! thing a PC must not take from the Work Pack host is the Authority's public key. A PC pins
//! that key once: the Authority's PC shows the key's short code
//! ([`VerifyingKey::fingerprint_code`]), the two people compare it in person or by phone, and
//! the key holder types it into their own PC with the signed directory. From then on the PC
//! accepts a directory only under the pinned key, and never an older one than it has seen.
//!
//! When the Authority's PC is replaced the same ceremony runs again on each PC. Replacing a
//! pinned key needs the key holder's explicit confirmation ([`RePin::Confirmed`]).
//!
//! The rules here are pure functions. Where the pin is kept is a [`PinStore`]: the encrypted
//! local store in the product.

use std::collections::BTreeMap;
use std::sync::Mutex;

use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use kotev_domain::ids::{DeviceId, KeyId, OrgId};
use kotev_domain::time::UtcMillis;

use crate::device::DevicePublic;
use crate::directory::{self, DirectoryEntry, VerifiedDirectory};
use crate::signature::VerifyingKey;

/// The directory's Authority key is not the key whose code the key holder confirmed.
pub const CODE_MISMATCH: PortError =
    PortError::new(PortErrorKind::Denied, "directory authority key does not match the confirmed code");
/// Another Authority key is already pinned, and replacing it was not confirmed.
pub const ALREADY_PINNED: PortError = PortError::new(PortErrorKind::Denied, "another authority key is already pinned");
/// The directory does not list this PC as an active device, so it is not this PC's directory.
pub const NOT_LISTED: PortError =
    PortError::new(PortErrorKind::Denied, "directory does not list this device as active");
/// The directory verifies under the pinned key and belongs to another organisation.
pub const WRONG_ORGANISATION: PortError = PortError::new(PortErrorKind::Denied, "directory of another organisation");
/// This PC has not pinned an Authority key yet.
pub const NOT_ENROLLED: PortError = PortError::new(PortErrorKind::Denied, "no authority key is pinned on this device");
/// The pin cannot be read or written now.
/// A newer directory drops a device the pinned one lists, or lists it with other keys, another
/// licence key or another office. Entries never change once listed, so every PC reads an
/// event's author the same; a role change is a new entry.
pub const ENTRY_CHANGED: PortError = PortError::new(PortErrorKind::Invalid, "directory changes an entry it listed");
/// A newer directory lists another recovery key than the pinned one, and the current kit did
/// not attest that change. The recovery key attests take-overs and early deletions, so a
/// stolen Authority PC must not be able to swap it.
pub const RECOVERY_KEY_CHANGED: PortError =
    PortError::new(PortErrorKind::Invalid, "directory changes the organisation's recovery key");
/// The directory names other events of the earlier kits, although the kit in force is the same (ADR-0091).
pub const EARLIER_ATTESTED_CHANGED: PortError =
    PortError::new(PortErrorKind::Invalid, "directory changes the list of earlier attestations");
pub const PIN_UNAVAILABLE: PortError = PortError::new(PortErrorKind::Unavailable, "pinned directory");

/// What a PC remembers about its organisation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pinned {
    /// The Authority key every directory must verify under.
    pub authority: VerifyingKey,
    /// The organisation the pin belongs to.
    pub org_id: OrgId,
    /// The highest directory serial accepted so far.
    pub serial: u64,
    /// The signed bytes of the directory with that serial.
    pub directory: Vec<u8>,
}

/// Where a PC keeps its one pin.
pub trait PinStore: Send + Sync {
    /// `None` before the PC is enrolled.
    fn pinned(&self) -> PortResult<Option<Pinned>>;
    /// Replaces the pin. Call it only with a value [`enrol`] or [`adopt`] returned.
    fn pin(&self, pinned: &Pinned) -> PortResult<()>;
    /// When this PC first saw each device listed in a directory it enrolled with or adopted, by
    /// its own clock then. A later directory never moves it.
    fn first_listed(&self) -> PortResult<BTreeMap<DeviceId, UtcMillis>>;
    /// Records `devices` as listed at `at`, keeping the time of each one already recorded.
    fn record_listed(&self, devices: &[DeviceId], at: UtcMillis) -> PortResult<()>;
}

/// A pin in memory, for tests.
#[derive(Debug, Default)]
pub struct MemoryPinStore {
    pin: Mutex<Option<Pinned>>,
    listed: Mutex<BTreeMap<DeviceId, UtcMillis>>,
}

impl PinStore for MemoryPinStore {
    fn pinned(&self) -> PortResult<Option<Pinned>> {
        Ok(self.pin.lock().map_err(|_| PIN_UNAVAILABLE)?.clone())
    }

    fn pin(&self, pinned: &Pinned) -> PortResult<()> {
        *self.pin.lock().map_err(|_| PIN_UNAVAILABLE)? = Some(pinned.clone());
        Ok(())
    }

    fn first_listed(&self) -> PortResult<BTreeMap<DeviceId, UtcMillis>> {
        Ok(self.listed.lock().map_err(|_| PIN_UNAVAILABLE)?.clone())
    }

    fn record_listed(&self, devices: &[DeviceId], at: UtcMillis) -> PortResult<()> {
        let mut listed = self.listed.lock().map_err(|_| PIN_UNAVAILABLE)?;
        for device_id in devices {
            listed.entry(*device_id).or_insert(at);
        }
        Ok(())
    }
}

/// Whether the key holder has confirmed that a pinned Authority key is to be replaced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RePin {
    /// Enrol only if no other key is pinned.
    Refuse,
    /// The key holder has confirmed the replacement, after the Authority's PC was replaced.
    Confirmed,
}

/// The result of an enrolment, for the caller to store and to audit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Enrolled {
    /// The pin to store.
    pub pinned: Pinned,
    /// The directory, verified under the pinned key.
    pub directory: VerifiedDirectory,
    /// The key this PC is bound to in that directory.
    pub key_id: KeyId,
    /// The Authority key this enrolment replaces. `Some` only after [`RePin::Confirmed`].
    pub replaced: Option<VerifyingKey>,
}

/// Decides one enrolment.
///
/// `current` is what the PC has pinned, `directory_bytes` the signed directory the key
/// holder imported, `fingerprint_code` the code they confirmed with the Authority, and `me`
/// this PC's own public keys. In order: the directory's Authority key must have exactly that code, no other
/// key may be pinned unless `re_pin` confirms it, the directory must verify under that key
/// and not be older than one already accepted under it, it must keep every entry the pinned
/// directory lists, as [`adopt`] does, and it must list this PC, with these keys, as active.
pub fn enrol(
    current: Option<&Pinned>,
    directory_bytes: &[u8],
    fingerprint_code: &str,
    me: &DevicePublic,
    re_pin: RePin,
) -> PortResult<Enrolled> {
    let authority = directory::claimed_authority(directory_bytes)?;
    if !authority.has_fingerprint_code(fingerprint_code)? {
        return Err(CODE_MISMATCH);
    }
    let same_key = current.filter(|pinned| pinned.authority == authority);
    let replaced = current.filter(|_| same_key.is_none()).map(|pinned| pinned.authority);
    if replaced.is_some() && re_pin != RePin::Confirmed {
        return Err(ALREADY_PINNED);
    }
    let verified = directory::verify(directory_bytes, &authority, same_key.map_or(0, |pinned| pinned.serial))?;
    if same_key.is_some_and(|pinned| pinned.org_id != verified.org_id()) {
        return Err(WRONG_ORGANISATION);
    }
    if let Some(pinned) = current {
        keeps_every_entry(pinned, &verified)?;
    }
    let key_id = listed_key(&verified, me)?;
    let pinned =
        Pinned { authority, org_id: verified.org_id(), serial: verified.serial(), directory: directory_bytes.to_vec() };
    Ok(Enrolled { pinned, directory: verified, key_id, replaced })
}

/// Decides whether an enrolled PC takes a directory it was sent: only when it verifies under
/// the pinned key, for the same organisation, with a serial not below the one stored, and
/// keeps every entry the stored one lists, whose status alone may change.
pub fn adopt(pinned: &Pinned, directory_bytes: &[u8]) -> PortResult<(Pinned, VerifiedDirectory)> {
    let verified = directory::verify(directory_bytes, &pinned.authority, pinned.serial)?;
    if verified.org_id() != pinned.org_id {
        return Err(WRONG_ORGANISATION);
    }
    keeps_every_entry(pinned, &verified)?;
    let next = Pinned { serial: verified.serial(), directory: directory_bytes.to_vec(), ..pinned.clone() };
    Ok((next, verified))
}

/// Entries never change once listed, so every PC reads an event's author the same: `verified`
/// lists every device of the pinned directory with the same keys, licence key and office.
/// The recovery key stays the same unless each kit since attested the next, so a stolen
/// Authority PC cannot list a kit of its own. Nor can it leave out what the earlier kits attested: that list changes with
/// the kit alone, and the list of those kits only grows, by the kit that was replaced.
fn keeps_every_entry(pinned: &Pinned, verified: &VerifiedDirectory) -> PortResult<()> {
    let held = directory::verify(&pinned.directory, &pinned.authority, 0)?;
    let kit = held.recovery_public();
    if kit != verified.recovery_public() && !verified.follows_from(&held) {
        return Err(RECOVERY_KEY_CHANGED);
    }
    let told = |directory: &VerifiedDirectory| (directory.recovery_changes(), directory.earlier_attested().cloned());
    if kit == verified.recovery_public() && told(&held) != told(verified) {
        return Err(EARLIER_ATTESTED_CHANGED);
    }
    let unchanged = |old: &DirectoryEntry| {
        verified.entries().iter().any(|new| (new.device, new.key_id, new.role) == (old.device, old.key_id, old.role))
    };
    if held.entries().iter().all(unchanged) { Ok(()) } else { Err(ENTRY_CHANGED) }
}

/// The directory a PC has stored, checked again under its pin before use.
pub fn current(pinned: &Pinned) -> PortResult<VerifiedDirectory> {
    adopt(pinned, &pinned.directory).map(|(_, verified)| verified)
}

/// The key `me` is listed under. An entry with this PC's ID and any key that is not its own is
/// no listing of this PC: whoever holds that other key would receive what is meant for it.
fn listed_key(directory: &VerifiedDirectory, me: &DevicePublic) -> PortResult<KeyId> {
    let entry = directory.entries().iter().find(|entry| entry.device == *me);
    entry.filter(|_| directory.is_active(me.device_id)).map(|entry| entry.key_id).ok_or(NOT_LISTED)
}

#[cfg(test)]
mod tests {
    use kotev_domain::ids::EventId;
    use kotev_domain::org::Role;
    use kotev_testkit::fixtures::id;

    use super::*;
    use crate::device::DeviceIdentity;
    use crate::directory::{DeviceStatus, Directory, DirectoryEntry, EarlierAttested, RecoveryChange};
    use crate::entropy::SeededEntropy;
    use crate::readable;
    use crate::recovery::RecoveryKey;

    const LEAD_PC: u64 = 103;

    fn entry(device: &DeviceIdentity, key: u64, role: Role) -> DirectoryEntry {
        DirectoryEntry { device: device.public().unwrap(), key_id: id(key), role, status: DeviceStatus::Active }
    }

    /// An Authority with its own PC and a lead's PC, and the directory it signs.
    struct Org {
        authority: DeviceIdentity,
        directory: Directory,
    }

    fn org(seed: u64) -> Org {
        let entropy = SeededEntropy::new(seed);
        let authority = DeviceIdentity::generate(id(101), &entropy).unwrap();
        let lead = DeviceIdentity::generate(id(LEAD_PC), &entropy).unwrap();
        let directory = Directory {
            org_id: id(71),
            serial: 1,
            recovery_public: RecoveryKey::generate(&entropy).unwrap().public().unwrap(),
            recovery_change: None,
            earlier_recovery_changes: Vec::new(),
            earlier_attested: None,
            devices: vec![entry(&authority, 1, Role::Authority), entry(&lead, 3, Role::DepartmentLead)],
        };
        Org { authority, directory }
    }

    /// The directory the Authority's replacement PC signs under its own key: every entry the
    /// old one lists, the old Authority PC inactive, and the new PC as the Authority.
    fn replacement(old: &Org, seed: u64) -> Org {
        let authority = DeviceIdentity::generate(id(102), &SeededEntropy::new(seed)).unwrap();
        let mut directory = Directory { serial: 1, ..old.directory.clone() };
        directory.devices[0].status = DeviceStatus::Inactive;
        directory.devices.push(entry(&authority, 1, Role::Authority));
        Org { authority, directory }
    }

    impl Org {
        fn key(&self) -> VerifyingKey {
            self.authority.public().unwrap().ed25519_public
        }

        fn lead(&self) -> DevicePublic {
            self.directory.devices[1].device
        }

        fn code(&self) -> String {
            self.key().fingerprint_code()
        }

        fn signed(&self, serial: u64) -> Vec<u8> {
            directory::sign(
                &Directory { serial, ..self.directory.clone() },
                &self.authority,
                kotev_domain::org::Package::Core,
            )
            .unwrap()
        }

        fn pinned(&self, serial: u64) -> Pinned {
            enrol(None, &self.signed(serial), &self.code(), &self.lead(), RePin::Refuse).unwrap().pinned
        }
    }

    #[test]
    fn adr_0015_a_pc_pins_the_authority_key_whose_code_its_key_holder_confirmed() {
        let org = org(110);
        let signed = org.signed(1);
        let enrolled = enrol(None, &signed, &org.code(), &org.lead(), RePin::Refuse).unwrap();

        assert_eq!(enrolled.pinned, Pinned { authority: org.key(), org_id: id(71), serial: 1, directory: signed });
        assert_eq!((enrolled.key_id, enrolled.replaced), (id(3), None));
        assert_eq!(enrolled.directory.active_devices().len(), 2);
        assert_eq!(current(&enrolled.pinned), Ok(enrolled.directory));
    }

    #[test]
    fn adr_0015_the_code_is_read_as_a_person_types_it_and_a_slip_is_refused_as_a_typing_error() {
        let org = org(111);
        let (signed, code) = (org.signed(1), org.code());
        let attempt = |typed: &str| enrol(None, &signed, typed, &org.lead(), RePin::Refuse).map(|_| ());

        assert_eq!(attempt(&code.to_lowercase().replace('-', " ")), Ok(()), "case and spacing");
        assert_eq!(attempt(&code.replace('0', "O").replace('1', "l")), Ok(()), "look-alike letters");
        let last = code.chars().last().unwrap();
        let slip = format!("{}{}", &code[..code.len() - 1], if last == '7' { '8' } else { '7' });
        assert!(matches!(attempt(&slip), Err(e) if e == readable::CODE_CHECKSUM || e == readable::CODE_MALFORMED));
        assert_eq!(attempt(&code[..code.len() - 6]), Err(readable::CODE_MALFORMED), "half a code");
        assert_eq!(attempt(""), Err(readable::CODE_MALFORMED));
    }

    #[test]
    fn adr_0015_a_directory_whose_authority_key_has_another_code_is_refused() {
        let org = org(112);
        // A host swaps in its own list, signed with its own key, and shows it to the key
        // holder, who types the code the real Authority read out.
        let host = self::org(113);
        let refused = enrol(None, &host.signed(1), &org.code(), &org.lead(), RePin::Refuse);
        assert_eq!(refused, Err(CODE_MISMATCH));
        // The real list with the host's code is refused the same way.
        assert_eq!(enrol(None, &org.signed(1), &host.code(), &org.lead(), RePin::Refuse), Err(CODE_MISMATCH));
    }

    #[test]
    fn adr_0015_a_second_authority_key_is_pinned_only_with_the_key_holders_confirmation() {
        let old = org(114);
        let new = replacement(&old, 115);
        let pinned = old.pinned(4);
        let attempt = |re_pin| enrol(Some(&pinned), &new.signed(1), &new.code(), &old.lead(), re_pin);

        assert_eq!(attempt(RePin::Refuse), Err(ALREADY_PINNED));
        let replaced = attempt(RePin::Confirmed).unwrap();
        assert_eq!(replaced.replaced, Some(old.key()));
        assert_eq!(
            (replaced.pinned.authority, replaced.pinned.serial),
            (new.key(), 1),
            "the new key starts its own count"
        );
        // Confirmation does not stand in for the code.
        let wrong_code = enrol(Some(&pinned), &new.signed(1), &old.code(), &old.lead(), RePin::Confirmed);
        assert_eq!(wrong_code, Err(CODE_MISMATCH));
    }

    #[test]
    fn adr_0015_enrolling_again_under_the_same_key_never_goes_back_to_an_older_directory() {
        let org = org(116);
        let pinned = org.pinned(4);
        let again = |serial| enrol(Some(&pinned), &org.signed(serial), &org.code(), &org.lead(), RePin::Confirmed);

        assert_eq!(again(3).map(|_| ()), Err(directory::ROLLED_BACK), "confirmation does not allow a rollback");
        assert_eq!(again(4).map(|enrolled| enrolled.replaced), Ok(None));
        assert_eq!(again(5).map(|enrolled| enrolled.pinned.serial), Ok(5));
    }

    #[test]
    fn adr_0015_a_pc_enrols_only_into_a_directory_that_lists_it_as_active() {
        let mut org = org(117);
        let signed = org.signed(1);
        let stranger = DevicePublic { device_id: id(999), ..org.lead() };
        assert_eq!(enrol(None, &signed, &org.code(), &stranger, RePin::Refuse), Err(NOT_LISTED));
        org.directory.devices[1].status = DeviceStatus::Inactive;
        assert_eq!(enrol(None, &org.signed(2), &org.code(), &org.lead(), RePin::Refuse), Err(NOT_LISTED));
    }

    #[test]
    fn adr_0039_a_pc_refuses_a_directory_that_lists_its_id_with_a_key_that_is_not_its_own() {
        let org = org(122);
        let me = org.lead();
        let thief = DeviceIdentity::generate(id(LEAD_PC), &SeededEntropy::new(123)).unwrap().public().unwrap();
        for swapped in [
            DevicePublic { x25519_public: thief.x25519_public, ..me },
            DevicePublic { ed25519_public: thief.ed25519_public, ..me },
        ] {
            let mut listed = Org { directory: org.directory.clone(), ..self::org(122) };
            listed.directory.devices[1].device = swapped;
            let refused = enrol(None, &listed.signed(1), &org.code(), &me, RePin::Refuse);
            assert_eq!(refused, Err(NOT_LISTED));
        }
        assert!(enrol(None, &org.signed(1), &org.code(), &me, RePin::Refuse).is_ok());
    }

    #[test]
    fn a_newer_directory_may_change_only_the_status_of_a_listed_entry() {
        let mut org = org(121);
        let pinned = org.pinned(1);
        org.directory.devices[1].status = DeviceStatus::Inactive;
        assert!(adopt(&pinned, &org.signed(2)).is_ok(), "a removed PC stays listed, inactive");
        org.directory.devices[1].role = Role::BidManager;
        assert_eq!(adopt(&pinned, &org.signed(3)), Err(ENTRY_CHANGED), "a role change is a new entry");
        org.directory.devices[1].role = Role::DepartmentLead;
        org.directory.devices[1].key_id = id(4);
        assert_eq!(adopt(&pinned, &org.signed(3)), Err(ENTRY_CHANGED));
        org.directory.devices.truncate(1);
        assert_eq!(adopt(&pinned, &org.signed(3)), Err(ENTRY_CHANGED), "a listed PC is never dropped");
    }

    /// Finding 8 of the second review: `open` reads an author's office from the directory in
    /// force, so a PC that took a changed entry would judge that PC's past events apart from
    /// every other PC. Enrolling again and re-pinning refuse it as `adopt` does.
    #[test]
    fn enrolling_again_or_re_pinning_never_takes_a_directory_that_changes_a_listed_entry() {
        let mut org = org(130);
        let pinned = org.pinned(1);
        org.directory.devices[1].role = Role::BidManager;
        let changed = org.signed(2);
        assert_eq!(adopt(&pinned, &changed).map(|_| ()), Err(ENTRY_CHANGED), "adopt refuses it");
        let again = enrol(Some(&pinned), &changed, &org.code(), &org.lead(), RePin::Refuse);
        assert_eq!(again.map(|_| ()), Err(ENTRY_CHANGED), "and so does enrolling again under the pinned key");
        org.directory.devices[1].role = Role::DepartmentLead;
        let mut new = replacement(&org, 131);
        let kept = enrol(Some(&pinned), &new.signed(1), &new.code(), &org.lead(), RePin::Confirmed);
        assert!(kept.is_ok(), "a re-pin that keeps every entry is taken");
        new.directory.devices[1].role = Role::BidManager;
        let moved = enrol(Some(&pinned), &new.signed(1), &new.code(), &org.lead(), RePin::Confirmed);
        assert_eq!(moved.map(|_| ()), Err(ENTRY_CHANGED), "a re-pin that relists the lead's PC is not");
    }

    /// A stolen Authority PC still signs directories under the pinned key. If it could list a
    /// recovery key of its own, it could attest its own take-over and every PC would follow it.
    #[test]
    fn uc_13_no_directory_after_the_pin_changes_the_recovery_key_even_under_the_pinned_key() {
        let mut org = org(132);
        let pinned = org.pinned(1);
        let thiefs_kit = RecoveryKey::generate(&SeededEntropy::new(133)).unwrap().public().unwrap();
        let kept = org.directory.recovery_public;
        org.directory.recovery_public = thiefs_kit;
        assert_eq!(adopt(&pinned, &org.signed(2)).map(|_| ()), Err(RECOVERY_KEY_CHANGED), "adopt refuses it");
        let again = enrol(Some(&pinned), &org.signed(2), &org.code(), &org.lead(), RePin::Refuse);
        assert_eq!(again.map(|_| ()), Err(RECOVERY_KEY_CHANGED), "and so does enrolling again");
        org.directory.recovery_public = kept;
        let mut new = replacement(&org, 134);
        new.directory.recovery_public = thiefs_kit;
        let re_pin = enrol(Some(&pinned), &new.signed(1), &new.code(), &org.lead(), RePin::Confirmed);
        assert_eq!(re_pin.map(|_| ()), Err(RECOVERY_KEY_CHANGED), "and a confirmed re-pin");
        assert!(adopt(&pinned, &org.signed(2)).is_ok(), "the same kit is taken");
    }

    /// A stolen Authority PC can sign any directory. Only the current kit can attest a change
    /// of the recovery key, so two share holders can replace an exposed kit and a thief cannot.
    #[test]
    fn uc_13_a_directory_changes_the_recovery_key_only_when_the_current_kit_attests_the_change() {
        let entropy = SeededEntropy::new(140);
        let mut org = org(140);
        let recovery = RecoveryKey::generate(&entropy).unwrap();
        org.directory.recovery_public = recovery.public().unwrap();
        let pinned = org.pinned(1);
        let previous = org.directory.recovery_public;
        let next_kit = RecoveryKey::generate(&SeededEntropy::new(141)).unwrap();
        let next = next_kit.public().unwrap();
        org.directory.recovery_public = next;
        assert_eq!(adopt(&pinned, &org.signed(2)).map(|_| ()), Err(RECOVERY_KEY_CHANGED), "no attestation");

        org.directory.earlier_attested = Some(EarlierAttested::by(&next_kit, org.directory.org_id, []));
        org.directory.recovery_change = Some(RecoveryChange {
            previous,
            signature: recovery.attest_key_change(org.directory.org_id, &previous, &next),
        });
        let (changed, verified) = adopt(&pinned, &org.signed(2)).expect("the current kit attested the change");
        assert_eq!(verified.recovery_public(), next);

        org.directory.recovery_change = Some(RecoveryChange {
            previous,
            signature: RecoveryKey::generate(&SeededEntropy::new(142)).unwrap().attest_key_change(
                org.directory.org_id,
                &previous,
                &next,
            ),
        });
        assert_eq!(adopt(&pinned, &org.signed(2)).map(|_| ()), Err(RECOVERY_KEY_CHANGED), "another kit's word");

        org.directory.recovery_public = next;
        org.directory.recovery_change = Some(RecoveryChange {
            previous,
            signature: recovery.attest_key_change(org.directory.org_id, &previous, &next),
        });
        let (kept, verified) = adopt(&changed, &org.signed(3)).expect("a later directory may keep the change");
        assert_eq!((kept.serial, verified.recovery_public()), (3, next));
    }

    /// A thief with the Authority's PC can sign a directory, but not the word of the kit on what the earlier ones attested.
    #[test]
    fn adr_0091_a_later_directory_never_changes_the_list_of_earlier_attestations_under_the_same_kit() {
        let mut org = org(160);
        let [first, second] = [161, 162].map(|seed| RecoveryKey::generate(&SeededEntropy::new(seed)).unwrap());
        let (org_id, previous, next) = (org.directory.org_id, first.public().unwrap(), second.public().unwrap());
        let list = |kit: &RecoveryKey, events: &[u8]| {
            Some(EarlierAttested::by(kit, org_id, events.iter().map(|n| EventId::from_bytes([*n; 32]))))
        };
        org.directory.recovery_public = previous;
        let before = org.pinned(1);
        org.directory.recovery_public = next;
        org.directory.recovery_change =
            Some(RecoveryChange { previous, signature: first.attest_key_change(org_id, &previous, &next) });
        org.directory.earlier_attested = list(&second, &[1, 2]);
        let (changed, _) = adopt(&before, &org.signed(2)).expect("the list comes with the new kit");
        assert!(adopt(&changed, &org.signed(3)).is_ok(), "a later directory carries it on");
        let refused = |org: &Org| adopt(&changed, &org.signed(3)).map(|_| ());
        for (list, why) in [(list(&second, &[1]), "shorter"), (list(&second, &[1, 2, 3]), "longer")] {
            org.directory.earlier_attested = list;
            assert_eq!(refused(&org), Err(EARLIER_ATTESTED_CHANGED), "{why}");
        }
        org.directory.earlier_attested = list(&second, &[1, 2]);
        // An attestation counts only for a kit that the directory names, so without its history the list is worth nothing.
        let other = RecoveryKey::generate(&SeededEntropy::new(163)).unwrap().public().unwrap();
        org.directory.recovery_change =
            Some(RecoveryChange { previous: other, signature: first.attest_key_change(org_id, &other, &next) });
        assert_eq!(refused(&org), Err(EARLIER_ATTESTED_CHANGED), "another history");
        org.directory.recovery_change = None;
        org.directory.earlier_attested = None;
        assert_eq!(refused(&org), Err(EARLIER_ATTESTED_CHANGED), "neither the history nor the list");
    }

    /// Only the newest directory reaches a PC. One that missed two changes follows both, and each needs its own kit's word.
    #[test]
    fn uc_13_a_pc_that_missed_two_changes_of_the_recovery_key_follows_both() {
        let mut org = org(150);
        let kits: Vec<RecoveryKey> =
            (151..155).map(|seed| RecoveryKey::generate(&SeededEntropy::new(seed)).unwrap()).collect();
        let public = |n: usize| kits[n].public().unwrap();
        let org_id = org.directory.org_id;
        let change = |from: usize, to: usize, by: usize| RecoveryChange {
            previous: public(from),
            signature: kits[by].attest_key_change(org_id, &public(from), &public(to)),
        };
        org.directory.recovery_public = public(0);
        let pinned = org.pinned(1);
        org.directory.recovery_public = public(2);
        org.directory.recovery_change = Some(change(1, 2, 1));
        org.directory.earlier_attested = Some(EarlierAttested::by(&kits[2], org_id, []));
        assert_eq!(
            adopt(&pinned, &org.signed(2)).map(|_| ()),
            Err(RECOVERY_KEY_CHANGED),
            "the first change is missing"
        );
        for (earlier, why) in [(change(0, 1, 3), "another kit's word"), (change(0, 3, 0), "a word on another kit")] {
            org.directory.earlier_recovery_changes = vec![earlier];
            assert_eq!(adopt(&pinned, &org.signed(2)).map(|_| ()), Err(RECOVERY_KEY_CHANGED), "{why}");
        }
        org.directory.earlier_recovery_changes = vec![change(0, 1, 0)];
        let (at_the_third, verified) = adopt(&pinned, &org.signed(2)).expect("each kit attested the next");
        assert_eq!(verified.recovery_public(), public(2));

        // The next change carries on every kit before it. What one of them attested counts only while it is named.
        org.directory.recovery_public = public(3);
        org.directory.recovery_change = Some(change(2, 3, 2));
        org.directory.earlier_attested = Some(EarlierAttested::by(&kits[3], org_id, []));
        for (earlier, why) in [
            (vec![change(1, 2, 1)], "the first kit was left out"),
            (vec![change(3, 1, 3), change(1, 2, 1)], "another kit in its place"),
            (vec![change(0, 1, 0), change(1, 2, 1), change(3, 2, 3)], "a kit that was never in force"),
        ] {
            org.directory.earlier_recovery_changes = earlier;
            assert_eq!(adopt(&at_the_third, &org.signed(3)).map(|_| ()), Err(RECOVERY_KEY_CHANGED), "{why}");
        }
        org.directory.earlier_recovery_changes = vec![change(0, 1, 0), change(1, 2, 1)];
        let (_, verified) = adopt(&at_the_third, &org.signed(3)).expect("nothing was left out");
        assert_eq!(verified.recovery_public(), public(3));
    }

    #[test]
    fn adr_0016_a_newer_directory_is_adopted_only_under_the_pinned_key_and_never_an_older_one() {
        let org = org(118);
        let pinned = org.pinned(4);

        let (next, verified) = adopt(&pinned, &org.signed(7)).unwrap();
        assert_eq!((next.serial, verified.serial(), next.authority), (7, 7, org.key()));
        assert_eq!(adopt(&pinned, &org.signed(3)), Err(directory::ROLLED_BACK));
        assert_eq!(adopt(&next, &org.signed(4)), Err(directory::ROLLED_BACK), "the one it held before");

        // A host signs a higher serial with a key of its own, and names itself the Authority.
        let host = self::org(119);
        assert_eq!(adopt(&pinned, &host.signed(99)), Err(directory::BAD_SIGNATURE));
        // The pinned Authority's key over another organisation's list.
        let mut elsewhere = org.directory.clone();
        elsewhere.org_id = id(72);
        elsewhere.serial = 9;
        let foreign = directory::sign(&elsewhere, &org.authority, kotev_domain::org::Package::Core).unwrap();
        assert_eq!(adopt(&pinned, &foreign), Err(WRONG_ORGANISATION));
    }

    #[test]
    fn a_stored_directory_is_checked_again_under_the_pin_before_use() {
        let org = org(120);
        let pinned = org.pinned(4);
        let host = self::org(121);
        // Someone with the database key swaps the stored bytes, or lowers the directory.
        let swapped = Pinned { directory: host.signed(9), ..pinned.clone() };
        assert_eq!(current(&swapped), Err(directory::BAD_SIGNATURE));
        let lowered = Pinned { directory: org.signed(3), ..pinned.clone() };
        assert_eq!(current(&lowered), Err(directory::ROLLED_BACK));
        assert_eq!(current(&pinned).map(|d| d.serial()), Ok(4));
    }

    #[test]
    fn a_memory_pin_store_keeps_the_last_pin() {
        let org = org(122);
        let store = MemoryPinStore::default();
        assert_eq!(store.pinned(), Ok(None));
        store.pin(&org.pinned(1)).unwrap();
        store.pin(&org.pinned(2)).unwrap();
        assert_eq!(store.pinned().map(|pinned| pinned.map(|p| p.serial)), Ok(Some(2)));
    }
}
