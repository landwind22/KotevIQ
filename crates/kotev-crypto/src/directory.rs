//! The signed device directory: which PCs belong to an organisation, on the Authority's word.
//!
//! A tender key is sealed to whatever public key the directory lists for a device. So the
//! directory is the root of "KotevIQ cannot read it": if a Work Pack host could add a device
//! of its own, the next rotation would hand it the key. This directory is signed by the
//! Authority's device key, and a PC accepts it only when it verifies against the Authority
//! key that PC has pinned.
//!
//! ```json
//! {"v":1,
//!  "directory":{"org_id":"…","serial":7,"recovery_public":{"agreement":"base64","attesting":"base64"},
//!    "devices":[{"device":{"device_id":"…","ed25519_public":"base64","x25519_public":"base64"},
//!                "key_id":"…","role":"authority","status":"active"}]},
//!  "signature":"base64(Ed25519 by the Authority's device)"}
//! ```
//!
//! # The rules
//!
//! - The signature is the Authority's, over a [`Framed`] message of every field.
//! - The serial only increases. A PC remembers the highest serial it has accepted and passes
//!   it as `min_serial`, so an old list that still names a revoked device as active is refused.
//! - No device ID, signing key or agreement key is listed twice, and no key ID has two active
//!   devices (C-02).
//! - The active devices are no more than the licence package has keys (C-01). The Authority's
//!   PC checks its own package before it signs. A directory does not name its package, so
//!   every other PC holds it to the largest package there is.
//! - Exactly one active entry has the Authority role, and its signing key is the key the
//!   directory was verified with. A list in which the Authority is someone else is refused.
//! - Devices are listed in order of device ID and the file has one byte form.
//!
//! A device that is revoked, suspended or replaced stays in the list as `inactive`. It gets
//! no new keys. Its public keys and its place on the roster are still needed, to verify and
//! replay the events it wrote before. It stops writing when a rotation in the tender's own
//! stream removes it ([`crate::rotation`]).
//!
//! # Pinning is the caller's job
//!
//! This module checks a directory against an Authority key. It does not decide which key
//! that is. A PC pins the Authority key once, when its key holder confirms the key's short
//! code ([`VerifyingKey::fingerprint_code`]) with the Authority in person or by phone. That
//! rule is [`crate::enrolment`]. A PC that takes the Authority key from the Work Pack host
//! without such a check is trusting the host with every tender key.

use std::collections::BTreeSet;

use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use kotev_domain::ids::{Attestation, DeviceId, EventId, KeyId, OrgId};
use kotev_domain::org::{Package, Role};
use serde::{Deserialize, Serialize};

use crate::device::{DeviceDirectory, DeviceIdentity, DevicePublic, Offices};
use crate::framing::Framed;
use crate::recovery::{RecoveryKey, RecoveryPublic};
use crate::signature::{Signature, VerifyingKey};

/// The largest directory this build writes or reads. One entry is about 350 bytes.
pub const MAX_DIRECTORY_BYTES: usize = 64 * 1024;

/// The most events that [`EarlierAttested`] names: half of the directory. Two people type their shares for each one.
pub const MAX_EARLIER_ATTESTED: usize = 500;

const FORMAT_VERSION: u16 = 1;
const SIGNATURE_DOMAIN: &str = "KotevIQ/device-directory/signature/v1";

/// The directory is larger than [`MAX_DIRECTORY_BYTES`]. Nothing was parsed.
pub const TOO_LARGE: PortError = PortError::new(PortErrorKind::Invalid, "directory too large");
/// The bytes are not a directory: wrong JSON, an unknown field, or a field of the wrong shape.
pub const MALFORMED: PortError = PortError::new(PortErrorKind::Corrupt, "directory malformed");
/// The bytes parse as a directory but are not its one byte form, or its devices are out of order.
pub const NOT_CANONICAL: PortError = PortError::new(PortErrorKind::Corrupt, "directory not canonical");
/// The directory was written in a format version this build does not know. Update the app.
pub const UNKNOWN_VERSION: PortError = PortError::new(PortErrorKind::Invalid, "directory format version unknown");
/// The directory was not signed by the Authority key it was checked against.
pub const BAD_SIGNATURE: PortError = PortError::new(PortErrorKind::Corrupt, "directory signature");
/// The directory is genuine and older than one this PC has already accepted.
pub const ROLLED_BACK: PortError = PortError::new(PortErrorKind::Denied, "directory older than the one already seen");
/// A device ID or a public key is listed twice, or one key ID has two active devices.
pub const DUPLICATE: PortError = PortError::new(PortErrorKind::Corrupt, "directory lists a device or key twice");
/// The list has more active devices than the licence package has keys (C-01).
pub const OVER_PACKAGE: PortError =
    PortError::new(PortErrorKind::Denied, "directory lists more active devices than the licence package has keys");
/// The list does not name exactly one active Authority whose signing key is the one that signed it.
pub const AUTHORITY_MISMATCH: PortError = PortError::new(PortErrorKind::Corrupt, "directory authority entry");

/// The list of what earlier kits attested is empty, too long or out of order, or the kit in force did not sign it.
pub const BAD_EARLIER_ATTESTED: PortError = PortError::new(PortErrorKind::Corrupt, "directory earlier attestations");

/// Whether a listed device takes part now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceStatus {
    /// The device may write and receives every new content key.
    Active,
    /// The device receives no new key. It stays listed so that the events it wrote earlier
    /// still verify and replay.
    Inactive,
}

