//! The recovery kit: the organisation's recovery key, split into three printed shares of
//! which any two rebuild it (UC-13).
//!
//! The split is Shamir's scheme over GF(256) from `vsss-rs` 6. One share alone says nothing
//! about the key. Shamir's scheme does not notice a wrong share: two shares always combine
//! to some 32 bytes. So recovery is checked against the key's fingerprint, which the
//! organisation record keeps as `recovery_key_fingerprint`, and a wrong or damaged share is
//! reported instead of producing a wrong key. The printed form of a share carries its own
//! checksum as well, which catches a typing error before any combining.
//!
//! # What the recovery key protects
//!
//! Every content key of every tender is also granted to the organisation's recovery slot
//! (see [`crate::grant`]). The slot is an X25519 key pair derived from the recovery key.
//! The public half, [`RecoveryPublic`], is listed in the signed device directory, so any PC
//! that creates a tender or rotates a key can seal to it. The private half exists only for
//! the moment two shares are recombined. So when the Authority's PC is lost, two shares of
//! the kit give back every tender key, and without two shares nobody has them.
//!
//! # What the recovery key attests
//!
//! A take-over of a tender's sequencer (UC-13) and an early deletion (FR-88) count only when
//! the recovery key attests them: an Ed25519 signature over the event's name and a fixed tag,
//! by a signing key derived from the recovery key under its own tag ([`RecoveryKey::attest`]).
//! Its public half is the other half of [`RecoveryPublic`], so every PC checks an attestation
//! against the directory it already trusts. A directory changes the recovery key only when
//! the current kit attests that change ([`RecoveryKey::attest_key_change`]), so a stolen
//! Authority PC cannot list a key of its own and attest its own take-over.
//!
//! `vsss-rs` says in its README that its audits were funded by LIT Protocol and Turnkey.
//! Which release they covered was not checked here.

use std::fmt;

use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use kotev_domain::ids::{Attestation, EventId, OrgId};
use kotev_domain::tender::Sha256Hex;
use vsss_rs::Gf256;
use zeroize::{ZeroizeOnDrop, Zeroizing};

use crate::digest::{sha256, sha256_hex};
use crate::entropy::{Entropy, with_rng};
use crate::framing::Framed;
use crate::readable;
use crate::signature::{Signature, SigningKey, VerifyingKey};
use crate::wrap::{AgreementPublic, AgreementSecret};

const KEY_LEN: usize = 32;
const RAW_SHARE_LEN: usize = 1 + KEY_LEN;
const THRESHOLD: usize = 2;
const SHARES: usize = 3;
const FINGERPRINT_DOMAIN: &str = "KotevIQ/recovery-key/fingerprint/v1";
const SHARE_CODE_PURPOSE: &str = "KotevIQ/recovery-share/v1";
const AGREEMENT_DOMAIN: &str = "KotevIQ/recovery-key/agreement/v1";
const ATTESTING_DOMAIN: &str = "KotevIQ/recovery-key/attesting/v1";
const ATTESTATION_DOMAIN: &str = "KotevIQ/recovery-attestation/v1";
const KEY_CHANGE_DOMAIN: &str = "KotevIQ/recovery-key-change/v1";
const EARLIER_ATTESTED_DOMAIN: &str = "KotevIQ/recovery-key/earlier-attested/v1";
const KIT_CODE_PURPOSE: &str = "KotevIQ/recovery-kit/code/v1";

/// The key could not be split into shares that recombine.
pub const SPLIT_FAILED: PortError = PortError::new(PortErrorKind::Unavailable, "recovery split");
/// The same share was given twice. Recovery needs two different shares.
pub const SAME_SHARE_TWICE: PortError = PortError::new(PortErrorKind::Invalid, "recovery needs two different shares");
/// The two shares do not rebuild the organisation's key: one is wrong, damaged or from another kit.
pub const WRONG_FINGERPRINT: PortError = PortError::new(PortErrorKind::Corrupt, "recovery fingerprint");
/// The text is not a recovery share.
pub const SHARE_MALFORMED: PortError = PortError::new(PortErrorKind::Invalid, "recovery share malformed");
/// The share was typed with an error.
pub const SHARE_CHECKSUM: PortError = PortError::new(PortErrorKind::Corrupt, "recovery share checksum");

