//! Ed25519 signatures (RFC 8032) over framed messages.
//!
//! A device signs its sync envelopes with one of these keys, and the vendor signs licence
//! files with another. Both sign a [`Framed`] message, whose tag keeps the two apart.

use std::fmt;

use ed25519_dalek::Signer as _;
use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use serde::{Deserialize, Serialize};
use zeroize::{ZeroizeOnDrop, Zeroizing};

use crate::b64;
use crate::digest::sha256;
use crate::entropy::Entropy;
use crate::framing::Framed;
use crate::readable;

/// The signature does not match the message and the key.
pub const BAD_SIGNATURE: PortError = PortError::new(PortErrorKind::Corrupt, "signature");
const FINGERPRINT_PURPOSE: &str = "KotevIQ/verifying-key/fingerprint/v1";

/// The bytes are not an Ed25519 public key this crate accepts.
pub const BAD_PUBLIC_KEY: PortError = PortError::new(PortErrorKind::Invalid, "public key");

/// An Ed25519 private key. It is wiped when dropped and never printed.
pub struct SigningKey(ed25519_dalek::SigningKey);

// The marker below is only as true as the wrapped type, so the compiler checks that too.
// It stops building if the `zeroize` feature of `ed25519-dalek` is ever switched off.
const _: fn() = || {
    fn wiped_on_drop<T: ZeroizeOnDrop>() {}
    wiped_on_drop::<ed25519_dalek::SigningKey>();
};
impl ZeroizeOnDrop for SigningKey {}

impl SigningKey {
    /// Makes a new private key.
    pub fn generate(entropy: &dyn Entropy) -> PortResult<Self> {
        let mut seed = Zeroizing::new([0u8; 32]);
        entropy.fill(seed.as_mut())?;
        Ok(Self::from_seed(&seed))
    }

    /// Rebuilds a key from the 32-byte seed kept in a keystore or a signing device.
    pub fn from_seed(seed: &[u8; 32]) -> Self {
        Self(ed25519_dalek::SigningKey::from_bytes(seed))
    }

    /// The 32-byte seed, for the keystore only.
    pub fn to_seed(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.0.to_bytes())
    }

    /// The public key that checks this key's signatures.
    pub fn verifying_key(&self) -> VerifyingKey {
        VerifyingKey(self.0.verifying_key())
    }

    /// Signs a framed message. There is no way to sign bytes that carry no purpose tag.
    pub fn sign(&self, message: &Framed) -> Signature {
        Signature(self.sign_raw(message.as_bytes()))
    }

    fn sign_raw(&self, message: &[u8]) -> [u8; 64] {
        self.0.sign(message).to_bytes()
    }
}

impl fmt::Debug for SigningKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SigningKey(<redacted>)")
    }
}

/// An Ed25519 public key. Its text form is base64 of the 32 key bytes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct VerifyingKey(ed25519_dalek::VerifyingKey);

impl VerifyingKey {
    /// Refuses bytes that are not a curve point, and the few low-order points under which
    /// one signature verifies for many messages.
    pub fn from_bytes(bytes: &[u8; 32]) -> PortResult<Self> {
        match ed25519_dalek::VerifyingKey::from_bytes(bytes) {
            Ok(key) if !key.is_weak() => Ok(Self(key)),
            _ => Err(BAD_PUBLIC_KEY),
        }
    }

    /// The 32 key bytes.
    pub fn to_bytes(&self) -> [u8; 32] {
        self.0.to_bytes()
    }

    /// Succeeds only when `signature` was made over exactly this message by this key's private half.
    pub fn verify(&self, message: &Framed, signature: &Signature) -> PortResult<()> {
        self.verify_raw(message.as_bytes(), &signature.0)
    }

    /// A short code for this key that two people can read to each other, to check that a PC
    /// holds the right key before it pins it.
    ///
    /// The code is the first 128 bits of a tagged SHA-256 of the key, in the same groups of
    /// five as a recovery share: 32 characters with a checksum at the end. Two different keys
    /// with one code would take about 2^128 tries to find.
    pub fn fingerprint_code(&self) -> String {
        let digest = sha256(Framed::new(FINGERPRINT_PURPOSE, &[&self.to_bytes()]).as_bytes());
        readable::encode(FINGERPRINT_PURPOSE, &digest[..16]).to_string()
    }

