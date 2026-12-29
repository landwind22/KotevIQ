//! Key grants: how a content key reaches a device, or the organisation's recovery slot.
//!
//! A grant is one content key sealed to one recipient and signed by the device that grants
//! it. It is stored in the clear beside the event stream, because a device cannot decrypt
//! any event of an epoch before it holds that epoch's key. Grants are the general way a key
//! is delivered: the first key of a new tender, a key for a PC that joins later, and every
//! key for the recovery slot, and the key of a new epoch after a rotation. No event carries
//! a key, so there is one delivery path to check.
//!
//! ```json
//! {"v":1,"workpack_id":"…","key_epoch":2,"recipient":{"device":"…"},"sealed":"base64(80 bytes)",
//!  "granted_by":"…","signature":"base64(Ed25519 over every field above)"}
//! ```
//!
//! `recipient` is `{"device":"<device ID>"}` or `"recovery"`. Like an envelope, a grant has
//! exactly one byte form, a size bound, and a signature over a [`Framed`] message.
//!
//! The PC that created the Work Pack adds `"creation":"<64 hex>"` before the signature when it
//! grants the first key: the content hash of its creation event. With its device ID that hash
//! names the Work Pack ([`crate::names::creation_workpack`]), which is how every PC can tell
//! the creator's grant from any other.
//!
//! # What a grant proves, and what the caller still decides
//!
//! [`accept`] proves that a registered device signed this grant for this Work Pack, epoch
//! and recipient, and that the sealed key opens as exactly that key. It returns the grant's
//! signed fields. Whether the granting device was allowed to grant is a second rule,
//! [`may_grant`], and the caller must apply it before the key goes into a vault. A caller that
//! skips it lets any registered device hand out a key of its own making.
//!
//! A grant names its own slot. The name it was fetched under must be the name its signed
//! fields give, so a host cannot serve one grant in place of another, or an old epoch's
//! grant under a new epoch's name.

use kotev_app::ports::{ObjectKind, ObjectName, PortError, PortErrorKind, PortResult};
use kotev_domain::ids::{ContentHash, DeviceId, WorkpackId};
use serde::{Deserialize, Serialize};
use sha3::{Digest as _, Sha3_256};
use zeroize::Zeroizing;

use crate::b64;
use crate::content_key::{ContentKey, ContentKeyId};
use crate::device::{DeviceDirectory, DeviceIdentity, DevicePublic};
use crate::directory::VerifiedDirectory;
use crate::entropy::Entropy;
use crate::framing::Framed;
use crate::names;
use crate::recovery::{RecoveryKey, RecoveryPublic};
use crate::signature::Signature;
use crate::wrap::{SEALED_LEN, WrappedKey, unwrap_key, unwrap_with_recovery, wrap_for_recovery, wrap_key};

/// The largest grant this build writes or reads (sized for both X25519 v1 and X-Wing v2 hybrid grants).
pub const MAX_GRANT_BYTES: usize = 8192;

const FORMAT_VERSION: u16 = 1;
const SIGNATURE_DOMAIN: &str = "KotevIQ/key-grant/signature/v1";
/// Domain separator for the FIPS 203 / ML-KEM-768 + X25519 hybrid KDF combiner (ADR-0055).
pub const HYBRID_KDF_DOMAIN: &str = "KotevIQ/key-grant/hybrid-xwing-kdf/v2";
/// Official IETF CFRG X-Wing combiner label (`draft-connolly-cfrg-xwing-kem` §5.1: `5c 2e 2f 2f 5e 5c`).
pub const XWING_LABEL: &[u8; 6] = b"\\.//^\\";

/// Versioned key-encapsulation scheme carried by key grants for post-quantum agility (ADR-0055).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u16)]
pub enum GrantScheme {
    /// Current v1 wire format: X25519 ephemeral-static ECDH + HKDF-SHA256 + XChaCha20-Poly1305.
    X25519HpkeV1 = 1,
    /// Reserved v2 hybrid post-quantum format: ML-KEM-768 + X25519 (X-Wing) combined via
    /// [`xwing_combiner`] and [`combine_hybrid_shared_secret`] once `RustCrypto` `ml-kem` reaches stable 1.0.
    HybridXWingV2 = 2,
}

impl GrantScheme {
    /// Parses a wire format version number into a known [`GrantScheme`].
    pub const fn from_version(version: u16) -> Option<Self> {
        match version {
            1 => Some(Self::X25519HpkeV1),
            2 => Some(Self::HybridXWingV2),
            _ => None,
        }
    }

    /// Wire format version tag written to the grant header.
    pub const fn version(self) -> u16 {
        self as u16
    }
}

/// Official IETF CFRG X-Wing KEM combiner (`draft-connolly-cfrg-xwing-kem` §5.1):
/// `SHA3-256(ss_M || ss_X || ct_X || pk_X || Label)`.
pub fn xwing_combiner(ss_m: &[u8; 32], ss_x: &[u8; 32], ct_x: &[u8; 32], pk_x: &[u8; 32]) -> Zeroizing<[u8; 32]> {
    let mut hasher = Sha3_256::new();
    hasher.update(ss_m);
    hasher.update(ss_x);
    hasher.update(ct_x);
    hasher.update(pk_x);
    hasher.update(XWING_LABEL);
    Zeroizing::new(hasher.finalize().into())
}