/// One registered PC: its public keys, the key it is bound to, and that key's role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DirectoryEntry {
    /// The PC's ID and public keys.
    pub device: DevicePublic,
    /// The licence key the PC is bound to.
    pub key_id: KeyId,
    /// What that key lets its holder do.
    pub role: Role,
    /// Whether the PC takes part now.
    pub status: DeviceStatus,
}

/// The content the Authority signs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Directory {
    /// The organisation the devices belong to.
    pub org_id: OrgId,
    /// Counts up by at least one with every change. A PC never accepts a lower one than it has seen.
    pub serial: u64,
    /// The public half of the recovery key, so that any PC can grant a tender key to its slot
    /// and check what it attests. A later directory may list another key only when
    /// [`Self::recovery_change`] carries the current kit's word on that change.
    pub recovery_public: RecoveryPublic,
    /// The current kit's word that [`Self::recovery_public`] replaces the previous key.
    /// Later directories keep it, so a PC that missed the change serial can still adopt.
    /// Left out of the JSON when absent, so a directory signed before this field existed
    /// stays canonical.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery_change: Option<RecoveryChange>,
    /// The changes before that one, oldest first, so a PC that missed several can follow them all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub earlier_recovery_changes: Vec<RecoveryChange>,
    /// What earlier kits attested. The attestation of a kit that is no longer in force counts only for these events
    /// (ADR-0091). It is there exactly when [`Self::recovery_change`] is, also when it names no event, so nobody can
    /// leave it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub earlier_attested: Option<EarlierAttested>,
    /// Every device ever registered. [`sign`] puts them in order of device ID.
    pub devices: Vec<DirectoryEntry>,
}

/// The previous recovery key and the current kit's signature over the change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecoveryChange {
    /// The recovery key this directory replaces.
    pub previous: RecoveryPublic,
    /// The previous kit's signature over the organisation, the previous key and the new key.
    pub signature: Signature,
}

/// The take-overs and early deletions that earlier kits attested, on the word of the kit in force. Whoever saw two sheets
/// of an earlier kit can attest any event with them, so that attestation alone says nothing any more.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EarlierAttested {
    /// The events, in order and each once.
    pub events: Vec<EventId>,
    /// The signature of the kit in force over the organisation and the events.
    pub signature: Signature,
}

impl EarlierAttested {
    /// The word of `kit` on the first [`MAX_EARLIER_ATTESTED`] of `events`.
    pub fn by(kit: &RecoveryKey, org_id: OrgId, events: impl IntoIterator<Item = EventId>) -> Self {
        let mut first = BTreeSet::new();
        for event_id in events {
            if first.len() < MAX_EARLIER_ATTESTED {
                first.insert(event_id);
            }
        }
        let events: Vec<EventId> = first.into_iter().collect();
        Self { signature: kit.attest_earlier(org_id, &events), events }
    }