    /// Whether `typed` is this key's [`Self::fingerprint_code`] as a person typed it.
    ///
    /// Case, dashes, spaces and the look-alike letters the code format reads as digits are
    /// tolerated, and nothing else. A slip of the hand fails the code's own checksum and is
    /// refused with that reason, so a typing error is told apart from another key's code.
    pub fn has_fingerprint_code(&self, typed: &str) -> PortResult<bool> {
        let claimed = readable::decode::<16>(FINGERPRINT_PURPOSE, typed)?;
        let digest = sha256(Framed::new(FINGERPRINT_PURPOSE, &[&self.to_bytes()]).as_bytes());
        Ok(claimed[..] == digest[..16])
    }

    fn verify_raw(&self, message: &[u8], signature: &[u8; 64]) -> PortResult<()> {
        // The strict check also refuses a signature in a non-canonical form, so a third
        // party cannot produce a second valid signature for the same message.
        self.0.verify_strict(message, &ed25519_dalek::Signature::from_bytes(signature)).map_err(|_| BAD_SIGNATURE)
    }
}

impl TryFrom<String> for VerifyingKey {
    type Error = PortError;
    fn try_from(text: String) -> PortResult<Self> {
        b64::decode_array(&text).ok_or(BAD_PUBLIC_KEY).and_then(|bytes| Self::from_bytes(&bytes))
    }
}

impl From<VerifyingKey> for String {
    fn from(key: VerifyingKey) -> Self {
        b64::encode(&key.to_bytes())
    }
}

impl fmt::Debug for VerifyingKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "VerifyingKey({})", b64::encode(&self.to_bytes()))
    }
}

/// An Ed25519 signature: 64 bytes. Its text form is base64.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Signature([u8; 64]);

impl Signature {
    /// Wraps 64 signature bytes. Nothing is checked until the signature is verified.
    pub const fn from_bytes(bytes: [u8; 64]) -> Self {
        Self(bytes)
    }

    /// The 64 signature bytes.
    pub const fn to_bytes(&self) -> [u8; 64] {
        self.0
    }
}

impl TryFrom<String> for Signature {
    type Error = PortError;
    fn try_from(text: String) -> PortResult<Self> {
        b64::decode_array(&text).map(Self).ok_or(BAD_SIGNATURE)
    }
}

impl From<Signature> for String {
    fn from(signature: Signature) -> Self {
        b64::encode(&signature.0)
    }
}