/// Derives a context-bound 32-byte key-wrapping secret from an X-Wing hybrid shared secret
/// (`ss_M`, `ss_X`, `ct_X`, `pk_X`) and framed grant transcript context (ADR-0055, RFC 9794).
pub fn combine_hybrid_shared_secret(
    ss_m: &[u8; 32],
    ss_x: &[u8; 32],
    ct_x: &[u8; 32],
    pk_x: &[u8; 32],
    context: &Framed,
) -> Zeroizing<[u8; 32]> {
    let xwing_ss = xwing_combiner(ss_m, ss_x, ct_x, pk_x);
    let input = Framed::new(HYBRID_KDF_DOMAIN, &[xwing_ss.as_slice(), context.as_bytes()]);
    let mut hasher = Sha3_256::new();
    hasher.update(input.as_bytes());
    Zeroizing::new(hasher.finalize().into())
}

/// The grant is larger than [`MAX_GRANT_BYTES`]. Nothing was parsed.
pub const TOO_LARGE: PortError = PortError::new(PortErrorKind::Invalid, "grant too large");
/// The bytes are not a grant: wrong JSON, an unknown field, or a field of the wrong shape.
pub const MALFORMED: PortError = PortError::new(PortErrorKind::Corrupt, "grant malformed");
/// The bytes parse as a grant but are not the one byte form a grant has.
pub const NOT_CANONICAL: PortError = PortError::new(PortErrorKind::Corrupt, "grant not canonical");
/// The grant was written in a format version this build does not know. Update the app.
pub const UNKNOWN_VERSION: PortError = PortError::new(PortErrorKind::Invalid, "grant format version unknown");
/// The grant names a Work Pack other than the one it was fetched from.
pub const WRONG_WORKPACK: PortError = PortError::new(PortErrorKind::Invalid, "grant from another work pack");
/// No device with the granter's ID is registered. The directory may not have synced yet.
pub const UNKNOWN_GRANTER: PortError = PortError::new(PortErrorKind::Denied, "grant device unknown");
/// The signature does not match the grant's fields and the granting device's registered key.
pub const BAD_SIGNATURE: PortError = PortError::new(PortErrorKind::Corrupt, "grant signature");
/// The grant is genuine, and it was fetched under a name that belongs to another epoch or recipient.
pub const WRONG_SLOT: PortError = PortError::new(PortErrorKind::Corrupt, "grant stored under another name");
/// The grant is genuine, and it is not for the device or recovery key trying to open it.
pub const FOR_ANOTHER_RECIPIENT: PortError = PortError::new(PortErrorKind::Denied, "grant for another recipient");
/// The sealed key does not open as the key of this Work Pack, epoch and recipient.
pub const SEALED_KEY: PortError = PortError::new(PortErrorKind::Corrupt, "grant sealed key");
/// The grant is genuine, and the device that signed it may not grant this epoch. See [`may_grant`].
pub const GRANTER_NOT_ALLOWED: PortError =
    PortError::new(PortErrorKind::Denied, "grant from a device that may not grant this epoch");

/// Who a stored grant is for. This travels in the clear.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Recipient {
    /// One registered PC.
    Device(DeviceId),
    /// The organisation's recovery slot, opened only with the recovery key (UC-13).
    Recovery,
}

/// The recipient of a new grant, with the public key to seal to.
#[derive(Debug, Clone, Copy)]
pub enum GrantTo<'a> {
    /// A PC, by its entry in the verified device directory.
    Device(&'a DevicePublic),
    /// The recovery slot, by the public key in the verified device directory.
    Recovery(&'a RecoveryPublic),
}

/// The clear fields of a grant whose signature has been checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GrantMeta {
    /// The tender's Work Pack.
    pub workpack_id: WorkpackId,
    /// The epoch whose key is granted.
    pub epoch: u32,
    /// Who can open it.
    pub recipient: Recipient,
    /// The device that signed it. The caller decides whether that device may grant this epoch.
    pub granted_by: DeviceId,
    /// The content hash of the Work Pack's `TenderCreated`, when the creating PC grants the
    /// first key.
    pub creation: Option<ContentHash>,
}

impl GrantMeta {
    /// The one name a grant with these fields is stored under.
    pub fn name(&self) -> ObjectName {
        ObjectName::of(match self.recipient {
            Recipient::Device(device_id) => ObjectKind::KeyGrant { epoch: self.epoch, device_id },
            Recipient::Recovery => ObjectKind::RecoveryGrant { epoch: self.epoch },
        })
    }

    const fn key_id(&self) -> ContentKeyId {
        ContentKeyId { workpack_id: self.workpack_id, epoch: self.epoch }
    }
}

/// A new grant and the name to store it under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    /// Where the grant goes in the Work Pack. [`accept`] refuses it under any other name.
    pub name: ObjectName,
    /// The bytes to store.
    pub bytes: Vec<u8>,
}

/// The grant as it is stored. The field order is the byte order.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    v: u16,
    workpack_id: WorkpackId,
    key_epoch: u32,
    recipient: Recipient,
    sealed: String,
    granted_by: DeviceId,
    /// Left out when absent, so a grant has one byte form either way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    creation: Option<ContentHash>,
    signature: Signature,
}

impl Wire {
    const fn meta(&self) -> GrantMeta {
        GrantMeta {
            workpack_id: self.workpack_id,
            epoch: self.key_epoch,
            recipient: self.recipient,
            granted_by: self.granted_by,
            creation: self.creation,
        }
    }
}

