//! The offline activation challenge: the code a PC shows so the vendor can issue its licence.
//!
//! A PC with no network shows the code. The key holder reads it out or types it into the
//! vendor's page on another device, and carries the licence file back. The code holds two
//! values and nothing else: the key ID and the hash of the device ID (FR-70).

use kotev_crypto::readable;
use kotev_domain::ids::{DeviceId, KeyId, Uuid7};
use thiserror::Error;
use uuid::Uuid;

use crate::licence::DeviceHash;

const CODE_PURPOSE: &str = "KotevIQ/licence/activation-challenge/v1";
const PAYLOAD_LEN: usize = 32;

/// Why a typed challenge code was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ChallengeError {
    /// The text has the wrong length or alphabet, or does not hold a key ID.
    #[error("this is not an activation code")]
    Malformed,
    /// The checksum does not match. Ask for the code again.
    #[error("the activation code was typed with an error")]
    Mistyped,
}

/// Everything the vendor learns about a PC in order to license it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActivationChallenge {
    /// The key being activated.
    pub key_id: KeyId,
    /// The hash of the ID of the PC it is activated on.
    pub device_hash: DeviceHash,
}

impl ActivationChallenge {
    /// The challenge a PC shows for the key it was assigned.
    pub fn for_device(key_id: KeyId, device_id: DeviceId) -> Self {
        Self { key_id, device_hash: DeviceHash::of(device_id) }
    }

    fn payload(&self) -> [u8; PAYLOAD_LEN] {
        let mut payload = [0u8; PAYLOAD_LEN];
        payload[..16].copy_from_slice(&self.key_id.get().get().into_bytes());
        payload[16..].copy_from_slice(&self.device_hash.to_bytes());
        payload
    }

    /// The code to show: twelve groups of capital letters and digits, the last of which
    /// ends in a checksum. `I`, `L`, `O` and `U` never appear in it.
    pub fn code(&self) -> String {
        readable::encode(CODE_PURPOSE, &self.payload()).to_string()
    }

    /// Reads a code as a person typed it. Case, dashes and spaces do not matter.
    pub fn parse(code: &str) -> Result<Self, ChallengeError> {
        let payload = readable::decode::<PAYLOAD_LEN>(CODE_PURPOSE, code).map_err(|refusal| {
            if refusal == readable::CODE_CHECKSUM { ChallengeError::Mistyped } else { ChallengeError::Malformed }
        })?;
        let (key_id, device_hash) = payload.split_at(16);
        let (Ok(key_id), Ok(device_hash)) = (<[u8; 16]>::try_from(key_id), <[u8; 16]>::try_from(device_hash)) else {
            return Err(ChallengeError::Malformed);
        };
        let key_id = Uuid7::new(Uuid::from_bytes(key_id)).map_err(|_| ChallengeError::Malformed)?;
        Ok(Self { key_id: key_id.into(), device_hash: DeviceHash::from_bytes(device_hash) })
    }
}

#[cfg(test)]
mod tests {
    use kotev_testkit::fixtures::id;
    use proptest::prelude::*;

    use super::*;

    fn challenge() -> ActivationChallenge {
        ActivationChallenge::for_device(id(3), id(103))
    }

    #[test]
    fn fr_70_the_challenge_code_carries_only_the_key_id_and_the_device_hash() {
        let key_id: KeyId = id(3);
        let device_id: DeviceId = id(103);
        let code = ActivationChallenge::for_device(key_id, device_id).code();
        let payload = readable::decode::<PAYLOAD_LEN>(CODE_PURPOSE, &code).unwrap();

        let expected = [key_id.get().get().into_bytes(), DeviceHash::of(device_id).to_bytes()].concat();
        assert_eq!(payload.to_vec(), expected, "32 bytes: the key ID, then the device hash");
        let device_bytes = device_id.get().get().into_bytes();
        assert!(!payload.windows(16).any(|window| window == device_bytes), "the device ID itself is not in the code");
    }