/// The organisation's 32-byte recovery key. Wiped when dropped, never printed. The bytes are
/// on the heap, so moving the key leaves no copy of them behind.
#[derive(ZeroizeOnDrop)]
pub struct RecoveryKey(Box<[u8; KEY_LEN]>);

impl RecoveryKey {
    /// Makes the recovery key of a new organisation.
    pub fn generate(entropy: &dyn Entropy) -> PortResult<Self> {
        let mut key = Self(Box::new([0; KEY_LEN]));
        entropy.fill(key.0.as_mut_slice())?;
        Ok(key)
    }

    /// The public fingerprint to store as the organisation's `recovery_key_fingerprint`.
    pub fn fingerprint(&self) -> Sha256Hex {
        sha256_hex(Framed::new(FINGERPRINT_DOMAIN, &[self.0.as_slice()]).as_bytes())
    }

    /// The public half of the recovery key: the slot content keys are sealed to, which only this
    /// recovery key opens, and the key its attestations verify under. It is public: keep it on
    /// the PCs and in the signed directory.
    pub fn public(&self) -> PortResult<RecoveryPublic> {
        Ok(RecoveryPublic { agreement: self.agreement_secret().public()?, attesting: self.attesting().verifying_key() })
    }

    /// The recovery ceremony's word on one event: a signature over its name, which binds the
    /// Work Pack, the epoch, the author and the content. A take-over or an early deletion counts
    /// only with it. Ed25519 signatures are deterministic, so one event has one attestation.
    pub fn attest(&self, event_id: EventId) -> Attestation {
        Attestation::from_bytes(self.attesting().sign(&attestation_message(event_id)).to_bytes())
    }

    /// The current kit's word that the organisation's recovery key is changing from `previous`
    /// to `next`. The signature binds the organisation, so a change signed for one organisation
    /// cannot be replayed in another.
    pub fn attest_key_change(&self, org_id: OrgId, previous: &RecoveryPublic, next: &RecoveryPublic) -> Signature {
        self.attesting().sign(&key_change_message(org_id, previous, next))
    }

    /// This kit's word that an earlier kit attested each of `events`. A PC that never held an earlier kit takes those
    /// attestations on it (ADR-0091).
    pub fn attest_earlier(&self, org_id: OrgId, events: &[EventId]) -> Signature {
        self.attesting().sign(&earlier_attested_message(org_id, events))
    }

    /// The signing key of attestations, derived under its own tag, so it is neither the
    /// recovery key nor the slot's key.
    fn attesting(&self) -> SigningKey {
        let seed = Zeroizing::new(sha256(Framed::new(ATTESTING_DOMAIN, &[self.0.as_slice()]).as_bytes()));
        SigningKey::from_seed(&seed)
    }

    /// The slot's private key. It is derived under its own tag with RFC 9180 `DeriveKeyPair`,
    /// so the recovery key itself is never used as an X25519 key and the fingerprint, which
    /// is public, says nothing about it.
    pub(crate) fn agreement_secret(&self) -> AgreementSecret {
        AgreementSecret::derive(Framed::new(AGREEMENT_DOMAIN, &[self.0.as_slice()]).as_bytes())
    }

    /// Splits the key into the three shares of the recovery kit.
    ///
    /// Every pair of shares is recombined and checked before any share is returned. A kit
    /// that does not work would otherwise be found out only on the day it is needed.
    pub fn split(&self, entropy: &dyn Entropy) -> PortResult<[RecoveryShare; SHARES]> {
        // A slice, so the library borrows the key and no second copy of it is left unwiped.
        let raw = with_rng(entropy, |rng| Gf256::split_bytes(THRESHOLD, SHARES, self.0.as_slice(), rng))?;
        let raw = Zeroizing::new(raw.map_err(|_| SPLIT_FAILED)?);
        let shares: Vec<RecoveryShare> =
            raw.iter().map(|share| RecoveryShare::from_raw(share)).collect::<Option<_>>().ok_or(SPLIT_FAILED)?;
        let shares: [RecoveryShare; SHARES] = shares.try_into().map_err(|_| SPLIT_FAILED)?;

        let fingerprint = self.fingerprint();
        for (first, second) in [(0, 1), (0, 2), (1, 2)] {
            Self::recover(&shares[first], &shares[second], &fingerprint).map_err(|_| SPLIT_FAILED)?;
        }
        Ok(shares)
    }