fn signed_message(meta: &GrantMeta, sealed: &[u8; SEALED_LEN]) -> Framed {
    let (kind, device) = match meta.recipient {
        Recipient::Device(device_id) => (1u8, device_id.get().get().into_bytes().to_vec()),
        Recipient::Recovery => (2u8, Vec::new()),
    };
    Framed::new(
        SIGNATURE_DOMAIN,
        &[
            &FORMAT_VERSION.to_be_bytes(),
            &meta.workpack_id.to_bytes(),
            &meta.epoch.to_be_bytes(),
            &[kind],
            &device,
            sealed,
            &meta.granted_by.get().get().into_bytes(),
            // Empty when absent. A hash is 32 bytes, so the two cannot be confused.
            &meta.creation.map_or_default(|content| content.to_bytes().to_vec()),
        ],
    )
}

/// Whether the device that signed `grant` may hand out that key, by the directory the
/// Authority signed.
///
/// - The key of epoch 1 comes from the PC that created the Work Pack. Its grant carries the
///   content hash of the creation event, and the Work Pack ID must be the name that hash has
///   for the granting device ([`names::creation_workpack`]). No other key holder signed that
///   creation event, so none can put a key of its own making into another PC's first slot.
/// - The Authority's device may grant any epoch, the first included. It passes the earlier
///   keys to a PC it adds later (UC-16), when the creator's PC may be long gone.
/// - The key of any later epoch comes from a rotation, which the Authority's device writes. That
///   device may grant it to any slot. Any other active device may grant it to one slot only, the
///   Authority device's own (ADR-0053): a PC that replaces a lost Authority PC was granted no
///   key, and the PC that made the keys is gone. The grant hands the key back to the office that
///   makes every key, and to nobody else.
///
/// This rule says who may fill a slot. Whether the key in it is the right one is a third rule, the
/// caller's: the event that began the epoch commits to its key (ADR-0048).
///
/// # The limit of this rule
///
/// The creator is known by the hash, not by its status in the directory, so that a PC
/// which takes the first key up late still accepts it after the creator's PC was removed.
/// The cost: a removed creator PC that can still write to the Work Pack can fill the first
/// slot of a PC added afterwards, for the tenders it created, before the Authority does. That
/// PC's pull reports the grant as refused and sets it aside, and the Authority's PC grants the
/// slot again on its next sync. This delays access. It discloses nothing.
pub fn may_grant(directory: &VerifiedDirectory, grant: &GrantMeta) -> bool {
    let authority = directory.authority_device();
    let by_the_authority = authority == Some(grant.granted_by);
    let by_the_creator = grant.creation.is_some_and(|content| {
        names::creation_workpack(ContentKeyId::FIRST_EPOCH, grant.granted_by, content) == grant.workpack_id
    });
    let to_the_authority = directory.is_active(grant.granted_by)
        && authority.is_some_and(|device_id| grant.recipient == Recipient::Device(device_id));
    match grant.epoch {
        0 => false,
        ContentKeyId::FIRST_EPOCH => by_the_authority || by_the_creator,
        _ => by_the_authority || to_the_authority,
    }
}

/// Seals a content key to one recipient and signs the grant as `granter`.
///
/// Take the recipient's public key from a verified device directory, never from the Work
/// Pack host. Whoever supplies that key receives the tender key.
///
/// `creation` is the content hash of the Work Pack's `TenderCreated`. The PC that created the
/// Work Pack passes it when it grants the first key, and every other grant passes `None`.
pub fn issue(
    key: &ContentKey,
    recipient: GrantTo<'_>,
    granter: &DeviceIdentity,
    creation: Option<ContentHash>,
    entropy: &dyn Entropy,
) -> PortResult<Grant> {
    let (recipient, sealed) = match recipient {
        GrantTo::Device(device) => (Recipient::Device(device.device_id), wrap_key(key, device, entropy)?.sealed),
        GrantTo::Recovery(recovery) => (Recipient::Recovery, wrap_for_recovery(key, recovery.agreement(), entropy)?),
    };
    let ContentKeyId { workpack_id, epoch } = key.id();
    let meta = GrantMeta { workpack_id, epoch, recipient, granted_by: granter.device_id(), creation };
    let signature = granter.sign(&signed_message(&meta, &b64::decode_array(&sealed).ok_or(MALFORMED)?));
    let wire = Wire {
        v: FORMAT_VERSION,
        workpack_id,
        key_epoch: epoch,
        recipient,
        sealed,
        granted_by: meta.granted_by,
        creation,
        signature,
    };
    Ok(Grant { name: meta.name(), bytes: serde_json::to_vec(&wire).map_err(|_| MALFORMED)? })
}

/// Grants a key to every active device of a verified directory and to its recovery slot.
///
/// This is how a new tender's first key is delivered, and how a rotated key reaches the
/// recovery slot. Every recipient comes from the directory the Authority signed, so none
/// comes from the Work Pack host, and the recovery slot is never left out.
pub fn issue_to_all(
    key: &ContentKey,
    directory: &VerifiedDirectory,
    granter: &DeviceIdentity,
    creation: Option<ContentHash>,
    entropy: &dyn Entropy,
) -> PortResult<Vec<Grant>> {
    let devices = directory.active_devices();
    let mut grants = devices
        .iter()
        .map(|device| issue(key, GrantTo::Device(device), granter, creation, entropy))
        .collect::<PortResult<Vec<_>>>()?;
    grants.push(issue(key, GrantTo::Recovery(&directory.recovery_public()), granter, creation, entropy)?);
    Ok(grants)
}

/// A grant that has passed every check that needs no private key.
struct Signed {
    meta: GrantMeta,
    sealed: String,
}