    #[test]
    fn the_code_is_twelve_short_groups_a_person_can_read_out() {
        let code = challenge().code();
        let groups: Vec<_> = code.split('-').collect();
        assert_eq!(groups.len(), 12, "{code}");
        assert!(groups[..11].iter().all(|group| group.len() == 5) && groups[11].len() == 3, "{code}");
        assert!(code.bytes().all(|b| b == b'-' || b.is_ascii_digit() || b.is_ascii_uppercase()), "{code}");
        assert!(!code.contains(['I', 'L', 'O', 'U']), "{code}");
    }

    #[test]
    fn a_code_reads_back_as_typed_in_lower_case_with_spaces_or_lookalike_letters() {
        let code = challenge().code();
        let typed = [
            code.clone(),
            code.to_lowercase().replace('-', " "),
            code.replace('-', ""),
            code.replace('0', "O").replace('1', "l"),
        ];
        for typed in typed {
            assert_eq!(ActivationChallenge::parse(&typed), Ok(challenge()), "{typed}");
        }
    }

    #[test]
    fn every_single_mistyped_character_is_caught() {
        let code = challenge().code().replace('-', "");
        for position in 0..code.len() {
            for wrong in "0123456789ABCDEFGHJKMNPQRSTVWXYZ".chars().filter(|c| !code[position..].starts_with(*c)) {
                let typo = format!("{}{wrong}{}", &code[..position], &code[position + 1..]);
                assert!(ActivationChallenge::parse(&typo).is_err(), "{typo}");
            }
        }
        let first_wrong = if code.starts_with('7') { "8" } else { "7" };
        assert_eq!(ActivationChallenge::parse(&format!("{first_wrong}{}", &code[1..])), Err(ChallengeError::Mistyped));
    }

    #[test]
    fn two_swapped_neighbouring_characters_are_caught() {
        let code = challenge().code().replace('-', "").into_bytes();
        for position in 0..code.len() - 1 {
            let mut swapped = code.clone();
            swapped.swap(position, position + 1);
            if swapped != code {
                assert!(ActivationChallenge::parse(&String::from_utf8(swapped).unwrap()).is_err(), "at {position}");
            }
        }
    }

    #[test]
    fn text_that_is_not_an_activation_code_is_refused() {
        let code = challenge().code();
        for text in ["", "hello", &code[..code.len() - 2], &format!("{code}-00000"), &code.replace('-', "U")] {
            assert_eq!(ActivationChallenge::parse(text), Err(ChallengeError::Malformed), "{text}");
        }
        // A well-formed code of another kind, here one made under a different purpose tag.
        let foreign = readable::encode("KotevIQ/recovery-share/v1", &challenge().payload()).to_string();
        assert_eq!(ActivationChallenge::parse(&foreign), Err(ChallengeError::Mistyped));
    }

    #[test]
    fn c_20_a_code_whose_key_id_is_not_a_uuid_v7_is_refused() {
        let mut payload = challenge().payload();
        payload[6] = 0x40 | (payload[6] & 0x0f);
        let code = readable::encode(CODE_PURPOSE, &payload);
        assert_eq!(ActivationChallenge::parse(&code), Err(ChallengeError::Malformed));
    }

    #[test]
    fn two_pcs_and_two_keys_get_different_codes() {
        let base = challenge().code();
        assert_ne!(ActivationChallenge::for_device(id(3), id(104)).code(), base);
        assert_ne!(ActivationChallenge::for_device(id(4), id(103)).code(), base);
        assert_eq!(challenge().code(), base);
    }

    proptest! {
        #[test]
        fn any_challenge_round_trips(key in 0u64..1 << 40, device_hash: [u8; 16]) {
            let challenge = ActivationChallenge { key_id: id(key), device_hash: DeviceHash::from_bytes(device_hash) };
            prop_assert_eq!(ActivationChallenge::parse(&challenge.code()), Ok(challenge));
        }

        #[test]
        fn arbitrary_text_never_panics_and_is_never_accepted(text in ".{0,120}") {
            prop_assert!(ActivationChallenge::parse(&text).is_err());
        }
    }
}
