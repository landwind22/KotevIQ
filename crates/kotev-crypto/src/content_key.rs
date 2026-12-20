//! The content key: 32 secret bytes per tender per key epoch, and the one AEAD they are used with.
//!
//! Everything a Work Pack stores is encrypted with XChaCha20-Poly1305 under a content key.
//! The nonce is 24 random bytes drawn here for every message, so no caller can reuse one.

use std::fmt;

use chacha20poly1305::XChaCha20Poly1305;
use chacha20poly1305::aead::{Aead as _, KeyInit as _, Payload};
use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use kotev_domain::ids::{KeyCommitment, WorkpackId};
use zeroize::{ZeroizeOnDrop, Zeroizing};

use crate::digest::sha256;
use crate::entropy::Entropy;
use crate::framing::Framed;

pub(crate) const KEY_LEN: usize = 32;
pub(crate) const NONCE_LEN: usize = 24;
pub(crate) const TAG_LEN: usize = 16;
const COMMITMENT_DOMAIN: &str = "KotevIQ/key-commitment/v1";

/// The message is too long for one AEAD call.
pub const ENCRYPTION_FAILED: PortError = PortError::new(PortErrorKind::Invalid, "encryption");

/// Names one content key: a Work Pack, and the epoch its key ring was in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ContentKeyId {
    /// The tender's Work Pack.
    pub workpack_id: WorkpackId,
    /// Starts at 1 and grows by one with every rotation.
    pub epoch: u32,
}

impl ContentKeyId {
    /// The epoch every tender starts in.
    pub const FIRST_EPOCH: u32 = 1;
}

/// A content key. It knows which Work Pack and epoch it belongs to, so it cannot be used
/// for another. It is wiped when dropped and never printed. Its bytes leave this crate only
/// through [`ContentKey::to_keystore_bytes`], for a vault to store.
#[derive(ZeroizeOnDrop)]
pub struct ContentKey {
    #[zeroize(skip)]
    id: ContentKeyId,
    secret: [u8; KEY_LEN],
}

impl ContentKey {
    /// The key of a new tender. Later keys come only from a rotation.
    pub fn first(workpack_id: WorkpackId, entropy: &dyn Entropy) -> PortResult<Self> {
        Self::generate(ContentKeyId { workpack_id, epoch: ContentKeyId::FIRST_EPOCH }, entropy)
    }

    pub(crate) fn generate(id: ContentKeyId, entropy: &dyn Entropy) -> PortResult<Self> {
        let mut key = Self { id, secret: [0; KEY_LEN] };
        entropy.fill(&mut key.secret)?;
        Ok(key)
    }

    /// The 32 key bytes, for a [`crate::vault::KeyVault`] to put in protected storage.
    /// Nothing else should call this.
    pub fn to_keystore_bytes(&self) -> Zeroizing<[u8; KEY_LEN]> {
        Zeroizing::new(self.secret)
    }

    /// Rebuilds a key that a [`crate::vault::KeyVault`] stored under `id`.
    pub fn from_keystore_bytes(id: ContentKeyId, bytes: &[u8; KEY_LEN]) -> Self {
        Self::from_secret(id, bytes)
    }

    pub(crate) fn from_secret(id: ContentKeyId, secret: &[u8; KEY_LEN]) -> Self {
        Self { id, secret: *secret }
    }

    /// The Work Pack and epoch this key belongs to.
    pub const fn id(&self) -> ContentKeyId {
        self.id
    }

    /// What the event that starts this key's epoch carries: SHA-256 over a fixed domain, the epoch
    /// and the key. It binds the key, and it hides it, since the key is 32 uniformly random bytes.
    /// The Work Pack is left out: the creation commits to its key before its own name, the Work
    /// Pack's ID, exists.
    pub fn commitment(&self) -> KeyCommitment {
        let framed = Framed::new(COMMITMENT_DOMAIN, &[&self.id.epoch.to_le_bytes(), &self.secret]);
        KeyCommitment::from_bytes(sha256(framed.as_bytes()))
    }

    /// The same key under the Work Pack a creation named. A new tender's first key is made, and
    /// committed to, before that name exists.
    #[must_use]
    pub fn in_workpack(&self, workpack_id: WorkpackId) -> Self {
        Self::from_secret(ContentKeyId { workpack_id, ..self.id }, &self.secret)
    }

    pub(crate) const fn secret(&self) -> &[u8; KEY_LEN] {
        &self.secret
    }

