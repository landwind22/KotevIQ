//! Sharing a content key with one device: the key is sealed to that device's X25519 public key.
//!
//! # Which construction, and why
//!
//! This is HPKE in base mode (RFC 9180) with DHKEM(X25519, HKDF-SHA256), HKDF-SHA256 and
//! ChaCha20-Poly1305, from the `hpke` crate. The alternative was a libsodium sealed box from
//! `crypto_box`. HPKE was chosen because:
//!
//! - it is an IETF standard with published test vectors, and the tests below reproduce the
//!   RFC 9180 appendix A.2.1 vector byte for byte through the same two functions the product uses;
//! - its `info` input binds the Work Pack, the epoch and the receiving device into the key
//!   schedule, so a wrapped key moved to another tender, epoch or device does not open;
//! - `hpke` 0.15 builds on the same `x25519-dalek`, `chacha20poly1305` and `sha2` releases as
//!   the rest of the workspace, while the stable `crypto_box` dates from 2023.
//!
//! Neither crate states a paid audit of the release in use. Base mode does not authenticate
//! the sender. That comes from the key grant: a wrapped key travels in a grant signed by the
//! device that grants it ([`crate::grant`]).

use std::fmt;

use hpke::{Deserializable as _, Kem as _, OpModeR, OpModeS, Serializable as _};
use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use kotev_domain::ids::DeviceId;
use serde::{Deserialize, Serialize};
use zeroize::{ZeroizeOnDrop, Zeroizing};

use crate::b64;
use crate::content_key::{ContentKey, ContentKeyId, KEY_LEN, TAG_LEN, secret_array};
use crate::device::{DeviceIdentity, DevicePublic};
use crate::entropy::{Entropy, with_rng};
use crate::framing::Framed;

type Kem = hpke::kem::X25519HkdfSha256;
type Kdf = hpke::kdf::HkdfSha256;
type Aead = hpke::aead::ChaCha20Poly1305;

const INFO_DOMAIN: &str = "KotevIQ/content-key-wrap/v1";
const RECOVERY_INFO_DOMAIN: &str = "KotevIQ/content-key-wrap/recovery/v1";
const ENCAPSULATED_LEN: usize = 32;
/// A sealed content key: the encapsulated key, the 32 key bytes and the tag.
pub(crate) const SEALED_LEN: usize = ENCAPSULATED_LEN + KEY_LEN + TAG_LEN;

/// The key could not be sealed to the recipient's public key.
pub const WRAP_FAILED: PortError = PortError::new(PortErrorKind::Invalid, "key wrap recipient");
/// The wrapped key names another device.
pub const WRAPPED_FOR_ANOTHER_DEVICE: PortError =
    PortError::new(PortErrorKind::Denied, "wrapped key for another device");
/// The wrapped key is not base64 of the right length.
pub const WRAPPED_MALFORMED: PortError = PortError::new(PortErrorKind::Corrupt, "wrapped key malformed");
/// The wrapped key does not open for this device, Work Pack and epoch.
pub const WRAPPED_REJECTED: PortError = PortError::new(PortErrorKind::Corrupt, "wrapped key");
/// The bytes are not an X25519 key.
pub const BAD_AGREEMENT_KEY: PortError = PortError::new(PortErrorKind::Invalid, "agreement key");

/// A device's X25519 public key. Its text form is base64 of the 32 key bytes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct AgreementPublic([u8; 32]);

impl AgreementPublic {
    /// Wraps 32 key bytes. A key that cannot be used is refused when a content key is wrapped for it.
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// The 32 key bytes.
    pub const fn to_bytes(&self) -> [u8; 32] {
        self.0
    }
}

impl TryFrom<String> for AgreementPublic {
    type Error = PortError;
    fn try_from(text: String) -> PortResult<Self> {
        b64::decode_array(&text).map(Self).ok_or(BAD_AGREEMENT_KEY)
    }
}

impl From<AgreementPublic> for String {
    fn from(key: AgreementPublic) -> Self {
        b64::encode(&key.0)
    }
}

impl fmt::Debug for AgreementPublic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AgreementPublic({})", b64::encode(&self.0))
    }
}

/// A device's X25519 private key. The bytes are kept here, on the heap so that a move leaves no
/// copy, and wiped on drop; the library's key object is built only for the length of one call.
#[derive(ZeroizeOnDrop)]
pub(crate) struct AgreementSecret(Box<[u8; 32]>);

impl AgreementSecret {
    pub(crate) fn generate(entropy: &dyn Entropy) -> PortResult<Self> {
        let mut secret = Self(Box::new([0; 32]));
        entropy.fill(secret.0.as_mut_slice())?;
        Ok(secret)
    }