/// The checks [`verify`], [`accept`] and [`accept_with_recovery`] share, in their fixed order:
/// bound the size, parse, require the one byte form and a known version, check the Work Pack,
/// find the granting device, verify its signature, and match the name to the signed fields.
fn signed<D>(bytes: &[u8], name: &ObjectName, workpack_id: WorkpackId, devices: &D) -> PortResult<Signed>
where
    D: DeviceDirectory + ?Sized,
{
    if bytes.len() > MAX_GRANT_BYTES {
        return Err(TOO_LARGE);
    }
    let wire: Wire = serde_json::from_slice(bytes).map_err(|_| MALFORMED)?;
    if serde_json::to_vec(&wire).ok().as_deref() != Some(bytes) {
        return Err(NOT_CANONICAL);
    }
    if wire.v != FORMAT_VERSION {
        return Err(UNKNOWN_VERSION);
    }
    let sealed: [u8; SEALED_LEN] = b64::decode_array(&wire.sealed).ok_or(MALFORMED)?;
    let meta = wire.meta();

    if meta.workpack_id != workpack_id {
        return Err(WRONG_WORKPACK);
    }
    let granter = devices.device(meta.granted_by)?.ok_or(UNKNOWN_GRANTER)?;
    granter.ed25519_public.verify(&signed_message(&meta, &sealed), &wire.signature).map_err(|_| BAD_SIGNATURE)?;
    if meta.name() != *name {
        return Err(WRONG_SLOT);
    }
    Ok(Signed { meta, sealed: wire.sealed })
}

/// Checks a grant without any private key and returns its clear fields.
///
/// A host that stores a Work Pack runs this before it accepts an upload. `name` is the name
/// the grant is stored under. The refusals are the same constants [`accept`] gives for the
/// same bytes.
pub fn verify<D>(bytes: &[u8], name: &ObjectName, workpack_id: WorkpackId, devices: &D) -> PortResult<GrantMeta>
where
    D: DeviceDirectory + ?Sized,
{
    signed(bytes, name, workpack_id, devices).map(|grant| grant.meta)
}

/// Opens a grant made for this device and returns the key with the grant's signed fields.
///
/// `name` is the name the bytes were fetched under and `workpack_id` the Work Pack they were
/// fetched from. Nothing is opened until the granter's signature has been checked against
/// `devices`. The caller must then check the returned fields with [`may_grant`], before the
/// key goes into a vault.
pub fn accept<D>(
    bytes: &[u8],
    name: &ObjectName,
    workpack_id: WorkpackId,
    devices: &D,
    me: &DeviceIdentity,
) -> PortResult<(ContentKey, GrantMeta)>
where
    D: DeviceDirectory + ?Sized,
{
    let Signed { meta, sealed } = signed(bytes, name, workpack_id, devices)?;
    if meta.recipient != Recipient::Device(me.device_id()) {
        return Err(FOR_ANOTHER_RECIPIENT);
    }
    let wrapped = WrappedKey { device_id: me.device_id(), sealed };
    let key = unwrap_key(&wrapped, meta.key_id(), me).map_err(|_| SEALED_KEY)?;
    Ok((key, meta))
}

/// Opens a grant made for the recovery slot, with the recovery key rebuilt from the kit.
///
/// The checks and the caller's duty are the same as for [`accept`].
pub fn accept_with_recovery<D>(
    bytes: &[u8],
    name: &ObjectName,
    workpack_id: WorkpackId,
    devices: &D,
    recovery: &RecoveryKey,
) -> PortResult<(ContentKey, GrantMeta)>
where
    D: DeviceDirectory + ?Sized,
{
    let Signed { meta, sealed } = signed(bytes, name, workpack_id, devices)?;
    if meta.recipient != Recipient::Recovery {
        return Err(FOR_ANOTHER_RECIPIENT);
    }
    let key = unwrap_with_recovery(&sealed, meta.key_id(), &recovery.agreement_secret()).map_err(|_| SEALED_KEY)?;
    Ok((key, meta))
}

#[cfg(test)]
mod tests {
    use kotev_testkit::fixtures::{id, workpack};
    use proptest::prelude::*;

    use super::*;
    use crate::entropy::SeededEntropy;

    const WP: WorkpackId = WorkpackId::from_bytes([50; 32]);

    /// An Authority PC that grants, two team PCs, the recovery key, and a tender key in epoch 1.
    struct Scene {
        entropy: SeededEntropy,
        authority: DeviceIdentity,
        member: DeviceIdentity,
        other: DeviceIdentity,
        devices: Vec<DevicePublic>,
        recovery: RecoveryKey,
        key: ContentKey,
    }

    fn scene() -> Scene {
        let entropy = SeededEntropy::new(90);
        let authority = DeviceIdentity::generate(id(101), &entropy).unwrap();
        let member = DeviceIdentity::generate(id(103), &entropy).unwrap();
        let other = DeviceIdentity::generate(id(104), &entropy).unwrap();
        let devices = vec![authority.public().unwrap(), member.public().unwrap(), other.public().unwrap()];
        let recovery = RecoveryKey::generate(&entropy).unwrap();
        let key = ContentKey::first(WP, &entropy).unwrap();
        Scene { entropy, authority, member, other, devices, recovery, key }
    }

    impl Scene {
        fn grant_to(&self, device: &DeviceIdentity) -> Grant {
            issue(&self.key, GrantTo::Device(&device.public().unwrap()), &self.authority, None, &self.entropy).unwrap()
        }

