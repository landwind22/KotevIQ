//! Device identity: each registered PC has one Ed25519 signing key and one X25519 key pair.
//!
//! The private half stays on the PC, in the OS keystore. The public half is what the other
//! PCs hold, and it is the only thing a signature or a wrapped key is checked against.

use std::fmt;

use kotev_app::ports::PortResult;
use kotev_domain::ids::{DeviceId, KeyId};
use kotev_domain::org::Role;
use serde::{Deserialize, Serialize};
use zeroize::{ZeroizeOnDrop, Zeroizing};

use crate::entropy::Entropy;
use crate::framing::Framed;
use crate::recovery::RecoveryPublic;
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

    /// The recovery key the signed directory lists, which an attestation must verify under.
    /// A bare list of devices has none, so nothing opens attested against it.
    fn recovery(&self) -> Option<RecoveryPublic> {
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