    pub(crate) fn from_bytes(bytes: &[u8; 32]) -> Self {
        let mut secret = Self(Box::new([0; 32]));
        secret.0.copy_from_slice(bytes);
        secret
    }

    /// RFC 9180 `DeriveKeyPair`: a key that depends only on `keying_material`.
    pub(crate) fn derive(keying_material: &[u8]) -> Self {
        let mut secret = Self(Box::new([0; 32]));
        Kem::derive_keypair(keying_material).0.write_exact(secret.0.as_mut_slice());
        secret
    }

    pub(crate) fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    fn key(&self) -> PortResult<<Kem as hpke::Kem>::PrivateKey> {
        <Kem as hpke::Kem>::PrivateKey::from_bytes(self.0.as_slice()).map_err(|_| BAD_AGREEMENT_KEY)
    }

    pub(crate) fn public(&self) -> PortResult<AgreementPublic> {
        let mut public = [0u8; 32];
        Kem::sk_to_pk(&self.key()?).write_exact(&mut public);
        Ok(AgreementPublic(public))
    }
}

/// A content key sealed to one device's public key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrappedKey {
    /// The device whose private key opens it.
    pub device_id: DeviceId,
    /// Base64 of the sealed key.
    pub sealed: String,
}

/// Seals a content key so that only `recipient` can open it, and only as the key of the same
/// Work Pack and epoch.
pub fn wrap_key(key: &ContentKey, recipient: &DevicePublic, entropy: &dyn Entropy) -> PortResult<WrappedKey> {
    let info = info(key.id(), recipient.device_id);
    let sealed = seal(key, &recipient.x25519_public, &info, entropy)?;
    Ok(WrappedKey { device_id: recipient.device_id, sealed })
}

/// Opens a key wrapped for this device. `id` says which key the caller expects: a wrapped
/// key made for another Work Pack or another epoch is refused.
pub fn unwrap_key(wrapped: &WrappedKey, id: ContentKeyId, device: &DeviceIdentity) -> PortResult<ContentKey> {
    if wrapped.device_id != device.device_id() {
        return Err(WRAPPED_FOR_ANOTHER_DEVICE);
    }
    open(&wrapped.sealed, id, device.agreement(), &info(id, wrapped.device_id))
}

/// Seals a content key to the organisation's recovery slot, for its Work Pack and epoch only.
pub(crate) fn wrap_for_recovery(
    key: &ContentKey,
    recovery: &AgreementPublic,
    entropy: &dyn Entropy,
) -> PortResult<String> {
    seal(key, recovery, &recovery_info(key.id()), entropy)
}

/// Opens a key sealed to the recovery slot, with the agreement key derived from the recovery key.
pub(crate) fn unwrap_with_recovery(
    sealed: &str,
    id: ContentKeyId,
    recovery: &AgreementSecret,
) -> PortResult<ContentKey> {
    open(sealed, id, recovery, &recovery_info(id))
}

fn info(id: ContentKeyId, recipient: DeviceId) -> Framed {
    Framed::new(
        INFO_DOMAIN,
        &[&id.workpack_id.to_bytes(), &id.epoch.to_be_bytes(), &recipient.get().get().into_bytes()],
    )
}

fn recovery_info(id: ContentKeyId) -> Framed {
    Framed::new(RECOVERY_INFO_DOMAIN, &[&id.workpack_id.to_bytes(), &id.epoch.to_be_bytes()])
}

/// The sealed key as base64. `info` is what ties it to one Work Pack, epoch and recipient.
fn seal(key: &ContentKey, recipient: &AgreementPublic, info: &Framed, entropy: &dyn Entropy) -> PortResult<String> {
    hpke_seal(recipient, info.as_bytes(), &[], key.secret(), entropy).map(|sealed| b64::encode(&sealed))
}

fn open(sealed: &str, id: ContentKeyId, secret: &AgreementSecret, info: &Framed) -> PortResult<ContentKey> {
    let sealed: [u8; SEALED_LEN] = b64::decode_array(sealed).ok_or(WRAPPED_MALFORMED)?;
    let secret = hpke_open(secret, info.as_bytes(), &[], &sealed).ok_or(WRAPPED_REJECTED)?;
    secret_array(&secret).map(|secret| ContentKey::from_secret(id, &secret)).ok_or(WRAPPED_REJECTED)
}

/// Seals arbitrary bytes to one device. `purpose` binds the ciphertext to one use, so a
/// sealed alert address cannot be opened as another kind of message.
pub fn seal_bytes(
    recipient: &DevicePublic,
    purpose: &Framed,
    plaintext: &[u8],
    entropy: &dyn Entropy,
) -> PortResult<String> {
    hpke_seal(&recipient.x25519_public, purpose.as_bytes(), &[], plaintext, entropy).map(|sealed| b64::encode(&sealed))
}

