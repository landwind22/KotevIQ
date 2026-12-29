//! Device identity: each registered PC has one Ed25519 signing key and one X25519 key pair.
//!
//! The private half stays on the PC, in the OS keystore. The public half is what the other
//! PCs hold, and it is the only thing a signature or a wrapped key is checked against.

use std::fmt;

use kotev_app::ports::PortResult;
use kotev_domain::ids::{Attestation, DeviceId, EventId, KeyId};
use kotev_domain::org::Role;
use serde::{Deserialize, Serialize};
use zeroize::{ZeroizeOnDrop, Zeroizing};

use crate::entropy::Entropy;
use crate::framing::Framed;
use crate::readable;
use crate::signature::{Signature, SigningKey, VerifyingKey};
use crate::wrap::{AgreementPublic, AgreementSecret};

/// The private keys of this PC. Wiped when dropped, never printed.
pub struct DeviceIdentity {
    device_id: DeviceId,
    signing: SigningKey,
    agreement: AgreementSecret,
}

// Both key fields wipe themselves on drop, which is what this marker claims.
impl ZeroizeOnDrop for DeviceIdentity {}

impl DeviceIdentity {
    /// Makes the two keys of a PC that is being registered.
    pub fn generate(device_id: DeviceId, entropy: &dyn Entropy) -> PortResult<Self> {
        Ok(Self { device_id, signing: SigningKey::generate(entropy)?, agreement: AgreementSecret::generate(entropy)? })
    }

    /// The ID this PC was registered under.
    pub const fn device_id(&self) -> DeviceId {
        self.device_id
    }

    /// What this PC registers with its organisation and the other PCs keep.
    pub fn public(&self) -> PortResult<DevicePublic> {
        Ok(DevicePublic {
            device_id: self.device_id,
            ed25519_public: self.signing.verifying_key(),
            x25519_public: self.agreement.public()?,
        })
    }

    /// The 64 secret bytes to keep in the OS keystore: the signing seed, then the X25519 key.
    pub fn to_keystore_bytes(&self) -> Zeroizing<[u8; 64]> {
        let mut bytes = Zeroizing::new([0u8; 64]);
        bytes[..32].copy_from_slice(&*self.signing.to_seed());
        bytes[32..].copy_from_slice(self.agreement.as_bytes());
        bytes
    }

    /// Rebuilds the identity from the bytes [`Self::to_keystore_bytes`] gave.
    pub fn from_keystore_bytes(device_id: DeviceId, bytes: &[u8; 64]) -> Self {
        let (mut signing, mut agreement) = (Zeroizing::new([0u8; 32]), Zeroizing::new([0u8; 32]));
        signing.copy_from_slice(&bytes[..32]);
        agreement.copy_from_slice(&bytes[32..]);
        Self { device_id, signing: SigningKey::from_seed(&signing), agreement: AgreementSecret::from_bytes(&agreement) }
    }

    /// Signs a framed message as this PC. The key never leaves the identity, so no caller
    /// has to rebuild it from keystore bytes.
    pub fn sign(&self, message: &Framed) -> Signature {
        self.signing.sign(message)
    }

    pub(crate) const fn signing(&self) -> &SigningKey {
        &self.signing
    }

    pub(crate) const fn agreement(&self) -> &AgreementSecret {
        &self.agreement
    }
}

impl fmt::Debug for DeviceIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The keys are left out on purpose.
        f.debug_struct("DeviceIdentity").field("device_id", &self.device_id).finish_non_exhaustive()
    }
}

/// The public keys of one registered PC, as JSON with both keys in base64.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DevicePublic {
    /// The registered PC.
    pub device_id: DeviceId,
    /// Checks the signatures on this PC's envelopes.
    pub ed25519_public: VerifyingKey,
    /// Receives the content keys wrapped for this PC.
    pub x25519_public: AgreementPublic,
}

const FINGERPRINT_PURPOSE: &str = "KotevIQ/device-public/fingerprint/v1";

impl DevicePublic {
    /// The short code a key holder reads aloud so the Authority can tell that this PC's keys
    /// arrived unchanged (ADR-0039).
    ///
    /// It covers the ID and both keys. A code of the signing key alone would still match after
    /// someone replaced the other key, and every tender key is wrapped for that one.
    pub fn fingerprint_code(&self) -> String {
        readable::fingerprint(FINGERPRINT_PURPOSE, &self.fingerprint_fields().each_ref().map(Vec::as_slice))
    }

    /// Whether `typed` is this PC's [`Self::fingerprint_code`], with the same tolerance and the same
    /// refusal of a slip as [`VerifyingKey::has_fingerprint_code`].
    pub fn has_fingerprint_code(&self, typed: &str) -> PortResult<bool> {
        let fields = self.fingerprint_fields();
        readable::is_fingerprint(FINGERPRINT_PURPOSE, &fields.each_ref().map(Vec::as_slice), typed)
    }

    fn fingerprint_fields(&self) -> [Vec<u8>; 3] {
        [
            self.device_id.get().get().into_bytes().to_vec(),
            self.ed25519_public.to_bytes().to_vec(),
            self.x25519_public.to_bytes().to_vec(),
        ]
    }
}

/// The registered devices of an organisation.
///
/// The directory answers one question: which public keys belong to a device ID. It keeps a
/// removed device's keys, because that device's earlier events must still verify. Whether a
/// device may write now is the tender's own decision: a rotation on its spine removes it.
pub trait DeviceDirectory: Send + Sync {
    /// `None` when no device with this ID was ever registered.
    fn device(&self, device_id: DeviceId) -> PortResult<Option<DevicePublic>>;
}