    pub(crate) fn duplicate(&self) -> Self {
        Self::from_secret(self.id, &self.secret)
    }

    /// Compares two keys without stopping at the first differing byte.
    pub(crate) fn same_as(&self, other: &Self) -> bool {
        let difference = self.secret.iter().zip(&other.secret).fold(0u8, |acc, (a, b)| acc | (a ^ b));
        self.id == other.id && difference == 0
    }

    /// Encrypts under a fresh random nonce and returns the nonce with the ciphertext.
    pub(crate) fn encrypt(
        &self,
        associated: &Framed,
        plaintext: &[u8],
        entropy: &dyn Entropy,
    ) -> PortResult<([u8; NONCE_LEN], Vec<u8>)> {
        let mut nonce = [0u8; NONCE_LEN];
        entropy.fill(&mut nonce)?;
        let ciphertext = self.encrypt_with_nonce(associated, &nonce, plaintext)?;
        Ok((nonce, ciphertext))
    }

    /// Encrypts under a caller-derived unique nonce (used by chunked `KIQ2` section objects).
    pub(crate) fn encrypt_with_nonce(
        &self,
        associated: &Framed,
        nonce: &[u8; NONCE_LEN],
        plaintext: &[u8],
    ) -> PortResult<Vec<u8>> {
        aead_seal(&self.secret, nonce, associated.as_bytes(), plaintext).ok_or(ENCRYPTION_FAILED)
    }

    /// `None` when the key, the nonce, the associated data or the ciphertext is not the one sealed.
    pub(crate) fn decrypt(&self, associated: &Framed, nonce: &[u8; NONCE_LEN], ciphertext: &[u8]) -> Option<Vec<u8>> {
        aead_open(&self.secret, nonce, associated.as_bytes(), ciphertext)
    }
}

impl fmt::Debug for ContentKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ContentKey").field("id", &self.id).field("secret", &"<redacted>").finish()
    }
}

fn aead_seal(key: &[u8; KEY_LEN], nonce: &[u8; NONCE_LEN], associated: &[u8], plaintext: &[u8]) -> Option<Vec<u8>> {
    XChaCha20Poly1305::new(key.into()).encrypt(nonce.into(), Payload { msg: plaintext, aad: associated }).ok()
}

fn aead_open(key: &[u8; KEY_LEN], nonce: &[u8; NONCE_LEN], associated: &[u8], ciphertext: &[u8]) -> Option<Vec<u8>> {
    XChaCha20Poly1305::new(key.into()).decrypt(nonce.into(), Payload { msg: ciphertext, aad: associated }).ok()
}

/// A copy of some secret bytes that wipes itself, for values on their way into a key type.
pub(crate) fn secret_array<const N: usize>(bytes: &[u8]) -> Option<Zeroizing<[u8; N]>> {
    let mut out = Zeroizing::new([0u8; N]);
    (bytes.len() == N).then(|| {
        out.copy_from_slice(bytes);
        out
    })
}

#[cfg(test)]
mod tests {
    use kotev_testkit::fixtures::workpack;

    use super::*;
    use crate::entropy::tests::NoEntropy;
    use crate::entropy::{ENTROPY_UNAVAILABLE, SeededEntropy};

    // draft-irtf-cfrg-xchacha-03, appendix A.1.
    const KEY: &str = "808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f";
    const NONCE: &str = "404142434445464748494a4b4c4d4e4f5051525354555657";
    const AAD: &str = "50515253c0c1c2c3c4c5c6c7";
    const PLAINTEXT: &[u8] = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the \
                               future, sunscreen would be it.";
    const CIPHERTEXT: &str = "bd6d179d3e83d43b9576579493c0e939572a1700252bfaccbed2902c21396cbb731c7f1b0b4aa6440bf3\
                              a82f4eda7e39ae64c6708c54c216cb96b72e1213b4522f8c9ba40db5d945b11b69b982c1bb9e3f3fac2b\
                              c369488f76b2383565d3fff921f9664c97637da9768812f615c68b13b52e";
    const TAG: &str = "c0875924c1c7987947deafd8780acf49";

    fn unhex<const N: usize>(hex_text: &str) -> [u8; N] {
        hex::decode(hex_text).unwrap().try_into().unwrap()
    }