    fn holds(&self, org_id: OrgId, kit: &RecoveryPublic) -> bool {
        self.events.len() <= MAX_EARLIER_ATTESTED
            && self.events.is_sorted_by(|a, b| a < b)
            && kit.attests_earlier(org_id, &self.events, &self.signature)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    v: u16,
    directory: Directory,
    signature: Signature,
}

fn signed_message(directory: &Directory) -> Framed {
    let count = u64::try_from(directory.devices.len()).unwrap_or(u64::MAX);
    let mut fields: Vec<Vec<u8>> = vec![
        FORMAT_VERSION.to_be_bytes().to_vec(),
        directory.org_id.get().get().into_bytes().to_vec(),
        directory.serial.to_be_bytes().to_vec(),
        directory.recovery_public.agreement().to_bytes().to_vec(),
        directory.recovery_public.attesting().to_bytes().to_vec(),
        recovery_change_bytes(directory),
        count.to_be_bytes().to_vec(),
    ];
    for entry in &directory.devices {
        // Exhaustive matches: a new role or status cannot be added without deciding its signed form.
        let role = match entry.role {
            Role::Authority => 1u8,
            Role::BidManager => 2,
            Role::DepartmentLead => 3,
        };
        let status = match entry.status {
            DeviceStatus::Active => 1u8,
            DeviceStatus::Inactive => 2,
        };
        fields.extend([
            entry.device.device_id.get().get().into_bytes().to_vec(),
            entry.device.ed25519_public.to_bytes().to_vec(),
            entry.device.x25519_public.to_bytes().to_vec(),
            entry.key_id.get().get().into_bytes().to_vec(),
            vec![role, status],
        ]);
    }
    // After the counted devices, and only when there is one, so a directory from before this field keeps its signature.
    fields.extend(directory.earlier_attested.iter().map(|earlier| {
        let events = earlier.events.iter().flat_map(|event_id| event_id.to_bytes());
        earlier.signature.to_bytes().into_iter().chain(events).collect()
    }));
    let fields: Vec<&[u8]> = fields.iter().map(Vec::as_slice).collect();
    Framed::new(SIGNATURE_DOMAIN, &fields)
}

/// The signed form of the recovery-key changes: whether there is a last one, that one, and then the earlier ones.
/// Each has the same length, so no two lists share a form, and adding or stripping a JSON field changes the
/// Authority's signature.
fn recovery_change_bytes(directory: &Directory) -> Vec<u8> {
    let mut bytes = vec![u8::from(directory.recovery_change.is_some())];
    for change in directory.recovery_change.iter().chain(&directory.earlier_recovery_changes) {
        bytes.extend_from_slice(&change.previous.agreement().to_bytes());
        bytes.extend_from_slice(&change.previous.attesting().to_bytes());
        bytes.extend_from_slice(&change.signature.to_bytes());
    }
    bytes
}

/// The rules about the list itself. The Authority's PC checks them before it signs, and
/// every PC checks them again after the signature, so neither can be made to accept a list
/// the other would refuse.
fn check(directory: &Directory, authority: &VerifyingKey) -> PortResult<()> {
    let devices = &directory.devices;
    let active = || devices.iter().filter(|entry| entry.status == DeviceStatus::Active);
    let all_distinct = devices.iter().map(|e| e.device.device_id).collect::<BTreeSet<_>>().len() == devices.len()
        && devices.iter().map(|e| e.device.ed25519_public.to_bytes()).collect::<BTreeSet<_>>().len() == devices.len()
        && devices.iter().map(|e| e.device.x25519_public.to_bytes()).collect::<BTreeSet<_>>().len() == devices.len()
        && active().map(|e| e.key_id).collect::<BTreeSet<_>>().len() == active().count();
    if !all_distinct {
        return Err(DUPLICATE);
    }
    if active().count() > Package::Extended.key_limit() {
        return Err(OVER_PACKAGE);
    }
    let listed = match &directory.earlier_attested {
        Some(earlier) => {
            directory.recovery_change.is_some() && earlier.holds(directory.org_id, &directory.recovery_public)
        }
        // Earlier changes with no last one would let a PC follow them and never miss the list.
        None => directory.recovery_change.is_none() && directory.earlier_recovery_changes.is_empty(),
    };
    if !listed {
        return Err(BAD_EARLIER_ATTESTED);
    }
    let mut authorities = active().filter(|entry| entry.role == Role::Authority);
    match (authorities.next(), authorities.next()) {
        (Some(entry), None) if entry.device.ed25519_public == *authority => Ok(()),
        _ => Err(AUTHORITY_MISMATCH),
    }
}

/// Signs a directory on the Authority's PC.
///
/// The devices are put in order of device ID. A list that breaks a rule of this module is
/// refused here with the constant [`verify`] would give, so the Authority cannot publish a
/// directory its own team would reject.
///
/// `package` is the organisation's licence package. A list with more active devices than
/// that package has keys is refused with [`OVER_PACKAGE`]: each active device is one key
/// (C-02), so this is where the key limit (C-01) reaches the PCs that receive tender keys.
pub fn sign(directory: &Directory, authority: &DeviceIdentity, package: Package) -> PortResult<Vec<u8>> {
    let mut directory = directory.clone();
    directory.devices.sort_by_key(|entry| entry.device.device_id);
    check(&directory, &authority.signing().verifying_key())?;
    let active = directory.devices.iter().filter(|entry| entry.status == DeviceStatus::Active).count();
    if active > package.key_limit() {
        return Err(OVER_PACKAGE);
    }
    let signature = authority.sign(&signed_message(&directory));
    let bytes = serde_json::to_vec(&Wire { v: FORMAT_VERSION, directory, signature }).map_err(|_| MALFORMED)?;
    if bytes.len() > MAX_DIRECTORY_BYTES {
        return Err(TOO_LARGE);
    }
    Ok(bytes)
}

/// Checks a directory against the pinned Authority key.
///
/// `min_serial` is the highest serial this PC has accepted so far, or 0 for its first.
/// A directory with the same serial is accepted again. A lower one is a rollback.
pub fn verify(bytes: &[u8], authority: &VerifyingKey, min_serial: u64) -> PortResult<VerifiedDirectory> {
    if bytes.len() > MAX_DIRECTORY_BYTES {
        return Err(TOO_LARGE);
    }
    let wire: Wire = serde_json::from_slice(bytes).map_err(|_| MALFORMED)?;
    let in_order = wire.directory.devices.is_sorted_by_key(|entry| entry.device.device_id);
    if !in_order || serde_json::to_vec(&wire).ok().as_deref() != Some(bytes) {
        return Err(NOT_CANONICAL);
    }
    if wire.v != FORMAT_VERSION {
        return Err(UNKNOWN_VERSION);
    }
    authority.verify(&signed_message(&wire.directory), &wire.signature).map_err(|_| BAD_SIGNATURE)?;
    if wire.directory.serial < min_serial {
        return Err(ROLLED_BACK);
    }
    check(&wire.directory, authority)?;
    Ok(VerifiedDirectory(wire.directory))
}

/// The signing key a directory names for its active Authority, read before any check.
///
/// This is a claim by whoever supplied the bytes. It is only good for comparing with a code
/// the key holder confirmed out of band ([`crate::enrolment::enrol`]), and then for [`verify`].
pub fn claimed_authority(bytes: &[u8]) -> PortResult<VerifyingKey> {
    if bytes.len() > MAX_DIRECTORY_BYTES {
        return Err(TOO_LARGE);
    }
    let wire: Wire = serde_json::from_slice(bytes).map_err(|_| MALFORMED)?;
    let mut authorities = wire
        .directory
        .devices
        .iter()
        .filter(|entry| entry.status == DeviceStatus::Active && entry.role == Role::Authority);
    match (authorities.next(), authorities.next()) {
        (Some(entry), None) => Ok(entry.device.ed25519_public),
        _ => Err(AUTHORITY_MISMATCH),
    }
}

/// A directory that carried the Authority's signature and obeyed every rule of this module.
/// Only [`verify`] makes one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedDirectory(Directory);

impl VerifiedDirectory {
    /// The organisation the directory belongs to.
    pub const fn org_id(&self) -> OrgId {
        self.0.org_id
    }

