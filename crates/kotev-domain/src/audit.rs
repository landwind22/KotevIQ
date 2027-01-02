//! The tamper-evident audit log (rule C-14). Each record's hash covers the previous hash,
//! the payload hash, the time and the actor, so any edit, removal or reordering breaks the chain.
//!
//! The domain defines what is hashed. The hash function itself is passed in, so this crate
//! links no cryptography.

use serde::{Deserialize, Serialize};

use crate::ids::KeyId;
use crate::tender::{NonEmptyText, Sha256Hex};
use crate::time::UtcMillis;

const DOMAIN_TAG: &[u8] = b"kotev-audit-v1";

/// One audited action. The payload itself is not stored, only its fingerprint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEntry {
    pub ts: UtcMillis,
    pub actor_key_id: KeyId,
    pub event_type: NonEmptyText,
    pub object_id: Option<String>,
    pub payload_hash: Sha256Hex,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditRecord {
    pub seq: u64,
    #[serde(flatten)]
    pub entry: AuditEntry,
    pub prev_hash: Option<Sha256Hex>,
    pub hash: Sha256Hex,
}

/// Where a chain stops verifying.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the audit chain is broken at record {seq}")]
pub struct ChainBreak {
    pub seq: u64,
}

fn put(out: &mut Vec<u8>, field: &[u8]) {
    // Length-prefixed, so two different records can never produce the same bytes.
    out.extend_from_slice(&u64::try_from(field.len()).unwrap_or(u64::MAX).to_be_bytes());
    out.extend_from_slice(field);
}

/// The exact bytes a record's hash covers.
pub fn chain_preimage(seq: u64, prev_hash: Option<&Sha256Hex>, entry: &AuditEntry) -> Vec<u8> {
    let mut out = Vec::with_capacity(256);
    put(&mut out, DOMAIN_TAG);
    put(&mut out, &seq.to_be_bytes());
    put(&mut out, prev_hash.map_or("", Sha256Hex::as_str).as_bytes());
    put(&mut out, &entry.ts.get().to_be_bytes());
    put(&mut out, entry.actor_key_id.to_string().as_bytes());
    put(&mut out, entry.event_type.as_str().as_bytes());
    put(&mut out, &[u8::from(entry.object_id.is_some())]);
    put(&mut out, entry.object_id.as_deref().unwrap_or("").as_bytes());
    put(&mut out, entry.payload_hash.as_str().as_bytes());
    out
}

/// Appends `entry` after `prev`, the current last record.
pub fn seal(prev: Option<&AuditRecord>, entry: AuditEntry, sha256: impl Fn(&[u8]) -> Sha256Hex) -> AuditRecord {
    let seq = prev.map_or(1, |p| p.seq.saturating_add(1));
    let prev_hash = prev.map(|p| p.hash.clone());
    let hash = sha256(&chain_preimage(seq, prev_hash.as_ref(), &entry));
    AuditRecord { seq, entry, prev_hash, hash }
}