/// Opens bytes sealed to this device for the same `purpose`.
pub fn open_bytes(device: &DeviceIdentity, purpose: &Framed, sealed: &str) -> PortResult<Vec<u8>> {
    let sealed = b64::decode(sealed).ok_or(WRAPPED_MALFORMED)?;
    hpke_open(device.agreement(), purpose.as_bytes(), &[], &sealed).map(|plain| plain.to_vec()).ok_or(WRAPPED_REJECTED)
}

/// RFC 9180 single-shot `SealBase`. Returns the encapsulated key followed by the ciphertext.
fn hpke_seal(
    recipient: &AgreementPublic,
    info: &[u8],
    associated: &[u8],
    plaintext: &[u8],
    entropy: &dyn Entropy,
) -> PortResult<Vec<u8>> {
    let recipient = <Kem as hpke::Kem>::PublicKey::from_bytes(&recipient.0).map_err(|_| WRAP_FAILED)?;
    let (encapsulated, ciphertext) = with_rng(entropy, |rng| {
        hpke::single_shot_seal_with_rng::<Aead, Kdf, Kem>(&OpModeS::Base, &recipient, info, plaintext, associated, rng)
    })?
    // The one failure here is a recipient key of low order, which gives an all-zero shared secret.
    .map_err(|_| WRAP_FAILED)?;
    let mut sealed = encapsulated.to_bytes().to_vec();
    sealed.extend_from_slice(&ciphertext);
    Ok(sealed)
}

/// RFC 9180 single-shot `OpenBase`.
fn hpke_open(secret: &AgreementSecret, info: &[u8], associated: &[u8], sealed: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    let (encapsulated, ciphertext) = sealed.split_at_checked(ENCAPSULATED_LEN)?;
    let encapsulated = <Kem as hpke::Kem>::EncappedKey::from_bytes(encapsulated).ok()?;
    hpke::single_shot_open::<Aead, Kdf, Kem>(
        &OpModeR::Base,
        &secret.key().ok()?,
        &encapsulated,
        info,
        ciphertext,
        associated,
    )
    .ok()
    .map(Zeroizing::new)
}

#[cfg(test)]
mod tests {
    use kotev_testkit::fixtures::{id, workpack};

    use super::*;
    use crate::entropy::tests::NoEntropy;
    use crate::entropy::{ENTROPY_UNAVAILABLE, SeededEntropy};

    // RFC 9180, appendix A.2.1: DHKEM(X25519, HKDF-SHA256), HKDF-SHA256, ChaCha20Poly1305, base mode.
    const INFO: &str = "4f6465206f6e2061204772656369616e2055726e";
    const IKM_E: &str = "909a9b35d3dc4713a5e72a4da274b55d3d3821a37e5d099e74a647db583a904b";
    const PK_RM: &str = "4310ee97d88cc1f088a5576c77ab0cf5c3ac797f3d95139c6c84b5429c59662a";
    const SK_RM: &str = "8057991eef8f1f1af18f4a9491d16a1ce333f695d4db8e38da75975c4478e0fb";
    const ENC: &str = "1afa08d3dec047a643885163f1180476fa7ddb54c6a8029ea33f95796bf2ac4a";
    const PT: &str = "4265617574792069732074727574682c20747275746820626561757479";
    const AAD_0: &str = "436f756e742d30";
    const CT_0: &str = "1c5250d8034ec2b784ba2cfd69dbdb8af406cfe3ff938e131f0def8c8b60b4db21993c62ce81883d2dd1b51a28";

    fn unhex<const N: usize>(hex_text: &str) -> [u8; N] {
        hex::decode(hex_text).unwrap().try_into().unwrap()
    }

    /// Hands out exactly the bytes it was given, as the RFC's `ikmE`.
    #[derive(Debug)]
    struct Scripted([u8; 32]);

    impl Entropy for Scripted {
        fn fill(&self, out: &mut [u8]) -> PortResult<()> {
            out.copy_from_slice(&self.0);
            Ok(())
        }
    }

    #[test]
    fn rfc_9180_a_2_1_seal_matches_the_test_vector() {
        let sealed = hpke_seal(
            &AgreementPublic(unhex(PK_RM)),
            &hex::decode(INFO).unwrap(),
            &hex::decode(AAD_0).unwrap(),
            &hex::decode(PT).unwrap(),
            &Scripted(unhex(IKM_E)),
        )
        .unwrap();
        assert_eq!(hex::encode(sealed), format!("{ENC}{CT_0}"));
    }