    /// The serial to remember and pass to the next [`verify`] as `min_serial`.
    pub const fn serial(&self) -> u64 {
        self.0.serial
    }

    /// The recovery slot to grant every content key to, and the key its attestations verify under.
    pub const fn recovery_public(&self) -> RecoveryPublic {
        self.0.recovery_public
    }

    /// The current kit's word on the last recovery-key change, when this directory still carries it.
    pub const fn recovery_change(&self) -> Option<RecoveryChange> {
        self.0.recovery_change
    }

    /// Every recovery-key change this directory carries, oldest first.
    pub fn recovery_changes(&self) -> Vec<RecoveryChange> {
        self.0.earlier_recovery_changes.iter().copied().chain(self.0.recovery_change).collect()
    }

    /// What earlier kits attested, for the next directory to carry on.
    pub const fn earlier_attested(&self) -> Option<&EarlierAttested> {
        self.0.earlier_attested.as_ref()
    }

    /// Whether this directory carries on the recovery-key changes of `held`, and each recovery key from the one that
    /// `held` lists to the one now listed attested the next.
    pub(crate) fn follows_from(&self, held: &Self) -> bool {
        let changes = self.recovery_changes();
        let Some(missed) = changes.strip_prefix(held.recovery_changes().as_slice()) else { return false };
        if missed.first().is_none_or(|change| change.previous != held.recovery_public()) {
            return false;
        }
        let next = missed.iter().skip(1).map(|change| change.previous).chain([self.recovery_public()]);
        missed
            .iter()
            .zip(next)
            .all(|(change, next)| change.previous.attests_key_change(self.org_id(), &next, &change.signature))
    }

    /// Every listed device, active or not, in order of device ID.
    pub fn entries(&self) -> &[DirectoryEntry] {
        &self.0.devices
    }

    /// The devices that receive a new content key: the active ones.
    pub fn active_devices(&self) -> Vec<DevicePublic> {
        self.active().map(|entry| entry.device).collect()
    }

    /// Whether this device is listed as taking part now.
    pub fn is_active(&self, device_id: DeviceId) -> bool {
        self.active().any(|entry| entry.device.device_id == device_id)
    }

    /// The Authority's PC. `None` cannot happen in a verified directory; it is an `Option`
    /// so that no caller needs a panic path.
    pub fn authority_device(&self) -> Option<DeviceId> {
        self.active().find(|entry| entry.role == Role::Authority).map(|entry| entry.device.device_id)
    }

    fn active(&self) -> impl Iterator<Item = &DirectoryEntry> {
        self.0.devices.iter().filter(|entry| entry.status == DeviceStatus::Active)
    }
}

/// Looks a device up for signature checks. An inactive device is found too, because the
/// events it wrote while it was active must still verify.
impl DeviceDirectory for VerifiedDirectory {
    fn device(&self, device_id: DeviceId) -> PortResult<Option<DevicePublic>> {
        self.0.devices.device(device_id)
    }
}

impl Offices for VerifiedDirectory {
    fn office(&self, device_id: DeviceId) -> PortResult<Option<(KeyId, Role)>> {
        self.0.devices.office(device_id)
    }

    /// An event on the list counts whatever its envelope carries. Its author can sign the same event again without the
    /// attestation, so a thief with an Authority's PC could otherwise take the word of the kit off it in the Work Pack.
    fn attested(&self, event_id: EventId, attached: Option<Attestation>) -> Option<Attestation> {
        if let Some(word) = attached.filter(|word| self.0.recovery_public.attests(event_id, word)) {
            return Some(word);
        }
        let earlier = self.earlier_attested()?;
        earlier.events.binary_search(&event_id).ok()?;
        Some(attached.unwrap_or(Attestation::from_bytes(earlier.signature.to_bytes())))
    }
}

/// A list of entries, as a signed directory holds them, is a directory.
impl DeviceDirectory for [DirectoryEntry] {
    fn device(&self, device_id: DeviceId) -> PortResult<Option<DevicePublic>> {
        Ok(self.iter().find(|entry| entry.device.device_id == device_id).map(|entry| entry.device))
    }
}

impl Offices for [DirectoryEntry] {
    fn office(&self, device_id: DeviceId) -> PortResult<Option<(KeyId, Role)>> {
        Ok(self.iter().find(|entry| entry.device.device_id == device_id).map(|entry| (entry.key_id, entry.role)))
    }
}

#[cfg(test)]
mod tests {
    use kotev_testkit::fixtures::id;
    use proptest::prelude::*;

    use super::*;
    use crate::entropy::SeededEntropy;
    use crate::recovery::RecoveryKey;

    /// An organisation with an Authority, a Bid Manager and one department lead.
    struct Org {
        authority: DeviceIdentity,
        bid_manager: DeviceIdentity,
        lead: DeviceIdentity,
        directory: Directory,
    }

    /// A named change to a directory before it is signed.
    type Change<'a> = (&'static str, &'a dyn Fn(&mut Directory));