        fn recovery_grant(&self) -> Grant {
            let slot = self.recovery.public().unwrap();
            issue(&self.key, GrantTo::Recovery(&slot), &self.authority, None, &self.entropy).unwrap()
        }

        fn accept(&self, bytes: &[u8], name: &ObjectName, me: &DeviceIdentity) -> PortResult<DeviceId> {
            accept(bytes, name, self.key.id().workpack_id, &self.devices[..], me).map(|(_, grant)| grant.granted_by)
        }

        /// The grant's bytes after one change. When `signer` is given, that device then
        /// issues the altered grant in its own name, as a registered insider could.
        fn altered(grant: &Grant, alter: fn(&mut Wire), signer: Option<&DeviceIdentity>) -> (Wire, Vec<u8>) {
            let mut wire: Wire = serde_json::from_slice(&grant.bytes).unwrap();
            alter(&mut wire);
            if let Some(signer) = signer {
                wire.granted_by = signer.device_id();
                let sealed = b64::decode_array(&wire.sealed).unwrap();
                wire.signature = signer.sign(&signed_message(&wire.meta(), &sealed));
            }
            let bytes = serde_json::to_vec(&wire).unwrap();
            (wire, bytes)
        }
    }

    fn flip_first_byte(base64_text: &str) -> String {
        let mut bytes = b64::decode(base64_text).unwrap();
        bytes[0] ^= 0x01;
        b64::encode(&bytes)
    }

