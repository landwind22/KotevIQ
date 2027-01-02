//! Identifiers. An ID that names a thing someone chose is a `UUIDv7`, which sorts by creation
//! time (rule C-20). An ID that names content is the SHA-256 of that content, so one name can
//! never carry two contents: events, Work Packs and section versions. The domain holds those
//! values and never computes one; `kotev-crypto` does, behind the `EventNames` port.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::DomainError;

/// A UUID that has been checked to be version 7.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "Uuid", into = "Uuid")]
pub struct Uuid7(Uuid);

impl Uuid7 {
    pub fn new(uuid: Uuid) -> Result<Self, DomainError> {
        if uuid.get_version_num() == 7 { Ok(Self(uuid)) } else { Err(DomainError::NotUuidV7) }
    }

    /// Builds a `UUIDv7` from a Unix time and ten bytes of randomness.
    /// The caller supplies both, so the domain reads no clock and no random source.
    pub const fn from_parts(unix_ms: u64, random: &[u8; 10]) -> Self {
        Self(uuid::Builder::from_unix_timestamp_millis(unix_ms, random).into_uuid())
    }

    pub const fn get(self) -> Uuid {
        self.0
    }
}

impl TryFrom<Uuid> for Uuid7 {
    type Error = DomainError;
    fn try_from(uuid: Uuid) -> Result<Self, Self::Error> {
        Self::new(uuid)
    }
}

impl From<Uuid7> for Uuid {
    fn from(id: Uuid7) -> Self {
        id.0
    }
}

impl FromStr for Uuid7 {
    type Err = DomainError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Uuid::parse_str(s).map_err(|_| DomainError::NotUuidV7).and_then(Self::new)
    }
}

impl fmt::Display for Uuid7 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