    fn entry(device: &DeviceIdentity, key: u64, role: Role) -> DirectoryEntry {
        DirectoryEntry { device: device.public().unwrap(), key_id: id(key), role, status: DeviceStatus::Active }
    }

    fn org() -> Org {
        let entropy = SeededEntropy::new(100);
        let authority = DeviceIdentity::generate(id(101), &entropy).unwrap();
        let bid_manager = DeviceIdentity::generate(id(102), &entropy).unwrap();
        let lead = DeviceIdentity::generate(id(103), &entropy).unwrap();
        let directory = Directory {
            org_id: id(71),
            serial: 1,
            recovery_public: RecoveryKey::generate(&entropy).unwrap().public().unwrap(),
            recovery_change: None,
            earlier_recovery_changes: Vec::new(),
            earlier_attested: None,
            devices: vec![
                entry(&authority, 1, Role::Authority),
                entry(&bid_manager, 2, Role::BidManager),
                entry(&lead, 3, Role::DepartmentLead),
            ],
        };
        Org { authority, bid_manager, lead, directory }
    }

    impl Org {
        fn authority_key(&self) -> VerifyingKey {
            self.authority.public().unwrap().ed25519_public
        }

        fn signed(&self) -> Vec<u8> {
            sign(&self.directory, &self.authority, Package::Core).unwrap()
        }

        /// What a faulty or hostile signer could publish: any list, signed as it stands.
        fn signed_unchecked(directory: &Directory, signer: &DeviceIdentity) -> Vec<u8> {
            let signature = signer.sign(&signed_message(directory));
            serde_json::to_vec(&Wire { v: FORMAT_VERSION, directory: directory.clone(), signature }).unwrap()
        }

        fn verify(&self, bytes: &[u8]) -> PortResult<VerifiedDirectory> {
            verify(bytes, &self.authority_key(), 0)
        }
    }

    #[test]
    fn a_directory_signed_by_the_authority_verifies_and_answers_for_its_devices() {
        let org = org();
        let verified = org.verify(&org.signed()).unwrap();

        assert_eq!((verified.org_id(), verified.serial()), (id(71), 1));
        assert_eq!(verified.recovery_public(), org.directory.recovery_public);
        assert_eq!(verified.device(id(102)), Ok(Some(org.bid_manager.public().unwrap())));
        assert_eq!(verified.device(id(999)), Ok(None));
        assert_eq!(verified.active_devices().len(), 3);
        assert_eq!(verified.office(id(101)), Ok(Some((id(1), Role::Authority))));
        assert_eq!(verified.office(id(103)), Ok(Some((id(3), Role::DepartmentLead))));
        assert_eq!(verified.office(id(102)).unwrap().map(|(key, _)| key), Some(id(2)), "a key is bound to its own PC");
        assert_eq!(verified.office(id(999)), Ok(None));
    }

    #[test]
    fn a_directory_signed_by_anyone_but_the_authority_is_refused() {
        let org = org();
        // A registered team PC signs a list that is otherwise in order.
        let by_a_member = Org::signed_unchecked(&org.directory, &org.lead);
        assert_eq!(org.verify(&by_a_member), Err(BAD_SIGNATURE));

        // A host adds a device of its own and signs with that device's key.
        let host = DeviceIdentity::generate(id(666), &SeededEntropy::new(101)).unwrap();
        let mut with_host = org.directory.clone();
        with_host.devices.push(entry(&host, 9, Role::DepartmentLead));
        assert_eq!(org.verify(&Org::signed_unchecked(&with_host, &host)), Err(BAD_SIGNATURE));
        // The same list under the Authority's old signature.
        let mut wire: Wire = serde_json::from_slice(&org.signed()).unwrap();
        wire.directory = with_host;
        assert_eq!(org.verify(&serde_json::to_vec(&wire).unwrap()), Err(BAD_SIGNATURE));
    }

    #[test]
    fn a_directory_older_than_the_one_already_seen_is_refused() {
        let mut org = org();
        let first = org.signed();
        // The lead is revoked: serial 2 lists that PC as inactive.
        org.directory.serial = 2;
        org.directory.devices[2].status = DeviceStatus::Inactive;
        let second = org.signed();
        let seen = org.verify(&second).unwrap();
        assert_eq!(seen.active_devices().len(), 2);
        assert!(!seen.is_active(id(103)));

        // A host serves the old list again, in which the revoked PC is still active.
        assert_eq!(verify(&first, &org.authority_key(), seen.serial()), Err(ROLLED_BACK));
        assert_eq!(verify(&second, &org.authority_key(), seen.serial()).map(|d| d.serial()), Ok(2));
        // Without the remembered serial the old list would pass, and the revoked PC would get the next key.
        assert_eq!(verify(&first, &org.authority_key(), 0).map(|d| d.active_devices().len()), Ok(3));
    }

    #[test]
    fn an_inactive_device_is_still_found_for_checking_its_earlier_signatures() {
        let mut org = org();
        org.directory.devices[2].status = DeviceStatus::Inactive;
        let verified = org.verify(&org.signed()).unwrap();

        assert_eq!(verified.device(id(103)), Ok(Some(org.lead.public().unwrap())));
        assert!(!verified.active_devices().contains(&org.lead.public().unwrap()));
    }