    /// A named change to one grant field.
    type Alteration = (&'static str, fn(&mut Wire));

    #[test]
    fn a_grant_delivers_the_key_to_its_device_and_says_who_granted_it() {
        let scene = scene();
        let grant = scene.grant_to(&scene.member);
        assert_eq!(grant.name, ObjectName::key_grant(1, scene.member.device_id()));

        let (key, signed) = accept(&grant.bytes, &grant.name, WP, &scene.devices[..], &scene.member).unwrap();
        assert!(key.same_as(&scene.key));
        assert_eq!(signed.granted_by, scene.authority.device_id());
    }

    #[test]
    fn a_grant_is_the_documented_json_and_holds_no_key_in_the_clear() {
        let scene = scene();
        let grant = scene.grant_to(&scene.member);
        let text = String::from_utf8(grant.bytes.clone()).unwrap();
        let json: serde_json::Value = serde_json::from_str(&text).unwrap();

        let fields = ["v", "workpack_id", "key_epoch", "recipient", "sealed", "granted_by", "signature"];
        let positions: Vec<_> = fields.iter().map(|field| text.find(&format!("\"{field}\":")).unwrap()).collect();
        assert!(positions.is_sorted() && json.as_object().unwrap().len() == fields.len(), "{text}");
        assert_eq!(json["v"], 1);
        assert_eq!(json["key_epoch"], 1);
        assert_eq!(json["recipient"]["device"], scene.member.device_id().to_string());
        assert_eq!(json["granted_by"], scene.authority.device_id().to_string());
        assert_eq!(b64::decode(json["sealed"].as_str().unwrap()).unwrap().len(), 80);
        assert!(!text.contains(&b64::encode(scene.key.secret())));
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&scene.recovery_grant().bytes).unwrap()["recipient"],
            "recovery"
        );
    }

    #[test]
    fn altering_any_field_without_the_granters_key_is_refused_as_a_bad_signature() {
        let scene = scene();
        let grant = scene.grant_to(&scene.member);
        let alterations: [Alteration; 6] = [
            ("workpack_id", |w| w.workpack_id = WorkpackId::from_bytes([92; 32])),
            ("key_epoch", |w| w.key_epoch += 1),
            ("recipient", |w| w.recipient = Recipient::Device(id(104))),
            ("sealed", |w| w.sealed = flip_first_byte(&w.sealed)),
            ("granted_by", |w| w.granted_by = id(104)),
            ("signature", |w| w.signature = Signature::from_bytes([7; 64])),
        ];
        for (field, alter) in alterations {
            let (wire, bytes) = Scene::altered(&grant, alter, None);
            // Fetched from the Work Pack and under the name the altered fields give, so that
            // only the signature is left to refuse it.
            let name = wire.meta().name();
            let refusal = verify(&bytes, &name, wire.workpack_id, &scene.devices[..]);
            assert_eq!(refusal, Err(BAD_SIGNATURE), "{field}");
            assert_eq!(
                accept(&bytes, &name, wire.workpack_id, &scene.devices[..], &scene.other).map(|_| ()),
                Err(BAD_SIGNATURE),
                "{field}"
            );
        }
    }

    #[test]
    fn a_sealed_key_does_not_open_for_another_epoch_or_work_pack_even_when_a_registered_device_signs_it_again() {
        let scene = scene();
        let grant = scene.grant_to(&scene.member);
        let alterations: [Alteration; 2] = [
            ("key_epoch", |w| w.key_epoch += 1),
            ("workpack_id", |w| w.workpack_id = WorkpackId::from_bytes([92; 32])),
        ];
        for (field, alter) in alterations {
            let (wire, bytes) = Scene::altered(&grant, alter, Some(&scene.other));
            let opened = accept(&bytes, &wire.meta().name(), wire.workpack_id, &scene.devices[..], &scene.member);
            assert_eq!(opened.map(|_| ()), Err(SEALED_KEY), "{field}");
        }
    }

    #[test]
    fn a_sealed_key_copied_into_a_grant_for_another_device_does_not_open_there() {
        let scene = scene();
        let grant = scene.grant_to(&scene.member);
        let (wire, bytes) = Scene::altered(&grant, |w| w.recipient = Recipient::Device(id(104)), Some(&scene.other));
        assert_eq!(scene.accept(&bytes, &wire.meta().name(), &scene.other), Err(SEALED_KEY));
    }

    #[test]
    fn a_host_that_replays_an_old_epochs_grant_under_a_new_name_is_refused() {
        let scene = scene();
        let old = scene.grant_to(&scene.member);
        let new_name = ObjectName::key_grant(2, scene.member.device_id());

        assert_eq!(scene.accept(&old.bytes, &new_name, &scene.member), Err(WRONG_SLOT));
        assert_eq!(verify(&old.bytes, &new_name, WP, &scene.devices[..]), Err(WRONG_SLOT));
        assert_eq!(scene.accept(&old.bytes, &old.name, &scene.member), Ok(scene.authority.device_id()));
    }

    #[test]
    fn a_host_that_swaps_one_grant_for_another_is_refused() {
        let scene = scene();
        let (mine, theirs, recovery) =
            (scene.grant_to(&scene.member), scene.grant_to(&scene.other), scene.recovery_grant());

        // Another device's grant, or the recovery grant, served under this device's name.
        assert_eq!(scene.accept(&theirs.bytes, &mine.name, &scene.member), Err(WRONG_SLOT));
        assert_eq!(scene.accept(&recovery.bytes, &mine.name, &scene.member), Err(WRONG_SLOT));
        // Another device's grant fetched under its own name.
        assert_eq!(scene.accept(&theirs.bytes, &theirs.name, &scene.member), Err(FOR_ANOTHER_RECIPIENT));
        assert_eq!(scene.accept(&recovery.bytes, &recovery.name, &scene.member), Err(FOR_ANOTHER_RECIPIENT));
        // A grant of another tender, served from this tender's Work Pack.
        let elsewhere = ContentKey::first(workpack(51), &scene.entropy).unwrap();
        let foreign =
            issue(&elsewhere, GrantTo::Device(&scene.member.public().unwrap()), &scene.authority, None, &scene.entropy)
                .unwrap();
        assert_eq!(scene.accept(&foreign.bytes, &foreign.name, &scene.member), Err(WRONG_WORKPACK));
    }

    #[test]
    fn a_grant_signed_by_an_unregistered_device_is_refused() {
        let scene = scene();
        let stranger = DeviceIdentity::generate(id(900), &scene.entropy).unwrap();
        let grant =
            issue(&scene.key, GrantTo::Device(&scene.member.public().unwrap()), &stranger, None, &scene.entropy)
                .unwrap();
        assert_eq!(scene.accept(&grant.bytes, &grant.name, &scene.member), Err(UNKNOWN_GRANTER));
        // The same device ID with a key other than the registered one.
        let impostor = DeviceIdentity::generate(scene.authority.device_id(), &scene.entropy).unwrap();
        let forged =
            issue(&scene.key, GrantTo::Device(&scene.member.public().unwrap()), &impostor, None, &scene.entropy)
                .unwrap();
        assert_eq!(scene.accept(&forged.bytes, &forged.name, &scene.member), Err(BAD_SIGNATURE));
    }

    #[test]
    fn uc_13_a_grant_to_the_recovery_slot_opens_only_with_the_recovery_key() {
        let scene = scene();
        let grant = scene.recovery_grant();
        assert_eq!(grant.name, ObjectName::recovery_grant(1));

        let (key, signed) =
            accept_with_recovery(&grant.bytes, &grant.name, WP, &scene.devices[..], &scene.recovery).unwrap();
        assert!(key.same_as(&scene.key));
        assert_eq!(signed.granted_by, scene.authority.device_id());

        let another_kit = RecoveryKey::generate(&scene.entropy).unwrap();
        let with_another = accept_with_recovery(&grant.bytes, &grant.name, WP, &scene.devices[..], &another_kit);
        assert_eq!(with_another.map(|_| ()), Err(SEALED_KEY));
        // A device grant is not a recovery grant, whatever key is tried on it.
        let device_grant = scene.grant_to(&scene.member);
        let as_recovery =
            accept_with_recovery(&device_grant.bytes, &device_grant.name, WP, &scene.devices[..], &scene.recovery);
        assert_eq!(as_recovery.map(|_| ()), Err(FOR_ANOTHER_RECIPIENT));
    }

    #[test]
    fn a_grant_has_one_byte_form_a_size_bound_and_a_known_version() {
        let scene = scene();
        let grant = scene.grant_to(&scene.member);
        let json: serde_json::Value = serde_json::from_slice(&grant.bytes).unwrap();
        let check = |bytes: &[u8]| verify(bytes, &grant.name, WP, &scene.devices[..]).map(|_| ());

        assert_eq!(check(&grant.bytes), Ok(()));
        assert_eq!(check(&[&grant.bytes[..], &b"\n"[..]].concat()), Err(NOT_CANONICAL));
        assert_eq!(check(&serde_json::to_vec_pretty(&json).unwrap()), Err(NOT_CANONICAL));
        assert_eq!(check(&serde_json::to_vec(&json).unwrap()), Err(NOT_CANONICAL), "keys in another order");
        let mut oversized = grant.bytes.clone();
        oversized.resize(MAX_GRANT_BYTES + 1, b' ');
        assert_eq!(check(&oversized), Err(TOO_LARGE));
        let (_, later_version) = Scene::altered(&grant, |w| w.v = 2, Some(&scene.authority));
        assert_eq!(check(&later_version), Err(UNKNOWN_VERSION));
    }

    #[test]
    fn bytes_that_are_not_a_grant_are_malformed() {
        let scene = scene();
        let grant = scene.grant_to(&scene.member);
        let text = String::from_utf8(grant.bytes.clone()).unwrap();
        let (_, short_seal) = Scene::altered(&grant, |w| w.sealed = b64::encode(&[0; 79]), None);
        let cases: [(&str, Vec<u8>); 8] = [
            ("empty", Vec::new()),
            ("not json", b"\x00\xff".to_vec()),
            ("another shape", b"[1,2,3]".to_vec()),
            ("truncated", grant.bytes[..grant.bytes.len() / 2].to_vec()),
            ("an extra field", text.replacen('{', "{\"key\":\"x\",", 1).into_bytes()),
            ("an unknown recipient", text.replace("{\"device\":", "{\"server\":").into_bytes()),
            ("a signature of the wrong size", text.replace("=\"}", "\"}").into_bytes()),
            ("a sealed key of the wrong size", short_seal),
        ];
        for (case, bytes) in cases {
            assert_ne!(bytes, grant.bytes, "{case}");
            assert_eq!(verify(&bytes, &grant.name, WP, &scene.devices[..]), Err(MALFORMED), "{case}");
        }
    }

    #[test]
    fn c_07_no_single_changed_byte_of_a_stored_grant_is_accepted() {
        let scene = scene();
        let grant = scene.grant_to(&scene.member);
        for position in 0..grant.bytes.len() {
            let mut changed = grant.bytes.clone();
            changed[position] ^= 0x01;
            let verified = verify(&changed, &grant.name, WP, &scene.devices[..]).map(|_| ());
            assert!(verified.is_err(), "byte {position}");
            assert_eq!(scene.accept(&changed, &grant.name, &scene.member).map(|_| ()), verified, "byte {position}");
        }
    }

    #[test]
    fn verify_reads_the_clear_fields_without_any_private_key() {
        let scene = scene();
        let grant = scene.recovery_grant();
        let meta = verify(&grant.bytes, &grant.name, WP, &scene.devices[..]).unwrap();
        assert_eq!(
            meta,
            GrantMeta {
                workpack_id: WP,
                epoch: 1,
                recipient: Recipient::Recovery,
                granted_by: scene.authority.device_id(),
                creation: None,
            }
        );
        assert_eq!(meta.name(), grant.name);
    }

    /// The directory of the scene: the Authority, a lead, and a lead whose PC is inactive.
    fn directory_of(scene: &Scene) -> VerifiedDirectory {
        use crate::directory::{self, DeviceStatus, Directory, DirectoryEntry};
        use kotev_domain::org::Role;

        let entry = |device: &DeviceIdentity, key: u64, role, status| DirectoryEntry {
            device: device.public().unwrap(),
            key_id: id(key),
            role,
            status,
        };
        let listed = Directory {
            org_id: id(71),
            serial: 1,
            recovery_public: scene.recovery.public().unwrap(),
            recovery_change: None,
            earlier_recovery_changes: Vec::new(),
            earlier_attested: None,
            devices: vec![
                entry(&scene.authority, 1, Role::Authority, DeviceStatus::Active),
                entry(&scene.member, 3, Role::DepartmentLead, DeviceStatus::Active),
                entry(&scene.other, 4, Role::DepartmentLead, DeviceStatus::Inactive),
            ],
        };
        let signed = directory::sign(&listed, &scene.authority, kotev_domain::org::Package::Core).unwrap();
        directory::verify(&signed, &scene.authority.public().unwrap().ed25519_public, 0).unwrap()
    }

    #[test]
    fn c_the_first_key_comes_from_the_creator_or_the_authority_and_a_later_key_only_from_the_authority() {
        let scene = scene();
        let directory = directory_of(&scene);
        let content = ContentHash::from_bytes([3; 32]);
        // The lead on PC 103 opened this Work Pack, so its ID is the name of that PC's creation event.
        let created = names::creation_workpack(1, id(103), content);
        let grant = |epoch, granted_by, creation| GrantMeta {
            workpack_id: created,
            epoch,
            recipient: Recipient::Recovery,
            granted_by,
            creation,
        };
        let (authority, creator, inactive, stranger) = (id(101), id(103), id(104), id(900));
        let allowed = |epoch: u32, creation| {
            [authority, creator, inactive, stranger]
                .map(|device| may_grant(&directory, &grant(epoch, device, creation)))
        };

        assert_eq!(allowed(1, Some(content)), [true, true, false, false], "epoch 1: its creator, and the Authority");
        assert_eq!(allowed(1, None), [true, false, false, false], "a member that cannot show it created the Work Pack");
        let another = Some(ContentHash::from_bytes([4; 32]));
        assert_eq!(allowed(1, another), [true, false, false, false], "a creation event the Work Pack is not named by");
        assert_eq!(allowed(2, Some(content)), [true, false, false, false], "a rotated epoch: the Authority only");
        assert_eq!(allowed(u32::MAX, Some(content)), [true, false, false, false]);
        assert_eq!(allowed(0, Some(content)), [false; 4], "no tender has an epoch 0");
    }

    /// ADR-0053: the one grant of a later key that a device other than the Authority's may sign.
    #[test]
    fn adr_0053_a_later_key_goes_from_any_active_pc_to_the_authoritys_own_slot_and_to_no_other() {
        let scene = scene();
        let directory = directory_of(&scene);
        let (authority, member, inactive, stranger) = (id(101), id(103), id(104), id(900));
        let grant =
            |epoch, recipient, granted_by| GrantMeta { workpack_id: WP, epoch, recipient, granted_by, creation: None };
        let allowed = |epoch, recipient| {
            [authority, member, inactive, stranger]
                .map(|device| may_grant(&directory, &grant(epoch, recipient, device)))
        };

        let to_the_authority = Recipient::Device(authority);
        assert_eq!(allowed(2, to_the_authority), [true, true, false, false], "an active device, to the Authority's");
        assert_eq!(allowed(u32::MAX, to_the_authority), [true, true, false, false]);
        assert_eq!(
            allowed(2, Recipient::Device(member)),
            [true, false, false, false],
            "to a member: the Authority only"
        );
        assert_eq!(allowed(2, Recipient::Device(inactive)), [true, false, false, false]);
        assert_eq!(
            allowed(2, Recipient::Recovery),
            [true, false, false, false],
            "the recovery slot: the Authority only"
        );
        assert_eq!(allowed(1, to_the_authority), [true, false, false, false], "the first key keeps its own rule");
        assert_eq!(allowed(0, to_the_authority), [false; 4], "no tender has an epoch 0");
    }

    #[test]
    fn c_a_first_key_grant_carries_the_creation_hash_under_the_signature() {
        let scene = scene();
        let content = ContentHash::from_bytes([3; 32]);
        let member = scene.member.public().unwrap();
        let grant = issue(&scene.key, GrantTo::Device(&member), &scene.other, Some(content), &scene.entropy).unwrap();
        let text = String::from_utf8(grant.bytes.clone()).unwrap();
        assert!(
            text.contains(&format!(
                "\"granted_by\":\"{}\",\"creation\":\"{content}\",\"signature\"",
                id::<DeviceId>(104)
            ))
        );

        let (_, signed) = accept(&grant.bytes, &grant.name, WP, &scene.devices[..], &scene.member).unwrap();
        assert_eq!(signed.creation, Some(content));

        // Another member's hash put in its place, or the hash taken out, breaks the signature.
        let swapped = text.replace(&content.to_string(), &ContentHash::from_bytes([4; 32]).to_string());
        let stripped = text.replace(&format!(",\"creation\":\"{content}\""), "");
        let spelled_null = text.replace(&format!("\"{content}\""), "null");
        for (case, bytes, refusal) in [
            ("swapped", swapped, BAD_SIGNATURE),
            ("stripped", stripped, BAD_SIGNATURE),
            ("spelled as null", spelled_null, NOT_CANONICAL),
        ] {
            assert_ne!(bytes, text, "{case}");
            assert_eq!(scene.accept(bytes.as_bytes(), &grant.name, &scene.member), Err(refusal), "{case}");
        }
    }

    #[test]
    fn adr_0055_grant_scheme_and_hybrid_combiner_bind_classical_pq_and_context() {
        assert_eq!(GrantScheme::from_version(1), Some(GrantScheme::X25519HpkeV1));
        assert_eq!(GrantScheme::from_version(2), Some(GrantScheme::HybridXWingV2));
        assert_eq!(GrantScheme::from_version(99), None);
        assert_eq!(GrantScheme::HybridXWingV2.version(), 2);
        assert_eq!(XWING_LABEL, &[0x5c, 0x2e, 0x2f, 0x2f, 0x5e, 0x5c]);
        const { assert!(MAX_GRANT_BYTES >= 4096) };

        let (ss_m, ss_x, ct_x, pk_x) = ([1u8; 32], [2u8; 32], [3u8; 32], [4u8; 32]);
        let direct = xwing_combiner(&ss_m, &ss_x, &ct_x, &pk_x);
        let mut expected = Sha3_256::new();
        expected.update([ss_m, ss_x, ct_x, pk_x].concat());
        expected.update(b"\\.//^\\");
        assert_eq!(direct.as_slice(), expected.finalize().as_slice());

        let ctx_a = Framed::new("KotevIQ/test/ctx", &[b"wp-a"]);
        let ctx_b = Framed::new("KotevIQ/test/ctx", &[b"wp-b"]);
        let base = combine_hybrid_shared_secret(&ss_m, &ss_x, &ct_x, &pk_x, &ctx_a);
        assert_eq!(base.as_slice(), combine_hybrid_shared_secret(&ss_m, &ss_x, &ct_x, &pk_x, &ctx_a).as_slice());
        assert_ne!(base.as_slice(), combine_hybrid_shared_secret(&[9; 32], &ss_x, &ct_x, &pk_x, &ctx_a).as_slice());
        assert_ne!(base.as_slice(), combine_hybrid_shared_secret(&ss_m, &[9; 32], &ct_x, &pk_x, &ctx_a).as_slice());
        assert_ne!(base.as_slice(), combine_hybrid_shared_secret(&ss_m, &ss_x, &[9; 32], &pk_x, &ctx_a).as_slice());
        assert_ne!(base.as_slice(), combine_hybrid_shared_secret(&ss_m, &ss_x, &ct_x, &[9; 32], &ctx_a).as_slice());
        assert_ne!(base.as_slice(), combine_hybrid_shared_secret(&ss_m, &ss_x, &ct_x, &pk_x, &ctx_b).as_slice());
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]

        #[test]
        fn arbitrary_bytes_never_panic_and_are_never_a_grant(bytes in proptest::collection::vec(any::<u8>(), 0..600)) {
            let scene = scene();
            let name = ObjectName::key_grant(1, scene.member.device_id());
            prop_assert!(scene.accept(&bytes, &name, &scene.member).is_err());
        }
    }
}