macro_rules! id_type {
    ($($(#[$doc:meta])* $name:ident),+ $(,)?) => {$(
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(Uuid7);

        impl $name {
            pub const fn get(self) -> Uuid7 {
                self.0
            }
        }

        impl From<Uuid7> for $name {
            fn from(id: Uuid7) -> Self {
                Self(id)
            }
        }

        impl FromStr for $name {
            type Err = DomainError;
            fn from_str(s: &str) -> Result<Self, Self::Err> {
                s.parse().map(Self)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }
    )+};
}

id_type!(
    /// An organisation that holds a licence package.
    OrgId,
    /// One licence key, tied to one named person.
    KeyId,
    /// One registered PC.
    DeviceId,
    /// One file in a tender pack.
    DocId,
    /// One department's section of a tender.
    SectionId,
    /// One clause-level requirement.
    ReqId,
    /// One piece of evidence attached to a requirement.
    EvidenceId,
    /// One entry on the missing-document list.
    MissingItemId,
    /// One internal milestone.
    MilestoneId,
    /// One logged deadline change.
    DeadlineChangeId,
    /// One release round approved by the Authority.
    ApprovalId,
    /// One doubt about something the AI wrote.
    DoubtId,
    /// One Final Polish suggestion.
    SuggestionId,
    /// One planned notification.
    NotificationId,
);

/// Bytes from their text form: lower-case hex, two characters a byte, nothing else.
fn from_hex<const N: usize>(s: &str) -> Option<[u8; N]> {
    let nibble = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    let (pairs, rest) = s.as_bytes().as_chunks::<2>();
    if pairs.len() != N || !rest.is_empty() {
        return None;
    }
    let mut bytes = [0u8; N];
    for (byte, [high, low]) in bytes.iter_mut().zip(pairs) {
        *byte = nibble(*high).zip(nibble(*low)).map(|(h, l)| h * 16 + l)?;
    }
    Some(bytes)
}

fn write_hex(bytes: &[u8], f: &mut fmt::Formatter<'_>) -> fmt::Result {
    bytes.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
}

macro_rules! hex_bytes {
    ($($(#[$doc:meta])* $name:ident($len:literal, $error:ident)),+ $(,)?) => {$(
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name([u8; $len]);

        impl $name {
            pub const fn from_bytes(bytes: [u8; $len]) -> Self {
                Self(bytes)
            }

            pub const fn to_bytes(self) -> [u8; $len] {
                self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write_hex(&self.0, f)
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({self})", stringify!($name))
            }
        }

        impl FromStr for $name {
            type Err = DomainError;
            fn from_str(s: &str) -> Result<Self, Self::Err> {
                from_hex(s).map(Self).ok_or(DomainError::$error)
            }
        }

        impl TryFrom<String> for $name {
            type Error = DomainError;
            fn try_from(s: String) -> Result<Self, Self::Error> {
                s.parse()
            }
        }

        impl From<$name> for String {
            fn from(value: $name) -> Self {
                value.to_string()
            }
        }
    )+};
}

hex_bytes!(
    /// One event: SHA-256 over its Work Pack, its key epoch, its author device and the exact
    /// bytes of its payload. Nobody chooses it.
    EventId(32, MalformedDigest),
    /// One Work Pack, the event stream of one tender, and so the tender's own ID: the name its
    /// creation event has under the all-zero Work Pack field [`WorkpackId::ZERO`]. A second,
    /// different creation event names another Work Pack.
    WorkpackId(32, MalformedDigest),
    /// One immutable published version of a section: SHA-256 of its sealed bytes.
    VersionId(32, MalformedDigest),
    /// SHA-256 of the exact plaintext bytes of an event's payload. It travels in the clear, so
    /// a host can check an event's name without a key.
    ContentHash(32, MalformedDigest),
    /// Sixteen random bytes in every event's payload, so an event's public name cannot confirm
    /// a guess of a short payload.
    Salt(16, MalformedSalt),
    /// SHA-256 over a fixed domain, a content key's epoch and its 32 secret bytes
    /// (`kotev_crypto::ContentKey::commitment`), in the payload of the event that
    /// starts that epoch: the creation for epoch 1, a rotation for its new epoch. The creation's
    /// commitment is in the hash its name, the Work Pack's ID, is made of. A PC keeps a granted key
    /// only when it matches, so whoever may grant cannot hand out a key of its own.
    KeyCommitment(32, MalformedDigest),
    /// The organisation's recovery key's signature over one event's name, made in the recovery
    /// ceremony (UC-13, FR-88). The domain cannot check it: `kotev-crypto` keeps one on an
    /// event only after it verified it.
    Attestation(64, MalformedDigest),
);

impl WorkpackId {
    /// The Work Pack field a creation event is named under, because its Work Pack is its name.
    pub const ZERO: Self = Self([0; 32]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_salt_has_one_text_form() {
        let salt = Salt::from_bytes([0x0f, 0xa0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 0xff]);
        assert_eq!(salt.to_string(), "0fa00102030405060708090a0b0c0dff");
        assert_eq!(salt.to_string().parse::<Salt>(), Ok(salt));
        for malformed in
            ["", "0FA00102030405060708090A0B0C0DFF", "0fa00102030405060708090a0b0c0df", "zz".repeat(16).as_str()]
        {
            assert_eq!(malformed.parse::<Salt>(), Err(DomainError::MalformedSalt), "{malformed}");
        }
    }

    #[test]
    fn a_hash_name_is_64_lower_case_hex_characters_and_nothing_else() {
        let name = EventId::from_bytes([0xab; 32]);
        assert_eq!(name.to_string(), "ab".repeat(32));
        assert_eq!(serde_json::to_string(&name).unwrap(), format!("\"{}\"", "ab".repeat(32)));
        assert_eq!(serde_json::from_str::<EventId>(&format!("\"{name}\"")).unwrap(), name);
        let uuid = "0193c5e2-7b1a-7c3e-9a1f-4b2d6e8f0a11";
        for malformed in
            [uuid.to_owned(), "AB".repeat(32), "ab".repeat(31), "ab".repeat(33), format!("{}g", "a".repeat(63))]
        {
            assert_eq!(malformed.parse::<WorkpackId>(), Err(DomainError::MalformedDigest), "{malformed}");
        }
    }

    #[test]
    fn c_20_rejects_a_uuid_that_is_not_version_7() {
        let v4 = Uuid::from_u128(0x0000_0000_0000_4000_8000_0000_0000_0000);
        assert_eq!(Uuid7::new(v4), Err(DomainError::NotUuidV7));
        assert!(serde_json::from_str::<OrgId>(&format!("\"{v4}\"")).is_err());
    }

    #[test]
    fn c_20_ids_sort_by_creation_time() {
        let earlier = Uuid7::from_parts(1_000, &[0xff; 10]);
        let later = Uuid7::from_parts(2_000, &[0x00; 10]);
        assert!(DocId::from(earlier) < DocId::from(later));
    }

    #[test]
    fn an_id_round_trips_through_text_and_json() {
        let id = ReqId::from(Uuid7::from_parts(1_795_262_190_981, &[7; 10]));
        assert_eq!(id.to_string().parse::<ReqId>(), Ok(id));
        let json = serde_json::to_string(&id).unwrap();
        assert_eq!(serde_json::from_str::<ReqId>(&json).unwrap(), id);
    }
}