    #[test]
    fn c_02_a_directory_that_lists_a_device_or_a_key_twice_is_refused() {
        let org = org();
        let another = DeviceIdentity::generate(id(104), &SeededEntropy::new(102)).unwrap();
        let cases: [Change<'_>; 4] = [
            ("the same device twice", &|directory| directory.devices.push(directory.devices[2])),
            ("two devices with one signing key", &|directory| {
                let mut copy = entry(&another, 4, Role::DepartmentLead);
                copy.device.ed25519_public = directory.devices[2].device.ed25519_public;
                directory.devices.push(copy);
            }),
            ("two devices with one agreement key", &|directory| {
                let mut copy = entry(&another, 4, Role::DepartmentLead);
                copy.device.x25519_public = directory.devices[2].device.x25519_public;
                directory.devices.push(copy);
            }),
            ("one key active on two PCs", &|directory| {
                directory.devices.push(entry(&another, 3, Role::DepartmentLead));
            }),
        ];
        for (case, change) in cases {
            let mut directory = org.directory.clone();
            change(&mut directory);
            assert_eq!(sign(&directory, &org.authority, Package::Core).map(|_| ()), Err(DUPLICATE), "{case}");
            assert_eq!(org.verify(&Org::signed_unchecked(&directory, &org.authority)), Err(DUPLICATE), "{case}");
        }
    }

    #[test]
    fn uc_16_a_key_handed_to_a_successor_pc_is_listed_once_as_active() {
        let mut org = org();
        let successor = DeviceIdentity::generate(id(104), &SeededEntropy::new(103)).unwrap();
        org.directory.devices[2].status = DeviceStatus::Inactive;
        org.directory.devices.push(entry(&successor, 3, Role::DepartmentLead));
        let verified = org.verify(&org.signed()).unwrap();

        assert_eq!(verified.office(id(104)), Ok(Some((id(3), Role::DepartmentLead))));
        assert!(verified.office(id(103)).unwrap().is_some(), "what the old PC wrote must still open");
        assert_eq!((verified.is_active(id(104)), verified.is_active(id(103))), (true, false));
        assert_eq!(verified.active_devices().len(), 3);
        assert_eq!(verified.authority_device(), Some(id(101)));
    }

    #[test]
    fn the_claimed_authority_is_the_key_of_the_one_active_authority_entry_and_proves_nothing() {
        let org = org();
        assert_eq!(claimed_authority(&org.signed()), Ok(org.authority_key()));

        // A host's own list claims the host's key. Only the out-of-band code tells them apart.
        let host = DeviceIdentity::generate(id(666), &SeededEntropy::new(105)).unwrap();
        let mut forged = org.directory.clone();
        forged.devices[0] = entry(&host, 1, Role::Authority);
        let bytes = Org::signed_unchecked(&forged, &host);
        assert_eq!(claimed_authority(&bytes), Ok(host.public().unwrap().ed25519_public));

        let mut none = org.directory.clone();
        none.devices[0].role = Role::BidManager;
        assert_eq!(claimed_authority(&Org::signed_unchecked(&none, &org.authority)), Err(AUTHORITY_MISMATCH));
        assert_eq!(claimed_authority(b"{}"), Err(MALFORMED));
        assert_eq!(claimed_authority(&vec![b' '; MAX_DIRECTORY_BYTES + 1]), Err(TOO_LARGE));
    }

    #[test]
    fn a_directory_whose_authority_entry_is_not_the_key_that_signed_it_is_refused() {
        let org = org();
        let cases: [Change<'_>; 4] = [
            ("the Authority entry carries another PC's signing key", &|directory| {
                directory.devices[0].device.ed25519_public = directory.devices[1].device.ed25519_public;
                directory.devices.remove(1);
            }),
            ("no Authority entry", &|directory| directory.devices[0].role = Role::BidManager),
            ("two active Authority entries", &|directory| directory.devices[1].role = Role::Authority),
            ("the Authority entry is inactive", &|directory| directory.devices[0].status = DeviceStatus::Inactive),
        ];
        for (case, change) in cases {
            let mut directory = org.directory.clone();
            change(&mut directory);
            assert_eq!(sign(&directory, &org.authority, Package::Core).map(|_| ()), Err(AUTHORITY_MISMATCH), "{case}");
            assert_eq!(
                org.verify(&Org::signed_unchecked(&directory, &org.authority)),
                Err(AUTHORITY_MISMATCH),
                "{case}"
            );
        }
        // A team PC that names itself the Authority and signs its own list: refused by a PC
        // that pinned the real Authority key, accepted only by one that pinned the wrong key.
        let mut coup = org.directory.clone();
        coup.devices[0].role = Role::DepartmentLead;
        coup.devices[2].role = Role::Authority;
        assert_eq!(org.verify(&Org::signed_unchecked(&coup, &org.lead)), Err(BAD_SIGNATURE));
    }