    /// Rebuilds the key from two different shares and checks it against the stored fingerprint.
    pub fn recover(first: &RecoveryShare, second: &RecoveryShare, fingerprint: &Sha256Hex) -> PortResult<Self> {
        let key = Self::combine(first, second)?;
        if key.fingerprint() == *fingerprint { Ok(key) } else { Err(WRONG_FINGERPRINT) }
    }

    /// Rebuilds the key from two different shares and checks it against the recovery public key
    /// the signed directory lists, which every PC holds.
    pub fn recover_listed(first: &RecoveryShare, second: &RecoveryShare, listed: &RecoveryPublic) -> PortResult<Self> {
        let key = Self::combine(first, second)?;
        if key.public()? == *listed { Ok(key) } else { Err(WRONG_FINGERPRINT) }
    }

    fn combine(first: &RecoveryShare, second: &RecoveryShare) -> PortResult<Self> {
        if first.index == second.index {
            return Err(SAME_SHARE_TWICE);
        }
        let raw = Zeroizing::new(vec![first.to_raw(), second.to_raw()]);
        let combined = Zeroizing::new(Gf256::combine_bytes(&*raw).map_err(|_| WRONG_FINGERPRINT)?);
        if combined.len() != KEY_LEN {
            return Err(WRONG_FINGERPRINT);
        }
        let mut key = Self(Box::new([0; KEY_LEN]));
        key.0.copy_from_slice(&combined);
        Ok(key)
    }
}

/// The public half of the organisation's recovery key: the slot's X25519 key and the Ed25519
/// key of its attestations, each as base64 text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecoveryPublic {
    pub(crate) agreement: AgreementPublic,
    pub(crate) attesting: VerifyingKey,
}

impl RecoveryPublic {
    pub(crate) const fn agreement(&self) -> &AgreementPublic {
        &self.agreement
    }

    pub(crate) const fn attesting(&self) -> &VerifyingKey {
        &self.attesting
    }

    /// Five characters that tell the sheets of one kit from those of another. It is no check of the key.
    pub fn kit_code(&self) -> String {
        let fields = [&self.agreement.to_bytes()[..], &self.attesting.to_bytes()[..]];
        readable::fingerprint(KIT_CODE_PURPOSE, &fields).chars().take(5).collect()
    }

    /// Whether `attestation` is this recovery key's word on the event named `event_id`.
    pub fn attests(&self, event_id: EventId, attestation: &Attestation) -> bool {
        let signature = Signature::from_bytes(attestation.to_bytes());
        self.attesting.verify(&attestation_message(event_id), &signature).is_ok()
    }

    /// Whether `signature` is this recovery key's word that `org_id` is changing from this key
    /// to `next`.
    pub fn attests_key_change(&self, org_id: OrgId, next: &RecoveryPublic, signature: &Signature) -> bool {
        self.attesting.verify(&key_change_message(org_id, self, next), signature).is_ok()
    }

    /// Whether `signature` is this recovery key's word that an earlier kit of `org_id` attested each of `events`.
    pub fn attests_earlier(&self, org_id: OrgId, events: &[EventId], signature: &Signature) -> bool {
        self.attesting.verify(&earlier_attested_message(org_id, events), signature).is_ok()
    }
}

fn attestation_message(event_id: EventId) -> Framed {
    Framed::new(ATTESTATION_DOMAIN, &[&event_id.to_bytes()])
}

fn earlier_attested_message(org_id: OrgId, events: &[EventId]) -> Framed {
    let events: Vec<u8> = events.iter().flat_map(|event_id| event_id.to_bytes()).collect();
    Framed::new(EARLIER_ATTESTED_DOMAIN, &[&org_id.get().get().into_bytes(), &events])
}

