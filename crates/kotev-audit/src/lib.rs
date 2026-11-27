//! This PC's hash-chained audit log (C-14): check it, and export it as a signed report for a
//! client's auditor.
//!
//! The log holds fingerprints and identifiers, never tender content, so the export holds none
//! either. The export is signed by the device's Ed25519 key over a [`Framed`] encoding of every
//! field, so an auditor's tool with the device's public key can tell whether anything was
//! edited, removed, reordered or added after export.

use kotev_app::ports::{AuditLog, Digest as _, PortError};
use kotev_crypto::{DeviceIdentity, DevicePublic, Framed, Sha256Digest, Signature};
use kotev_domain::audit::{AuditRecord, ChainBreak, chain_preimage, verify_chain};
use kotev_domain::ids::DeviceId;
use kotev_domain::tender::Sha256Hex;
use kotev_domain::time::UtcMillis;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// The export format this build writes and reads.
pub const FORMAT_VERSION: u16 = 1;
/// The largest export this build writes or reads. A record takes about 450 bytes, so this
/// holds well over a hundred thousand records.
pub const MAX_EXPORT_BYTES: usize = 64 * 1024 * 1024;

const SIGNATURE_DOMAIN: &str = "KotevIQ/audit-export/signature/v1";

/// Why a log or an export did not check out. No variant carries record content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum AuditError {
    #[error(transparent)]
    Port(#[from] PortError),
    /// A record does not follow from the one before it.
    #[error(transparent)]
    Broken(#[from] ChainBreak),
    #[error("the export is larger than this tool reads")]
    TooLarge,
    #[error("the bytes are not an audit export")]
    Malformed,
    #[error("the export is in a format version this tool does not read")]
    UnknownFormat,
    #[error("the export names a device other than the one it is checked against")]
    WrongDevice,
    #[error("the export signature does not match the device key")]
    BadSignature,
    #[error("the export's chain head is not the hash of its last record")]
    HeadMismatch,
}

/// Checks the whole log with SHA-256. On a break, the error names the first record that does
/// not follow from the one before it.
pub fn verify_log(log: &dyn AuditLog) -> Result<(), AuditError> {
    verify_chain(&log.records()?, |bytes| Sha256Digest.sha256(bytes))?;
    Ok(())
}

/// The report an auditor receives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuditExport {
    pub format_version: u16,
    /// The PC whose log this is.
    pub device_id: DeviceId,
    pub exported_at: UtcMillis,
    /// The hash of the last record, or `None` for an empty log.
    pub chain_head: Option<Sha256Hex>,
    /// Every record, first to last.
    pub records: Vec<AuditRecord>,
}

/// The export as it is written to a file.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SignedExport {
    report: AuditExport,
    signature: Signature,
}

/// Every field of the report in one unambiguous byte form. Each record contributes the exact
/// bytes its hash covers, then its hash.
fn signed_message(report: &AuditExport) -> Framed {
    let mut fields: Vec<Vec<u8>> = vec![
        report.format_version.to_be_bytes().to_vec(),
        report.device_id.get().get().as_bytes().to_vec(),
        report.exported_at.get().to_be_bytes().to_vec(),
        report.chain_head.as_ref().map_or("", Sha256Hex::as_str).as_bytes().to_vec(),
    ];
    for record in &report.records {
        fields.push(chain_preimage(record.seq, record.prev_hash.as_ref(), &record.entry));
        fields.push(record.hash.as_str().as_bytes().to_vec());
    }
    let parts: Vec<&[u8]> = fields.iter().map(Vec::as_slice).collect();
    Framed::new(SIGNATURE_DOMAIN, &parts)
}

fn encode(report: AuditExport, device: &DeviceIdentity) -> Result<Vec<u8>, AuditError> {
    let signature = device.sign(&signed_message(&report));
    let bytes = serde_json::to_vec(&SignedExport { report, signature }).map_err(|_| AuditError::Malformed)?;
    if bytes.len() > MAX_EXPORT_BYTES { Err(AuditError::TooLarge) } else { Ok(bytes) }
}

/// Exports the log as a report signed by this PC. A broken chain is refused, never signed.
pub fn export(log: &dyn AuditLog, device: &DeviceIdentity, now: UtcMillis) -> Result<Vec<u8>, AuditError> {
    let records = log.records()?;
    verify_chain(&records, |bytes| Sha256Digest.sha256(bytes))?;
    let chain_head = records.last().map(|record| record.hash.clone());
    let device_id = device.device_id();
    encode(AuditExport { format_version: FORMAT_VERSION, device_id, exported_at: now, chain_head, records }, device)
}