    #[test]
    fn xchacha20_poly1305_matches_the_draft_test_vector() {
        let aad = hex::decode(AAD).unwrap();
        let expected = [hex::decode(CIPHERTEXT).unwrap(), hex::decode(TAG).unwrap()].concat();

        let sealed = aead_seal(&unhex(KEY), &unhex(NONCE), &aad, PLAINTEXT).unwrap();
        assert_eq!(hex::encode(&sealed), hex::encode(&expected));
        assert_eq!(aead_open(&unhex(KEY), &unhex(NONCE), &aad, &expected).as_deref(), Some(PLAINTEXT));
    }

    #[test]
    fn a_changed_key_nonce_associated_data_or_ciphertext_does_not_open() {
        let (key, nonce, aad) = (unhex::<32>(KEY), unhex::<24>(NONCE), hex::decode(AAD).unwrap());
        let sealed = aead_seal(&key, &nonce, &aad, PLAINTEXT).unwrap();
        let flipped = |bytes: &[u8]| {
            let mut out = bytes.to_vec();
            out[0] ^= 1;
            out
        };

        assert_eq!(aead_open(&flipped(&key).try_into().unwrap(), &nonce, &aad, &sealed), None);
        assert_eq!(aead_open(&key, &flipped(&nonce).try_into().unwrap(), &aad, &sealed), None);
        assert_eq!(aead_open(&key, &nonce, &flipped(&aad), &sealed), None);
        assert_eq!(aead_open(&key, &nonce, &aad, &flipped(&sealed)), None);
        assert_eq!(aead_open(&key, &nonce, &aad, &sealed[..sealed.len() - 1]), None);
        assert_eq!(aead_open(&key, &nonce, &aad, &[]), None);
    }

    #[test]
    fn every_message_gets_its_own_nonce() {
        let entropy = SeededEntropy::new(5);
        let key = ContentKey::first(workpack(50), &entropy).unwrap();
        let associated = Framed::new("test", &[]);
        let (first_nonce, first) = key.encrypt(&associated, b"same text", &entropy).unwrap();
        let (second_nonce, second) = key.encrypt(&associated, b"same text", &entropy).unwrap();

        assert_ne!(first_nonce, second_nonce);
        assert_ne!(first, second);
        assert_eq!(key.decrypt(&associated, &first_nonce, &first).as_deref(), Some(&b"same text"[..]));
        assert_eq!(key.decrypt(&associated, &second_nonce, &first), None);
    }

    #[test]
    fn a_new_tender_starts_in_epoch_one_with_a_key_of_its_own() {
        let entropy = SeededEntropy::new(6);
        let key = ContentKey::first(workpack(50), &entropy).unwrap();
        let other = ContentKey::first(workpack(51), &entropy).unwrap();

        assert_eq!(key.id(), ContentKeyId { workpack_id: workpack(50), epoch: 1 });
        assert_ne!(key.secret(), other.secret());
        assert_ne!(key.secret(), &[0u8; 32]);
    }

    #[test]
    fn a_content_key_survives_the_keystore_round_trip_under_the_same_name() {
        let key = ContentKey::first(workpack(50), &SeededEntropy::new(8)).unwrap();
        let restored = ContentKey::from_keystore_bytes(key.id(), &key.to_keystore_bytes());
        assert!(restored.same_as(&key));
    }

    #[test]
    fn a_content_key_prints_as_redacted() {
        let key = ContentKey::from_secret(ContentKeyId { workpack_id: workpack(50), epoch: 3 }, &[0xab; 32]);
        let shown = format!("{key:?}");
        assert!(shown.contains("epoch: 3") && shown.contains("<redacted>"), "{shown}");
        assert!(!shown.contains("171") && !shown.to_lowercase().contains("ab, ab"), "{shown}");
    }

    #[test]
    fn a_content_key_is_wiped_when_dropped() {
        fn wiped_on_drop<T: ZeroizeOnDrop>() {}
        wiped_on_drop::<ContentKey>();
    }

    #[test]
    fn no_key_and_no_ciphertext_is_made_when_the_entropy_source_fails() {
        assert_eq!(ContentKey::first(workpack(50), &NoEntropy).map(|_| ()), Err(ENTROPY_UNAVAILABLE));
        let key = ContentKey::first(workpack(50), &SeededEntropy::new(7)).unwrap();
        assert_eq!(key.encrypt(&Framed::new("test", &[]), b"text", &NoEntropy), Err(ENTROPY_UNAVAILABLE));
    }
}