    #[test]
    fn rfc_9180_a_2_1_open_matches_the_test_vector() {
        let secret = AgreementSecret::from_bytes(&unhex(SK_RM));
        assert_eq!(secret.public().unwrap(), AgreementPublic(unhex(PK_RM)));
        let opened = hpke_open(
            &secret,
            &hex::decode(INFO).unwrap(),
            &hex::decode(AAD_0).unwrap(),
            &hex::decode(format!("{ENC}{CT_0}")).unwrap(),
        )
        .unwrap();
        assert_eq!(hex::encode(&*opened), PT);
    }

    #[test]
    fn rfc_9180_a_2_1_derive_key_pair_matches_the_test_vector() {
        const IKM_R: &str = "1ac01f181fdf9f352797655161c58b75c656a6cc2716dcb66372da835542e1df";
        assert_eq!(AgreementSecret::derive(&unhex::<32>(IKM_R)).public().unwrap(), AgreementPublic(unhex(PK_RM)));
    }

    #[test]
    fn a_key_sealed_to_the_recovery_slot_is_bound_to_its_work_pack_and_epoch() {
        let entropy = SeededEntropy::new(16);
        let recovery = AgreementSecret::derive(b"keying material of a test recovery key");
        let key = ContentKey::first(workpack(50), &entropy).unwrap();
        let sealed = wrap_for_recovery(&key, &recovery.public().unwrap(), &entropy).unwrap();

        assert!(unwrap_with_recovery(&sealed, key.id(), &recovery).unwrap().same_as(&key));
        let other_pack = ContentKeyId { workpack_id: workpack(51), epoch: 1 };
        let other_epoch = ContentKeyId { workpack_id: workpack(50), epoch: 2 };
        assert_eq!(unwrap_with_recovery(&sealed, other_pack, &recovery).map(|_| ()), Err(WRAPPED_REJECTED));
        assert_eq!(unwrap_with_recovery(&sealed, other_epoch, &recovery).map(|_| ()), Err(WRAPPED_REJECTED));
        let another = AgreementSecret::derive(b"keying material of another recovery key");
        assert_eq!(unwrap_with_recovery(&sealed, key.id(), &another).map(|_| ()), Err(WRAPPED_REJECTED));
    }

    #[test]
    fn a_key_sealed_to_a_device_does_not_open_as_a_recovery_grant_or_the_reverse() {
        let entropy = SeededEntropy::new(17);
        // One key pair playing both parts, so only the purpose tag can tell the two apart.
        let pc = device(101, &entropy);
        let key = ContentKey::first(workpack(50), &entropy).unwrap();
        let for_device = wrap_key(&key, &pc.public().unwrap(), &entropy).unwrap();
        let for_recovery = wrap_for_recovery(&key, &pc.public().unwrap().x25519_public, &entropy).unwrap();

        assert_eq!(
            unwrap_with_recovery(&for_device.sealed, key.id(), pc.agreement()).map(|_| ()),
            Err(WRAPPED_REJECTED)
        );
        let relabelled = WrappedKey { device_id: pc.device_id(), sealed: for_recovery };
        assert_eq!(unwrap_key(&relabelled, key.id(), &pc).map(|_| ()), Err(WRAPPED_REJECTED));
    }

    fn device(n: u64, entropy: &SeededEntropy) -> DeviceIdentity {
        DeviceIdentity::generate(id(n), entropy).unwrap()
    }

    #[test]
    fn a_wrapped_key_opens_for_its_device_as_the_same_key() {
        let entropy = SeededEntropy::new(10);
        let pc = device(101, &entropy);
        let key = ContentKey::first(workpack(50), &entropy).unwrap();

        let wrapped = wrap_key(&key, &pc.public().unwrap(), &entropy).unwrap();
        let opened = unwrap_key(&wrapped, key.id(), &pc).unwrap();

        assert_eq!(wrapped.device_id, pc.device_id());
        assert!(opened.same_as(&key));
    }

    #[test]
    fn a_wrapped_key_does_not_open_for_another_device() {
        let entropy = SeededEntropy::new(11);
        let (pc, other) = (device(101, &entropy), device(102, &entropy));
        let key = ContentKey::first(workpack(50), &entropy).unwrap();
        let wrapped = wrap_key(&key, &pc.public().unwrap(), &entropy).unwrap();

        assert_eq!(unwrap_key(&wrapped, key.id(), &other).map(|_| ()), Err(WRAPPED_FOR_ANOTHER_DEVICE));
        // Relabelling the entry does not help: the other device's private key cannot open it.
        let relabelled = WrappedKey { device_id: other.device_id(), sealed: wrapped.sealed };
        assert_eq!(unwrap_key(&relabelled, key.id(), &other).map(|_| ()), Err(WRAPPED_REJECTED));
    }