/// Checks a whole log, first record to last.
pub fn verify_chain<'a>(
    records: impl IntoIterator<Item = &'a AuditRecord>,
    sha256: impl Fn(&[u8]) -> Sha256Hex,
) -> Result<(), ChainBreak> {
    let mut prev: Option<&AuditRecord> = None;
    for record in records {
        let expected_seq = prev.map_or(1, |p| p.seq.saturating_add(1));
        let linked = record.seq == expected_seq && record.prev_hash.as_ref() == prev.map(|p| &p.hash);
        let intact = record.hash == sha256(&chain_preimage(record.seq, record.prev_hash.as_ref(), &record.entry));
        if !(linked && intact) {
            return Err(ChainBreak { seq: record.seq });
        }
        prev = Some(record);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use super::*;
    use crate::ids::Uuid7;

    /// A stand-in for SHA-256, good enough to tell two preimages apart in a test.
    fn toy_hash(bytes: &[u8]) -> Sha256Hex {
        let mut state =
            [0xcbf2_9ce4_8422_2325_u64, 0x8422_2325_cbf2_9ce4, 0x1234_5678_9abc_def0, 0x0fed_cba9_8765_4321];
        for (i, byte) in bytes.iter().enumerate() {
            let slot = i % 4;
            state[slot] = (state[slot] ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3).rotate_left(13);
            state[(slot + 1) % 4] ^= state[slot];
        }
        let hex = state.iter().fold(String::new(), |mut hex, word| {
            let _ = write!(hex, "{word:016x}");
            hex
        });
        Sha256Hex::parse(&hex).unwrap()
    }

    fn entry(n: u8, event_type: &str) -> AuditEntry {
        AuditEntry {
            ts: UtcMillis::new(i64::from(n) * 1_000).unwrap(),
            actor_key_id: Uuid7::from_parts(7, &[7; 10]).into(),
            event_type: NonEmptyText::new(event_type).unwrap(),
            object_id: Some(format!("object-{n}")),
            payload_hash: toy_hash(&[n]),
        }
    }

    fn log(len: u8) -> Vec<AuditRecord> {
        let mut records: Vec<AuditRecord> = Vec::new();
        for n in 1..=len {
            let next = seal(records.last(), entry(n, "search"), toy_hash);
            records.push(next);
        }
        records
    }

    #[test]
    fn c_14_an_untouched_log_verifies() {
        assert_eq!(verify_chain(&log(5), toy_hash), Ok(()));
        assert_eq!(verify_chain(&[], toy_hash), Ok(()));
    }

    #[test]
    fn c_14_editing_any_field_breaks_the_chain_at_that_record() {
        let edits: [fn(&mut AuditRecord); 5] = [
            |r| r.entry.ts = UtcMillis::new(1).unwrap(),
            |r| r.entry.actor_key_id = Uuid7::from_parts(8, &[8; 10]).into(),
            |r| r.entry.event_type = NonEmptyText::new("publish").unwrap(),
            |r| r.entry.object_id = None,
            |r| r.entry.payload_hash = toy_hash(b"other"),
        ];
        for edit in edits {
            let mut records = log(4);
            edit(&mut records[2]);
            assert_eq!(verify_chain(&records, toy_hash), Err(ChainBreak { seq: 3 }));
        }
    }

    #[test]
    fn c_14_removing_a_record_breaks_the_chain() {
        let mut records = log(4);
        records.remove(1);
        assert_eq!(verify_chain(&records, toy_hash), Err(ChainBreak { seq: 3 }));
    }

    #[test]
    fn c_14_removing_the_first_record_breaks_the_chain() {
        let mut records = log(3);
        records.remove(0);
        assert_eq!(verify_chain(&records, toy_hash), Err(ChainBreak { seq: 2 }));
    }

    #[test]
    fn c_14_swapping_two_records_breaks_the_chain() {
        let mut records = log(4);
        records.swap(1, 2);
        assert_eq!(verify_chain(&records, toy_hash), Err(ChainBreak { seq: 3 }));
    }

    #[test]
    fn c_14_a_rewritten_tail_does_not_join_the_old_head() {
        let mut records = log(3);
        let forged = seal(None, entry(9, "search"), toy_hash);
        records[2] = AuditRecord { seq: 3, ..forged };
        assert_eq!(verify_chain(&records, toy_hash), Err(ChainBreak { seq: 3 }));
    }

    #[test]
    fn c_14_a_validly_hashed_record_with_bad_link_or_seq_breaks_the_chain() {
        let mut records = log(3);
        let e = entry(3, "search");
        records[2] =
            AuditRecord { seq: 3, entry: e.clone(), prev_hash: None, hash: toy_hash(&chain_preimage(3, None, &e)) };
        assert_eq!(verify_chain(&records, toy_hash), Err(ChainBreak { seq: 3 }));

        let mut bad_seq = log(3);
        let prev = bad_seq[1].hash.clone();
        bad_seq[2] = AuditRecord {
            seq: 99,
            entry: e.clone(),
            prev_hash: Some(prev.clone()),
            hash: toy_hash(&chain_preimage(99, Some(&prev), &e)),
        };
        assert_eq!(verify_chain(&bad_seq, toy_hash), Err(ChainBreak { seq: 99 }));
    }

    #[test]
    fn a_missing_object_differs_from_an_empty_one() {
        let mut with_empty = entry(1, "search");
        with_empty.object_id = Some(String::new());
        let mut without = entry(1, "search");
        without.object_id = None;
        assert_ne!(chain_preimage(1, None, &with_empty), chain_preimage(1, None, &without));
    }
}