/// What an auditor's tool runs: checks the size, the device, the signature, the chain and the
/// head, in that order, and returns the report only if all hold.
pub fn verify_export(bytes: &[u8], device: &DevicePublic) -> Result<AuditExport, AuditError> {
    if bytes.len() > MAX_EXPORT_BYTES {
        return Err(AuditError::TooLarge);
    }
    let SignedExport { report, signature } = serde_json::from_slice(bytes).map_err(|_| AuditError::Malformed)?;
    if report.format_version != FORMAT_VERSION {
        return Err(AuditError::UnknownFormat);
    }
    if report.device_id != device.device_id {
        return Err(AuditError::WrongDevice);
    }
    device.ed25519_public.verify(&signed_message(&report), &signature).map_err(|_| AuditError::BadSignature)?;
    verify_chain(&report.records, |bytes| Sha256Digest.sha256(bytes))?;
    if report.chain_head != report.records.last().map(|record| record.hash.clone()) {
        return Err(AuditError::HeadMismatch);
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use kotev_app::ports::PortResult;
    use kotev_crypto::DeviceIdentity;
    use kotev_domain::audit::{AuditEntry, seal};
    use kotev_domain::tender::NonEmptyText;
    use kotev_testkit::fakes::FakeDigest;
    use kotev_testkit::fixtures::{id, sha, ts};

    use super::*;

    /// A log in memory, sealed with whichever hash the test picks.
    struct Log(Mutex<Vec<AuditRecord>>);

    impl Log {
        fn of(len: u8, hash: impl Fn(&[u8]) -> Sha256Hex) -> Self {
            let mut records: Vec<AuditRecord> = Vec::new();
            for n in 1..=len {
                let entry = AuditEntry {
                    ts: ts("2027-01-10T09:00:00Z"),
                    actor_key_id: id(2),
                    event_type: NonEmptyText::new("DocumentAdded").unwrap(),
                    object_id: Some(id::<DeviceId>(u64::from(n)).to_string()),
                    payload_hash: sha(n),
                };
                let next = seal(records.last(), entry, &hash);
                records.push(next);
            }
            Self(Mutex::new(records))
        }
    }

    impl AuditLog for Log {
        fn append(&self, entry: AuditEntry) -> PortResult<AuditRecord> {
            let mut records = self.0.lock().unwrap();
            let record = seal(records.last(), entry, |bytes| Sha256Digest.sha256(bytes));
            records.push(record.clone());
            Ok(record)
        }

        fn records(&self) -> PortResult<Vec<AuditRecord>> {
            Ok(self.0.lock().unwrap().clone())
        }
    }

    /// A named change to the records of a signed export.
    type Edit = (&'static str, fn(&mut Vec<AuditRecord>));

    fn real(bytes: &[u8]) -> Sha256Hex {
        Sha256Digest.sha256(bytes)
    }

    /// A device whose keystore bytes are all `n`, with its public part.
    fn device(n: u8) -> (DevicePublic, DeviceIdentity) {
        let identity = DeviceIdentity::from_keystore_bytes(id(100 + u64::from(n)), &[n; 64]);
        (identity.public().unwrap(), identity)
    }

    fn exported(log: &Log, (_, identity): &(DevicePublic, DeviceIdentity)) -> Vec<u8> {
        export(log, identity, ts("2027-03-11T10:00:00Z")).unwrap()
    }

    fn parse(bytes: &[u8]) -> SignedExport {
        serde_json::from_slice(bytes).unwrap()
    }

    fn reencode(signed: &SignedExport) -> Vec<u8> {
        serde_json::to_vec(signed).unwrap()
    }

    #[test]
    fn c_14_an_untouched_log_and_its_export_verify() {
        let log = Log::of(4, real);
        let ours = device(1);
        assert_eq!(verify_log(&log), Ok(()));

        let report = verify_export(&exported(&log, &ours), &ours.0).unwrap();
        assert_eq!(report.records, log.records().unwrap());
        assert_eq!(report.chain_head, Some(report.records[3].hash.clone()));
        assert_eq!(report.device_id, ours.0.device_id);
        assert_eq!(report.format_version, FORMAT_VERSION);

        let empty = Log::of(0, real);
        assert_eq!(verify_export(&exported(&empty, &ours), &ours.0).map(|r| r.chain_head), Ok(None));
    }

    #[test]
    fn c_14_the_log_is_checked_with_real_sha256() {
        assert_eq!(verify_log(&Log::of(3, FakeDigest::hash)), Err(AuditError::Broken(ChainBreak { seq: 1 })));
        let edited = Log::of(3, real);
        edited.0.lock().unwrap()[1].entry.payload_hash = sha(99);
        assert_eq!(verify_log(&edited), Err(AuditError::Broken(ChainBreak { seq: 2 })));
        let ours = device(1);
        assert_eq!(
            export(&edited, &ours.1, ts("2027-03-11T10:00:00Z")),
            Err(AuditError::Broken(ChainBreak { seq: 2 })),
            "a broken chain is never signed"
        );
    }

    #[test]
    fn c_14_an_export_with_one_record_edited_removed_or_reordered_fails() {
        let ours = device(1);
        let bytes = exported(&Log::of(4, real), &ours);
        let edits: [Edit; 5] = [
            ("edited", |r| r[1].entry.event_type = NonEmptyText::new("SectionVersionPublished").unwrap()),
            ("edited time", |r| r[2].entry.ts = ts("2027-01-01T00:00:00Z")),
            ("removed", |r| {
                r.remove(1);
            }),
            ("removed last", |r| {
                r.pop();
            }),
            ("reordered", |r| r.swap(1, 2)),
        ];
        for (case, edit) in edits {
            let mut signed = parse(&bytes);
            edit(&mut signed.report.records);
            assert_eq!(verify_export(&reencode(&signed), &ours.0), Err(AuditError::BadSignature), "{case}");
        }
        let mut later = parse(&bytes);
        later.report.exported_at = ts("2027-03-12T10:00:00Z");
        assert_eq!(verify_export(&reencode(&later), &ours.0), Err(AuditError::BadSignature), "export time");
    }

    #[test]
    fn c_14_an_export_signed_by_another_device_fails() {
        let (ours, theirs) = (device(1), device(2));
        let their_export = exported(&Log::of(3, real), &theirs);
        assert_eq!(verify_export(&their_export, &ours.0), Err(AuditError::WrongDevice));

        // Their export relabelled with our device ID still carries their signature.
        let mut relabelled = parse(&their_export);
        relabelled.report.device_id = ours.0.device_id;
        assert_eq!(verify_export(&reencode(&relabelled), &ours.0), Err(AuditError::BadSignature));
    }

    #[test]
    fn c_14_an_export_re_signed_after_tampering_fails_against_the_original_key() {
        let (ours, attacker) = (device(1), device(2));
        let mut signed = parse(&exported(&Log::of(3, real), &ours));
        signed.report.records.remove(1);
        let resigned = encode(signed.report, &attacker.1).unwrap();
        assert_eq!(verify_export(&resigned, &ours.0), Err(AuditError::BadSignature));
    }

    #[test]
    fn c_14_a_broken_chain_or_head_fails_even_under_the_devices_own_signature() {
        let ours = device(1);
        let signed = parse(&exported(&Log::of(3, real), &ours));

        let mut edited = signed.report.clone();
        edited.records[1].entry.payload_hash = sha(99);
        assert_eq!(
            verify_export(&encode(edited, &ours.1).unwrap(), &ours.0),
            Err(AuditError::Broken(ChainBreak { seq: 2 }))
        );
        let mut headless = signed.report;
        headless.chain_head = Some(headless.records[0].hash.clone());
        assert_eq!(verify_export(&encode(headless, &ours.1).unwrap(), &ours.0), Err(AuditError::HeadMismatch));
    }

    #[test]
    fn an_export_that_is_too_large_malformed_or_of_another_format_is_refused_before_its_signature() {
        let ours = device(1);
        let bytes = exported(&Log::of(2, real), &ours);
        let mut oversized = bytes.clone();
        oversized.resize(MAX_EXPORT_BYTES + 1, b' ');
        assert_eq!(verify_export(&oversized, &ours.0), Err(AuditError::TooLarge));

        let mut extra = serde_json::from_slice::<serde_json::Value>(&bytes).unwrap();
        extra["report"]["note"] = "added".into();
        for malformed in [&b"{}"[..], b"not json", &bytes[..bytes.len() / 2], &serde_json::to_vec(&extra).unwrap()] {
            assert_eq!(verify_export(malformed, &ours.0), Err(AuditError::Malformed));
        }

        let mut future = parse(&bytes).report;
        future.format_version = FORMAT_VERSION + 1;
        assert_eq!(verify_export(&encode(future, &ours.1).unwrap(), &ours.0), Err(AuditError::UnknownFormat));
    }
}