    /// Whoever saw two sheets of an earlier kit can attest any event with them. So those attestations count only for the
    /// events that the kit in force vouches for, and the Authority's PC cannot add one.
    #[test]
    fn adr_0091_an_attestation_of_an_earlier_kit_counts_only_for_the_events_the_kit_in_force_lists() {
        let mut org = org();
        let [earlier, now, stranger] =
            [104, 105, 106].map(|seed| RecoveryKey::generate(&SeededEntropy::new(seed)).unwrap());
        let org_id = org.directory.org_id;
        let (previous, public) = (earlier.public().unwrap(), now.public().unwrap());
        org.directory.recovery_public = public;
        org.directory.recovery_change =
            Some(RecoveryChange { previous, signature: earlier.attest_key_change(org_id, &previous, &public) });
        let names = |ns: &[u8]| -> BTreeSet<EventId> { ns.iter().map(|n| EventId::from_bytes([*n; 32])).collect() };
        let event = |n: u8| EventId::from_bytes([n; 32]);

        org.directory.earlier_attested = Some(EarlierAttested::by(&now, org_id, names(&[])));
        let none = org.verify(&org.signed()).unwrap();
        let word = |kit: &RecoveryKey, n: u8| Some(kit.attest(event(n)));
        assert_eq!(none.attested(event(1), word(&earlier, 1)), None, "the list names no event");
        org.directory.earlier_attested = Some(EarlierAttested::by(&now, org_id, names(&[3, 1])));
        let listed = org.verify(&org.signed()).unwrap();
        for (n, attached, counts, why) in [
            (1, word(&earlier, 1), true, "listed"),
            (3, word(&earlier, 3), true, "listed"),
            (3, None, true, "listed, and its author signed it again without the attestation"),
            (2, word(&earlier, 2), false, "attested with sheets of the earlier kit after the change"),
            (2, word(&now, 2), true, "the kit in force needs no list"),
            (2, word(&now, 1), false, "the word on another event"),
            (2, word(&stranger, 2), false, "a kit that was never in force"),
            (2, None, false, "nobody attested it"),
        ] {
            assert_eq!(listed.attested(event(n), attached).is_some(), counts, "{why}");
        }

        let too_many: Vec<EventId> = (0..=u16::try_from(MAX_EARLIER_ATTESTED).unwrap())
            .map(|n| {
                let mut name = [0; 32];
                name[..2].copy_from_slice(&n.to_be_bytes());
                EventId::from_bytes(name)
            })
            .collect();
        let most: BTreeSet<EventId> = too_many.iter().skip(1).copied().collect();
        let by_trust = most.iter().rev().chain(&most).copied().chain([event(0)]);
        org.directory.earlier_attested = Some(EarlierAttested::by(&now, org_id, by_trust));
        let kept = &org.directory.earlier_attested.as_ref().unwrap().events;
        assert_eq!(kept, &most.into_iter().collect::<Vec<_>>(), "a full list leaves out what comes last");
        assert!(org.signed().len() < MAX_DIRECTORY_BYTES * 3 / 4, "{}", org.signed().len());
        let good = EarlierAttested::by(&now, org_id, names(&[1, 3]));
        let unordered = [event(3), event(1)];
        for (case, bad) in [
            ("signed by the kit before", Some(EarlierAttested::by(&earlier, org_id, names(&[1])))),
            ("for another organisation", Some(EarlierAttested::by(&now, id(72), names(&[1])))),
            (
                "an event was added",
                Some(EarlierAttested { events: vec![event(1), event(2), event(3)], ..good.clone() }),
            ),
            (
                "out of order",
                Some(EarlierAttested { signature: now.attest_earlier(org_id, &unordered), events: unordered.into() }),
            ),
            ("too many", Some(EarlierAttested { signature: now.attest_earlier(org_id, &too_many), events: too_many })),
            ("left out", None),
        ] {
            org.directory.earlier_attested = bad;
            let refused = sign(&org.directory, &org.authority, Package::Core).map(|_| ());
            assert_eq!(refused, Err(BAD_EARLIER_ATTESTED), "{case}");
            let bytes = Org::signed_unchecked(&org.directory, &org.authority);
            assert_eq!(org.verify(&bytes), Err(BAD_EARLIER_ATTESTED), "{case}");
        }
        org.directory.earlier_attested = Some(good);
        let mut wire: Wire = serde_json::from_slice(&org.signed()).unwrap();
        wire.directory.earlier_attested = None;
        assert_eq!(org.verify(&serde_json::to_vec(&wire).unwrap()), Err(BAD_SIGNATURE), "the list was left out");
        let last = org.directory.recovery_change.take();
        let refused = sign(&org.directory, &org.authority, Package::Core).map(|_| ());
        assert_eq!(refused, Err(BAD_EARLIER_ATTESTED), "a list without a change of the kit");
        org.directory.earlier_attested = None;
        org.directory.earlier_recovery_changes = last.into_iter().collect();
        let refused = sign(&org.directory, &org.authority, Package::Core).map(|_| ());
        assert_eq!(refused, Err(BAD_EARLIER_ATTESTED), "a change of the kit that is not named as the last one");
        let bytes = Org::signed_unchecked(&org.directory, &org.authority);
        assert_eq!(org.verify(&bytes), Err(BAD_EARLIER_ATTESTED), "nor does a PC take one");
    }