fn key_change_message(org_id: OrgId, previous: &RecoveryPublic, next: &RecoveryPublic) -> Framed {
    Framed::new(
        KEY_CHANGE_DOMAIN,
        &[
            &org_id.get().get().into_bytes(),
            &previous.agreement.to_bytes(),
            &previous.attesting.to_bytes(),
            &next.agreement.to_bytes(),
            &next.attesting.to_bytes(),
        ],
    )
}

impl fmt::Debug for RecoveryKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RecoveryKey(<redacted>)")
    }
}

/// One of the three shares. A share is a secret: print it only onto the recovery kit. Its
/// value is on the heap, so moving the share leaves no copy of it behind.
#[derive(ZeroizeOnDrop)]
pub struct RecoveryShare {
    #[zeroize(skip)]
    index: u8,
    value: Box<[u8; KEY_LEN]>,
}

impl RecoveryShare {
    /// Which sheet of the kit this is: 1, 2 or 3.
    pub const fn index(&self) -> u8 {
        self.index
    }

    /// The text to print on the kit: groups of five characters ending in a checksum.
    pub fn to_printable(&self) -> Zeroizing<String> {
        readable::encode(SHARE_CODE_PURPOSE, &Zeroizing::new(self.to_raw()))
    }

    /// Reads a share typed from the kit.
    pub fn parse(text: &str) -> PortResult<Self> {
        let raw = readable::decode::<RAW_SHARE_LEN>(SHARE_CODE_PURPOSE, text)
            .map_err(|refusal| if refusal == readable::CODE_CHECKSUM { SHARE_CHECKSUM } else { SHARE_MALFORMED })?;
        Self::from_raw(&*raw).ok_or(SHARE_MALFORMED)
    }

    /// The library's form of a share: the share number, then one byte per key byte.
    fn from_raw(raw: &[u8]) -> Option<Self> {
        let (index, value) = raw.split_first()?;
        if value.len() != KEY_LEN || !(1..=SHARES).contains(&usize::from(*index)) {
            return None;
        }
        let mut share = Self { index: *index, value: Box::new([0; KEY_LEN]) };
        share.value.copy_from_slice(value);
        Some(share)
    }

    fn to_raw(&self) -> Vec<u8> {
        let mut raw = Vec::with_capacity(RAW_SHARE_LEN);
        raw.push(self.index);
        raw.extend_from_slice(self.value.as_slice());
        raw
    }
}

impl fmt::Debug for RecoveryShare {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RecoveryShare").field("index", &self.index).field("value", &"<redacted>").finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entropy::tests::NoEntropy;
    use crate::entropy::{ENTROPY_UNAVAILABLE, SeededEntropy};

    fn kit(seed: u64) -> (RecoveryKey, [RecoveryShare; 3]) {
        let entropy = SeededEntropy::new(seed);
        let key = RecoveryKey::generate(&entropy).unwrap();
        let shares = key.split(&entropy).unwrap();
        (key, shares)
    }

    #[test]
    fn uc_13_any_two_of_the_three_shares_rebuild_the_key() {
        let (key, shares) = kit(50);
        let fingerprint = key.fingerprint();
        for (first, second) in [(0, 1), (0, 2), (1, 2), (1, 0), (2, 0), (2, 1)] {
            let recovered = RecoveryKey::recover(&shares[first], &shares[second], &fingerprint).unwrap();
            assert_eq!(recovered.0, key.0, "shares {first} and {second}");
        }
    }

    #[test]
    fn uc_13_one_share_alone_rebuilds_nothing() {
        let (key, shares) = kit(51);
        for share in &shares {
            assert_eq!(RecoveryKey::recover(share, share, &key.fingerprint()).map(|_| ()), Err(SAME_SHARE_TWICE));
            assert_ne!(share.value, key.0, "a share is not the key");
        }
    }

    #[test]
    fn a_share_changes_with_every_split_so_it_says_nothing_about_the_key() {
        let key = RecoveryKey::generate(&SeededEntropy::new(52)).unwrap();
        let first = key.split(&SeededEntropy::new(1)).unwrap();
        let second = key.split(&SeededEntropy::new(2)).unwrap();
        for (a, b) in first.iter().zip(&second) {
            assert_eq!(a.index, b.index);
            assert_ne!(a.value, b.value);
        }
    }