impl fmt::Debug for Signature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Signature({})", b64::encode(&self.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entropy::SeededEntropy;
    use crate::entropy::tests::NoEntropy;

    fn unhex<const N: usize>(hex_text: &str) -> [u8; N] {
        hex::decode(hex_text).unwrap().try_into().unwrap()
    }

    const RFC_8032_TEST_1_SECRET: &str = "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60";
    const RFC_8032_TEST_1_PUBLIC: &str = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";
    const RFC_8032_TEST_1_SIGNATURE: &str = "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155\
                                             5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b";

    #[test]
    fn rfc_8032_test_vector_1_signs_and_verifies() {
        let key = SigningKey::from_seed(&unhex(RFC_8032_TEST_1_SECRET));
        assert_eq!(key.verifying_key().to_bytes(), unhex(RFC_8032_TEST_1_PUBLIC));
        assert_eq!(key.sign_raw(b""), unhex(RFC_8032_TEST_1_SIGNATURE));
        let public = VerifyingKey::from_bytes(&unhex(RFC_8032_TEST_1_PUBLIC)).unwrap();
        assert_eq!(public.verify_raw(b"", &unhex(RFC_8032_TEST_1_SIGNATURE)), Ok(()));
        assert_eq!(public.verify_raw(b"x", &unhex(RFC_8032_TEST_1_SIGNATURE)), Err(BAD_SIGNATURE));
    }

    #[test]
    fn a_signature_verifies_only_for_its_own_message_tag_and_key() {
        let entropy = SeededEntropy::new(1);
        let key = SigningKey::generate(&entropy).unwrap();
        let other = SigningKey::generate(&entropy).unwrap();
        let message = Framed::new("test/a", &[b"payload"]);
        let signature = key.sign(&message);

        assert_eq!(key.verifying_key().verify(&message, &signature), Ok(()));
        assert_eq!(key.verifying_key().verify(&Framed::new("test/a", &[b"payloae"]), &signature), Err(BAD_SIGNATURE));
        assert_eq!(key.verifying_key().verify(&Framed::new("test/b", &[b"payload"]), &signature), Err(BAD_SIGNATURE));
        assert_eq!(other.verifying_key().verify(&message, &signature), Err(BAD_SIGNATURE));
    }

    #[test]
    fn every_flipped_signature_bit_is_refused() {
        let key = SigningKey::generate(&SeededEntropy::new(2)).unwrap();
        let message = Framed::new("test", &[b"payload"]);
        let good = key.sign(&message).to_bytes();
        for bit in 0..good.len() * 8 {
            let mut bad = good;
            bad[bit / 8] ^= 1 << (bit % 8);
            assert_eq!(
                key.verifying_key().verify(&message, &Signature::from_bytes(bad)),
                Err(BAD_SIGNATURE),
                "bit {bit}"
            );
        }
    }

    #[test]
    fn a_key_survives_the_keystore_round_trip() {
        let key = SigningKey::generate(&SeededEntropy::new(3)).unwrap();
        let restored = SigningKey::from_seed(&key.to_seed());
        assert_eq!(restored.verifying_key(), key.verifying_key());
    }

    #[test]
    fn the_public_key_text_form_is_base64_and_round_trips() {
        let public = VerifyingKey::from_bytes(&unhex(RFC_8032_TEST_1_PUBLIC)).unwrap();
        let json = serde_json::to_string(&public).unwrap();
        assert_eq!(json, "\"11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo=\"");
        assert_eq!(serde_json::from_str::<VerifyingKey>(&json).unwrap(), public);
    }

    #[test]
    fn the_signature_text_form_is_base64_of_64_bytes_and_round_trips() {
        let signature = Signature::from_bytes(unhex(RFC_8032_TEST_1_SIGNATURE));
        let json = serde_json::to_string(&signature).unwrap();
        assert_eq!(json.len(), 88 + 2);
        assert_eq!(serde_json::from_str::<Signature>(&json).unwrap(), signature);
        for text in ["\"\"", "\"AAAA\"", &json.replace('=', "")] {
            assert!(serde_json::from_str::<Signature>(text).is_err(), "{text}");
        }
    }

    #[test]
    fn the_fingerprint_code_is_short_stable_and_different_for_every_key() {
        let entropy = SeededEntropy::new(5);
        let key = SigningKey::generate(&entropy).unwrap().verifying_key();
        let other = SigningKey::generate(&entropy).unwrap().verifying_key();
        let code = key.fingerprint_code();

        assert_eq!(code, key.fingerprint_code());
        assert_ne!(code, other.fingerprint_code());
        assert_eq!(code.replace('-', "").len(), 32, "{code}");
        assert_eq!(code.split('-').filter(|group| group.len() == 5).count(), 6, "{code}");
        // It reads back as the first 16 bytes of the tagged hash, and as nothing else.
        let payload = readable::decode::<16>(FINGERPRINT_PURPOSE, &code.to_lowercase()).unwrap();
        assert_eq!(payload[..], sha256(Framed::new(FINGERPRINT_PURPOSE, &[&key.to_bytes()]).as_bytes())[..16]);
        assert_ne!(payload[..], key.to_bytes()[..16], "the code is a hash, not the key");
    }

    #[test]
    fn a_malformed_or_weak_public_key_is_refused() {
        // All zeros with the low bit set is the identity point, which has order 1.
        let mut identity = [0u8; 32];
        identity[0] = 1;
        assert_eq!(VerifyingKey::from_bytes(&identity), Err(BAD_PUBLIC_KEY));
        for text in
            ["", "AAAA", "not base64 at all, but forty-four chars long", "11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo"]
        {
            assert_eq!(VerifyingKey::try_from(text.to_owned()), Err(BAD_PUBLIC_KEY), "{text}");
        }
    }

    #[test]
    fn a_private_key_prints_as_redacted() {
        let key = SigningKey::generate(&SeededEntropy::new(4)).unwrap();
        assert_eq!(format!("{key:?}"), "SigningKey(<redacted>)");
    }

    #[test]
    fn no_key_is_made_when_the_entropy_source_fails() {
        assert_eq!(SigningKey::generate(&NoEntropy).map(|_| ()), Err(crate::entropy::ENTROPY_UNAVAILABLE));
    }
}