    #[test]
    fn a_wrapped_key_is_bound_to_its_work_pack_and_epoch() {
        let entropy = SeededEntropy::new(12);
        let pc = device(101, &entropy);
        let key = ContentKey::first(workpack(50), &entropy).unwrap();
        let wrapped = wrap_key(&key, &pc.public().unwrap(), &entropy).unwrap();

        let other_pack = ContentKeyId { workpack_id: workpack(51), epoch: 1 };
        let other_epoch = ContentKeyId { workpack_id: workpack(50), epoch: 2 };
        assert_eq!(unwrap_key(&wrapped, other_pack, &pc).map(|_| ()), Err(WRAPPED_REJECTED));
        assert_eq!(unwrap_key(&wrapped, other_epoch, &pc).map(|_| ()), Err(WRAPPED_REJECTED));
    }

    #[test]
    fn a_damaged_wrapped_key_is_refused() {
        let entropy = SeededEntropy::new(13);
        let pc = device(101, &entropy);
        let key = ContentKey::first(workpack(50), &entropy).unwrap();
        let wrapped = wrap_key(&key, &pc.public().unwrap(), &entropy).unwrap();
        let sealed = b64::decode(&wrapped.sealed).unwrap();
        assert_eq!(sealed.len(), SEALED_LEN);

        for position in 0..sealed.len() {
            let mut damaged = sealed.clone();
            damaged[position] ^= 0x01;
            let damaged = WrappedKey { device_id: wrapped.device_id, sealed: b64::encode(&damaged) };
            assert_eq!(unwrap_key(&damaged, key.id(), &pc).map(|_| ()), Err(WRAPPED_REJECTED), "byte {position}");
        }
        for malformed in ["", "AAAA", "not base64", &b64::encode(&sealed[..SEALED_LEN - 1]), &"A".repeat(4096)] {
            let malformed = WrappedKey { device_id: wrapped.device_id, sealed: malformed.to_owned() };
            assert_eq!(unwrap_key(&malformed, key.id(), &pc).map(|_| ()), Err(WRAPPED_MALFORMED));
        }
    }

    #[test]
    fn a_low_order_recipient_key_is_refused_instead_of_leaking_the_key() {
        let entropy = SeededEntropy::new(14);
        let key = ContentKey::first(workpack(50), &entropy).unwrap();
        let hostile =
            DevicePublic { x25519_public: AgreementPublic([0; 32]), ..device(101, &entropy).public().unwrap() };
        assert_eq!(wrap_key(&key, &hostile, &entropy), Err(WRAP_FAILED));
    }

    #[test]
    fn nothing_is_wrapped_when_the_entropy_source_fails() {
        let entropy = SeededEntropy::new(15);
        let pc = device(101, &entropy);
        let key = ContentKey::first(workpack(50), &entropy).unwrap();
        assert_eq!(wrap_key(&key, &pc.public().unwrap(), &NoEntropy), Err(ENTROPY_UNAVAILABLE));
    }

    #[test]
    fn sealed_bytes_open_only_on_the_recipient_device_and_only_for_the_same_purpose() {
        let entropy = SeededEntropy::new(21);
        let recipient = device(101, &entropy);
        let other = device(102, &entropy);
        let purpose = Framed::new("KotevIQ/alert-address/v1", &[b"bid-manager"]);
        let other_purpose = Framed::new("KotevIQ/alert-address/v1", &[b"authority"]);
        let sealed = seal_bytes(&recipient.public().unwrap(), &purpose, b"bid@example.org", &entropy).unwrap();
        assert_eq!(open_bytes(&recipient, &purpose, &sealed).unwrap(), b"bid@example.org");
        assert_eq!(open_bytes(&other, &purpose, &sealed), Err(WRAPPED_REJECTED));
        assert_eq!(open_bytes(&recipient, &other_purpose, &sealed), Err(WRAPPED_REJECTED));
    }

    #[test]
    fn the_agreement_public_key_text_form_is_base64_and_round_trips() {
        let public = AgreementPublic(unhex(PK_RM));
        let json = serde_json::to_string(&public).unwrap();
        assert_eq!(serde_json::from_str::<AgreementPublic>(&json).unwrap(), public);
        assert_eq!(json.len(), 44 + 2);
        assert_eq!(AgreementPublic::try_from("AAAA".to_owned()), Err(BAD_AGREEMENT_KEY));
    }
}