    #[test]
    fn a_share_with_a_wrong_value_is_detected_by_the_fingerprint() {
        let (key, shares) = kit(53);
        let mut damaged = RecoveryShare { index: shares[1].index, value: shares[1].value.clone() };
        damaged.value[7] ^= 0x20;
        // The damaged share is well formed and prints with a valid checksum of its own.
        let damaged = RecoveryShare::parse(&damaged.to_printable()).unwrap();

        assert_eq!(RecoveryKey::recover(&shares[0], &damaged, &key.fingerprint()).map(|_| ()), Err(WRONG_FINGERPRINT));
    }

    #[test]
    fn shares_from_two_different_kits_do_not_combine() {
        let (key, shares) = kit(54);
        let (_, other_shares) = kit(55);
        assert_eq!(
            RecoveryKey::recover(&shares[0], &other_shares[1], &key.fingerprint()).map(|_| ()),
            Err(WRONG_FINGERPRINT)
        );
    }

    #[test]
    fn two_good_shares_are_refused_against_another_keys_fingerprint() {
        let (_, shares) = kit(56);
        let (other_key, _) = kit(57);
        assert_eq!(
            RecoveryKey::recover(&shares[0], &shares[1], &other_key.fingerprint()).map(|_| ()),
            Err(WRONG_FINGERPRINT)
        );
    }

    #[test]
    fn a_printed_share_reads_back_and_still_recovers_the_key() {
        let (key, shares) = kit(58);
        let printed: Vec<_> = shares.iter().map(RecoveryShare::to_printable).collect();
        assert_eq!(printed[0].len(), 60 + 11, "37 bytes are 60 symbols in 12 groups");

        let typed_first = RecoveryShare::parse(&printed[0].to_lowercase().replace('-', " ")).unwrap();
        let typed_third = RecoveryShare::parse(&printed[2]).unwrap();
        assert_eq!((typed_first.index(), typed_third.index()), (1, 3));
        let recovered = RecoveryKey::recover(&typed_third, &typed_first, &key.fingerprint()).unwrap();
        assert_eq!(recovered.0, key.0);
    }

    #[test]
    fn a_mistyped_share_is_caught_by_its_checksum_before_any_combining() {
        let (_, shares) = kit(59);
        let printed = shares[0].to_printable().to_string();
        let wrong = if printed.starts_with('7') { "8" } else { "7" };
        let mistyped = format!("{wrong}{}", &printed[1..]);

        assert_eq!(RecoveryShare::parse(&mistyped).map(|_| ()), Err(SHARE_CHECKSUM));
        assert_eq!(RecoveryShare::parse("not a share").map(|_| ()), Err(SHARE_MALFORMED));
        assert_eq!(RecoveryShare::parse(&printed[..printed.len() - 1]).map(|_| ()), Err(SHARE_MALFORMED));
    }

    #[test]
    fn a_code_with_a_share_number_outside_the_kit_is_refused() {
        let mut raw = [0u8; RAW_SHARE_LEN];
        for index in [0u8, 4, 255] {
            raw[0] = index;
            let code = readable::encode(SHARE_CODE_PURPOSE, &raw);
            assert_eq!(RecoveryShare::parse(&code).map(|_| ()), Err(SHARE_MALFORMED), "share number {index}");
        }
    }

    #[test]
    fn the_fingerprint_is_stable_and_differs_between_keys() {
        let (key, _) = kit(60);
        let (other, _) = kit(61);
        assert_eq!(key.fingerprint(), key.fingerprint());
        assert_ne!(key.fingerprint(), other.fingerprint());
        assert_ne!(key.fingerprint(), sha256_hex(key.0.as_slice()), "the fingerprint is taken under its own tag");
    }

    #[test]
    fn the_recovery_slot_key_is_derived_under_its_own_tag_and_is_stable() {
        let (key, shares) = kit(64);
        let (other, _) = kit(65);
        let public = key.public().unwrap();

        assert_eq!(public, key.public().unwrap());
        assert_ne!(public, other.public().unwrap());
        // The recovery key's own bytes are not the slot's private key.
        assert_ne!(public.agreement, AgreementSecret::from_bytes(&key.0).public().unwrap());
        // Two shares give back the same slot.
        let recovered = RecoveryKey::recover(&shares[0], &shares[2], &key.fingerprint()).unwrap();
        assert_eq!(recovered.public().unwrap(), public);
    }