/// The key and office the signed directory lists each device with. Entries never change once
/// listed, so an event's author and the devices a body names are checked against this alone.
pub trait Offices: DeviceDirectory {
    /// `None` when no device with this ID was ever registered.
    fn office(&self, device_id: DeviceId) -> PortResult<Option<(KeyId, Role)>>;

    /// The word of the organisation's recovery kit on the event, of whose envelope `attached` is a part: `attached`
    /// when it is of the kit in force, or the kit's word on the list of events that earlier kits attested
    /// ([`crate::directory::EarlierAttested`]). A bare list of devices has no kit, so nothing opens attested against it.
    fn attested(&self, _event_id: EventId, _attached: Option<Attestation>) -> Option<Attestation> {
        None
    }
}

/// A fixed list of devices is a directory. An organisation has at most seven.
impl DeviceDirectory for [DevicePublic] {
    fn device(&self, device_id: DeviceId) -> PortResult<Option<DevicePublic>> {
        Ok(self.iter().find(|device| device.device_id == device_id).copied())
    }
}

#[cfg(test)]
mod tests {
    use kotev_testkit::fixtures::id;

    use super::*;
    use crate::entropy::SeededEntropy;

    #[test]
    fn adr_0039_the_code_of_a_pc_changes_with_its_id_and_with_either_key() {
        let entropy = SeededEntropy::new(31);
        let own = DeviceIdentity::generate(id(1), &entropy).unwrap().public().unwrap();
        let other = DeviceIdentity::generate(id(2), &entropy).unwrap().public().unwrap();
        let code = own.fingerprint_code();
        assert_eq!(own.has_fingerprint_code(&code.to_lowercase().replace('-', " ")), Ok(true));
        assert_eq!(code.replace('-', "").len(), 32, "{code}");
        for altered in [
            DevicePublic { device_id: other.device_id, ..own },
            DevicePublic { ed25519_public: other.ed25519_public, ..own },
            DevicePublic { x25519_public: other.x25519_public, ..own },
        ] {
            assert_eq!(altered.has_fingerprint_code(&code), Ok(false), "{altered:?}");
        }
        // The Authority's code is of its signing key alone. Neither is read as the other.
        assert!(own.has_fingerprint_code(&own.ed25519_public.fingerprint_code()).is_err());
    }

    #[test]
    fn a_device_gets_two_independent_keys_and_no_two_devices_share_one() {
        let entropy = SeededEntropy::new(20);
        let first = DeviceIdentity::generate(id(101), &entropy).unwrap().public().unwrap();
        let second = DeviceIdentity::generate(id(102), &entropy).unwrap().public().unwrap();

        assert_ne!(first.ed25519_public, second.ed25519_public);
        assert_ne!(first.x25519_public, second.x25519_public);
        assert_ne!(first.ed25519_public.to_bytes(), first.x25519_public.to_bytes());
    }

    #[test]
    fn the_public_part_serialises_with_base64_keys_and_round_trips() {
        let public = DeviceIdentity::generate(id(101), &SeededEntropy::new(21)).unwrap().public().unwrap();
        let json = serde_json::to_value(public).unwrap();

        assert_eq!(json["device_id"], id::<DeviceId>(101).to_string());
        assert_eq!(json["ed25519_public"].as_str().map(str::len), Some(44));
        assert_eq!(json["x25519_public"].as_str().map(str::len), Some(44));
        assert_eq!(json.as_object().map(serde_json::Map::len), Some(3));
        assert_eq!(serde_json::from_value::<DevicePublic>(json).unwrap(), public);
    }

    #[test]
    fn a_public_part_with_an_extra_or_malformed_field_is_refused() {
        let public = DeviceIdentity::generate(id(101), &SeededEntropy::new(22)).unwrap().public().unwrap();
        let mut extra = serde_json::to_value(public).unwrap();
        extra["private"] = "x".into();
        assert!(serde_json::from_value::<DevicePublic>(extra).is_err());

        let mut short = serde_json::to_value(public).unwrap();
        short["ed25519_public"] = "AAAA".into();
        assert!(serde_json::from_value::<DevicePublic>(short).is_err());
    }

    #[test]
    fn an_identity_survives_the_keystore_round_trip() {
        let identity = DeviceIdentity::generate(id(101), &SeededEntropy::new(23)).unwrap();
        let restored = DeviceIdentity::from_keystore_bytes(id(101), &identity.to_keystore_bytes());

        assert_eq!(restored.public().unwrap(), identity.public().unwrap());
        let message = Framed::new("test", &[b"m"]);
        assert_eq!(identity.public().unwrap().ed25519_public.verify(&message, &restored.sign(&message)), Ok(()));
    }

    #[test]
    fn an_identity_prints_as_redacted() {
        let identity = DeviceIdentity::generate(id(101), &SeededEntropy::new(24)).unwrap();
        assert_eq!(format!("{identity:?}"), format!("DeviceIdentity {{ device_id: {:?}, .. }}", identity.device_id()));
    }

    #[test]
    fn a_list_of_devices_answers_only_for_the_devices_in_it() {
        let entropy = SeededEntropy::new(25);
        let known = DeviceIdentity::generate(id(101), &entropy).unwrap().public().unwrap();
        let directory = [known];

        assert_eq!(directory.device(id(101)), Ok(Some(known)));
        assert_eq!(directory.device(id(102)), Ok(None));
    }
}
