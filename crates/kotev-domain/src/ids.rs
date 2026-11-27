//! Identifiers. Every ID is a `UUIDv7`, which sorts by creation time (rule C-20).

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
    /// One tender.
    TenderId,
    /// One Work Pack: the event stream of one tender. It travels in the clear on the envelope.
    WorkpackId,
    /// One file in a tender pack.
    DocId,
    /// One department's section of a tender.
    SectionId,
    /// One clause-level requirement.
    ReqId,
    /// One immutable published version of a section.
    VersionId,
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
    /// One Final Polish suggestion.
    SuggestionId,
    /// One planned notification.
    NotificationId,
    /// One synced event.
    EventId,
);

/// The random value a creating PC puts into `TenderCreated`.
///
/// A Work Pack ID is derived from this value and the creating device (`kotev_crypto::creation`),
/// so no other PC can write a creation event for the same Work Pack. Written as 32 lowercase
/// hex characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct CreationNonce([u8; 16]);

impl CreationNonce {
    /// The caller supplies the randomness, so the domain reads no random source.
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    pub const fn to_bytes(self) -> [u8; 16] {
        self.0
    }
}

impl fmt::Display for CreationNonce {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl FromStr for CreationNonce {
    type Err = DomainError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let nibble = |c: u8| match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            _ => None,
        };
        let mut bytes = [0u8; 16];
        let pairs = s.as_bytes().as_chunks::<2>();
        if s.len() != 32 || !pairs.1.is_empty() {
            return Err(DomainError::MalformedNonce);
        }
        for (byte, [high, low]) in bytes.iter_mut().zip(pairs.0) {
            *byte = nibble(*high).zip(nibble(*low)).map(|(h, l)| h << 4 | l).ok_or(DomainError::MalformedNonce)?;
        }
        Ok(Self(bytes))
    }
}

impl TryFrom<String> for CreationNonce {
    type Error = DomainError;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

impl From<CreationNonce> for String {
    fn from(nonce: CreationNonce) -> Self {
        nonce.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_creation_nonce_has_one_text_form() {
        let nonce = CreationNonce::from_bytes([0x0f, 0xa0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 0xff]);
        assert_eq!(nonce.to_string(), "0fa00102030405060708090a0b0c0dff");
        assert_eq!(nonce.to_string().parse::<CreationNonce>(), Ok(nonce));
        for malformed in
            ["", "0FA00102030405060708090A0B0C0DFF", "0fa00102030405060708090a0b0c0df", "zz".repeat(16).as_str()]
        {
            assert_eq!(malformed.parse::<CreationNonce>(), Err(DomainError::MalformedNonce), "{malformed}");
        }
    }

    #[test]
    fn c_20_rejects_a_uuid_that_is_not_version_7() {
        let v4 = Uuid::from_u128(0x0000_0000_0000_4000_8000_0000_0000_0000);
        assert_eq!(Uuid7::new(v4), Err(DomainError::NotUuidV7));
        assert!(serde_json::from_str::<TenderId>(&format!("\"{v4}\"")).is_err());
    }

    #[test]
    fn c_20_ids_sort_by_creation_time() {
        let earlier = Uuid7::from_parts(1_000, &[0xff; 10]);
        let later = Uuid7::from_parts(2_000, &[0x00; 10]);
        assert!(TenderId::from(earlier) < TenderId::from(later));
    }

    #[test]
    fn an_id_round_trips_through_text_and_json() {
        let id = ReqId::from(Uuid7::from_parts(1_795_262_190_981, &[7; 10]));
        assert_eq!(id.to_string().parse::<ReqId>(), Ok(id));
        let json = serde_json::to_string(&id).unwrap();
        assert_eq!(serde_json::from_str::<ReqId>(&json).unwrap(), id);
    }
}