    #[test]
    fn the_recovery_public_key_serialises_as_its_two_base64_keys() {
        let (key, _) = kit(66);
        let public = key.public().unwrap();
        let json = serde_json::to_string(&public).unwrap();
        assert_eq!(json.len(), r#"{"agreement":"","attesting":""}"#.len() + 2 * 44);
        assert_eq!(serde_json::from_str::<RecoveryPublic>(&json).unwrap(), public);
    }

    #[test]
    fn fr_88_an_attestation_verifies_only_under_its_own_kit_and_only_for_its_own_event() {
        let (key, shares) = kit(67);
        let (other, _) = kit(68);
        let (name, another) = (EventId::from_bytes([1; 32]), EventId::from_bytes([2; 32]));
        let public = key.public().unwrap();

        assert!(public.attests(name, &key.attest(name)));
        assert_eq!(key.attest(name), key.attest(name), "one event, one attestation");
        assert!(!public.attests(another, &key.attest(name)), "another event");
        assert!(!public.attests(name, &other.attest(name)), "another kit");
        assert_ne!(public.attesting.to_bytes(), public.agreement.to_bytes(), "two keys under two tags");
        // Two shares rebuild a key whose word every PC already checks against the directory.
        let rebuilt = RecoveryKey::recover_listed(&shares[2], &shares[0], &public).unwrap();
        assert!(public.attests(name, &rebuilt.attest(name)));
        let refused = RecoveryKey::recover_listed(&shares[0], &shares[1], &other.public().unwrap());
        assert_eq!(refused.map(|_| ()), Err(WRONG_FINGERPRINT), "shares of this kit against another kit's key");
    }

    #[test]
    fn keys_and_shares_print_as_redacted_and_are_wiped_on_drop() {
        fn wiped_on_drop<T: ZeroizeOnDrop>() {}
        wiped_on_drop::<RecoveryKey>();
        wiped_on_drop::<RecoveryShare>();

        let (key, shares) = kit(62);
        assert_eq!(format!("{key:?}"), "RecoveryKey(<redacted>)");
        assert_eq!(format!("{:?}", shares[1]), "RecoveryShare { index: 2, value: \"<redacted>\" }");
    }

    /// Suspected in the unit 2b review: a moved key or share left an unwiped copy of its bytes
    /// on the stack. The bytes live on the heap, so a move copies only the pointer to them, and
    /// the one copy is wiped on drop.
    #[test]
    fn a_rebuilt_key_and_its_shares_keep_their_bytes_in_one_place_when_moved() {
        let (key, shares) = kit(64);
        let rebuilt = RecoveryKey::recover(&shares[0], &shares[2], &key.fingerprint()).unwrap();
        let (key_at, share_at) = (rebuilt.0.as_ptr(), shares[1].value.as_ptr());
        let slot = rebuilt.agreement_secret();
        let slot_at = slot.as_bytes().as_ptr();
        #[expect(clippy::useless_vec, reason = "on the heap the moved values surely get a new address")]
        let moved = vec![(rebuilt, shares, slot)];
        assert_eq!(moved[0].0.0.as_ptr(), key_at, "the key's bytes were copied by a move");
        assert_eq!(moved[0].1[1].value.as_ptr(), share_at, "a share's bytes were copied by a move");
        assert_eq!(moved[0].2.as_bytes().as_ptr(), slot_at, "the recovery slot's key was copied by a move");
    }

    #[test]
    fn no_key_and_no_share_is_made_when_the_entropy_source_fails() {
        assert_eq!(RecoveryKey::generate(&NoEntropy).map(|_| ()), Err(ENTROPY_UNAVAILABLE));
        let key = RecoveryKey::generate(&SeededEntropy::new(63)).unwrap();
        assert_eq!(key.split(&NoEntropy).map(|_| ()), Err(ENTROPY_UNAVAILABLE));
    }
}