    #[test]
    fn changing_any_signed_field_breaks_the_signature() {
        let org = org();
        let other_slot = RecoveryKey::generate(&SeededEntropy::new(104)).unwrap().public().unwrap();
        let changes: [Change<'_>; 11] = [
            ("org_id", &|d| d.org_id = id(72)),
            ("serial", &|d| d.serial = 9),
            ("recovery_public", &|d| d.recovery_public = other_slot),
            ("the recovery slot alone", &|d| d.recovery_public.agreement = other_slot.agreement),
            ("the recovery key's attesting half alone", &|d| d.recovery_public.attesting = other_slot.attesting),
            ("a device ID", &|d| d.devices[2].device.device_id = id(104)),
            ("a signing key", &|d| d.devices[2].device.ed25519_public = d.devices[1].device.ed25519_public),
            ("an agreement key", &|d| d.devices[2].device.x25519_public = *d.recovery_public.agreement()),
            ("a key ID", &|d| d.devices[2].key_id = id(9)),
            ("a role", &|d| d.devices[2].role = Role::BidManager),
            ("a status", &|d| d.devices[2].status = DeviceStatus::Inactive),
        ];
        for (field, change) in changes {
            let mut wire: Wire = serde_json::from_slice(&org.signed()).unwrap();
            change(&mut wire.directory);
            assert_eq!(org.verify(&serde_json::to_vec(&wire).unwrap()), Err(BAD_SIGNATURE), "{field}");
        }
    }

    #[test]
    fn a_directory_has_one_byte_form_and_its_devices_are_in_order() {
        let org = org();
        let signed = org.signed();
        let json: serde_json::Value = serde_json::from_slice(&signed).unwrap();
        assert_eq!(org.verify(&[&signed[..], &b"\n"[..]].concat()), Err(NOT_CANONICAL));
        assert_eq!(org.verify(&serde_json::to_vec_pretty(&json).unwrap()), Err(NOT_CANONICAL));

        // The same devices in another order, signed by the Authority as they stand.
        let mut reordered = org.directory.clone();
        reordered.devices.reverse();
        assert_eq!(org.verify(&Org::signed_unchecked(&reordered, &org.authority)), Err(NOT_CANONICAL));
        // `sign` puts them in order itself.
        assert_eq!(sign(&reordered, &org.authority, Package::Core).unwrap(), signed);
    }

    #[test]
    fn bytes_that_are_not_a_directory_are_refused_by_name() {
        let org = org();
        let signed = org.signed();
        let text = String::from_utf8(signed.clone()).unwrap();
        let mut oversized = signed.clone();
        oversized.resize(MAX_DIRECTORY_BYTES + 1, b' ');
        assert_eq!(org.verify(&oversized), Err(TOO_LARGE));

        let mut later: Wire = serde_json::from_slice(&signed).unwrap();
        later.v = 2;
        assert_eq!(org.verify(&serde_json::to_vec(&later).unwrap()), Err(UNKNOWN_VERSION));

        let cases: [(&str, Vec<u8>); 7] = [
            ("empty", Vec::new()),
            ("not json", b"\x00\xff".to_vec()),
            ("another shape", b"{}".to_vec()),
            ("truncated", signed[..signed.len() / 2].to_vec()),
            ("an extra field", text.replacen("\"org_id\"", "\"owner\":\"host\",\"org_id\"", 1).into_bytes()),
            ("an unknown role", text.replacen("\"authority\"", "\"root\"", 1).into_bytes()),
            ("an unknown status", text.replacen("\"active\"", "\"trusted\"", 1).into_bytes()),
        ];
        for (case, bytes) in cases {
            assert_ne!(bytes, signed, "{case}");
            assert_eq!(org.verify(&bytes), Err(MALFORMED), "{case}");
        }
    }

    #[test]
    fn c_07_no_single_changed_byte_of_a_signed_directory_is_accepted() {
        let org = org();
        let signed = org.signed();
        for position in 0..signed.len() {
            let mut changed = signed.clone();
            changed[position] ^= 0x01;
            assert!(org.verify(&changed).is_err(), "byte {position}");
        }
    }

    #[test]
    fn c_01_a_directory_with_more_active_devices_than_the_package_has_keys_cannot_be_signed() {
        let entropy = SeededEntropy::new(101);
        let mut org = org();
        let lead = |n: u64, status| DirectoryEntry {
            status,
            ..entry(&DeviceIdentity::generate(id(110 + n), &entropy).unwrap(), 10 + n, Role::DepartmentLead)
        };
        // Five active keys, and PCs that were replaced: the inactive ones take no key slot.
        org.directory.devices.extend([lead(1, DeviceStatus::Active), lead(2, DeviceStatus::Active)]);
        org.directory.devices.extend([lead(3, DeviceStatus::Inactive), lead(4, DeviceStatus::Inactive)]);
        assert!(sign(&org.directory, &org.authority, Package::Core).is_ok(), "five active devices");

        org.directory.devices.push(lead(5, DeviceStatus::Active));
        assert_eq!(sign(&org.directory, &org.authority, Package::Core), Err(OVER_PACKAGE), "a sixth key");
        assert!(sign(&org.directory, &org.authority, Package::Extended).is_ok());

        org.directory.devices.extend([lead(6, DeviceStatus::Active), lead(7, DeviceStatus::Active)]);
        assert_eq!(sign(&org.directory, &org.authority, Package::Extended), Err(OVER_PACKAGE), "an eighth key");
        // A modified Authority client signs it anyway. No PC takes it up.
        org.directory.devices.sort_by_key(|entry| entry.device.device_id);
        let signed = Org::signed_unchecked(&org.directory, &org.authority);
        assert_eq!(verify(&signed, &org.authority_key(), 0), Err(OVER_PACKAGE));
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]

        #[test]
        fn arbitrary_bytes_never_panic_and_are_never_a_directory(bytes in proptest::collection::vec(any::<u8>(), 0..800)) {
            prop_assert!(org().verify(&bytes).is_err());
        }
    }
}
