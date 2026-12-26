//! This PC's view of its organisation: the Authority key it pinned and the newest device
//! directory it accepted under that key.
//!
//! The rules are `kotev_crypto::enrolment`. This type applies them to the pin kept in the
//! local store and writes the audit entry when a pinned key is replaced. Every device a sync
//! round trusts comes from here.

use std::collections::BTreeMap;
use std::sync::Arc;

use kotev_app::ports::{AuditLog, Clock, Digest as _, PortError, PortErrorKind, PortResult};
use kotev_crypto::Sha256Digest;
use kotev_crypto::device::DevicePublic;
use kotev_crypto::directory::VerifiedDirectory;
use kotev_crypto::enrolment::{self, NOT_ENROLLED, PinStore, Pinned, RePin};
use kotev_domain::audit::AuditEntry;
use kotev_domain::ids::DeviceId;
use kotev_domain::tender::NonEmptyText;
use kotev_domain::time::UtcMillis;

/// The audit entry written when the key holder confirms a new Authority key. Its object is
/// the new key's short code, and its payload hash is that of the directory that was imported.
pub const RE_PINNED: &str = "AuthorityKeyRePinned";

const AUDIT_ENTRY: PortError = PortError::new(PortErrorKind::Invalid, "audit entry for a re-pinned authority key");

/// The pinned Authority key and the device directory of this PC.
#[derive(Clone)]
#[expect(missing_debug_implementations, reason = "every field but the device is a trait object")]
pub struct OrgDirectory {
    pins: Arc<dyn PinStore>,
    audit: Arc<dyn AuditLog>,
    clock: Arc<dyn Clock>,
    device: DevicePublic,
}

impl OrgDirectory {
    /// `pins` and `audit` are the local store. `device` is this PC.
    pub fn new(pins: Arc<dyn PinStore>, audit: Arc<dyn AuditLog>, clock: Arc<dyn Clock>, device: DevicePublic) -> Self {
        Self { pins, audit, clock, device }
    }

    /// Pins the Authority key of a signed directory, after the key holder confirmed that
    /// key's short code with the Authority (ADR-0015).
    ///
    /// Refused, with nothing pinned, when the code is not that key's, when the directory
    /// does not verify or does not list this PC, and when another key is already pinned and
    /// `re_pin` does not confirm the replacement. A confirmed replacement is written to the
    /// audit log before the pin changes.
    pub fn enrol(
        &self,
        directory_bytes: &[u8],
        fingerprint_code: &str,
        re_pin: RePin,
    ) -> PortResult<VerifiedDirectory> {
        let current = self.pins.pinned()?;
        let enrolled = enrolment::enrol(current.as_ref(), directory_bytes, fingerprint_code, &self.device, re_pin)?;
        if enrolled.replaced.is_some() {
            self.audit.append(AuditEntry {
                ts: self.clock.now(),
                actor_key_id: enrolled.key_id,
                event_type: NonEmptyText::new(RE_PINNED).map_err(|_| AUDIT_ENTRY)?,
                object_id: Some(enrolled.pinned.authority.fingerprint_code()),
                payload_hash: Sha256Digest.sha256(directory_bytes),
            })?;
        }
        self.pins.pin(&enrolled.pinned)?;
        self.record_listed(&enrolled.directory)?;
        Ok(enrolled.directory)
    }

    /// Takes a directory this PC was sent, or signed itself: only under the pinned key, and
    /// never one older than it holds (ADR-0016).
    pub fn adopt(&self, directory_bytes: &[u8]) -> PortResult<VerifiedDirectory> {
        let (next, verified) = enrolment::adopt(&self.pinned()?, directory_bytes)?;
        self.pins.pin(&next)?;
        self.record_listed(&verified)?;
        Ok(verified)
    }

    /// When this PC first saw each device listed in a directory it enrolled with or adopted, by
    /// its own clock then, which a thief cannot set.
    pub fn first_listed(&self) -> PortResult<BTreeMap<DeviceId, UtcMillis>> {
        self.pins.first_listed()
    }

    fn record_listed(&self, directory: &VerifiedDirectory) -> PortResult<()> {
        let devices: Vec<DeviceId> = directory.entries().iter().map(|entry| entry.device.device_id).collect();
        self.pins.record_listed(&devices, self.clock.now())
    }

    /// The directory in force, checked again under the pinned key.
    pub fn current(&self) -> PortResult<VerifiedDirectory> {
        enrolment::current(&self.pinned()?)
    }

    /// The pin, or [`NOT_ENROLLED`] before the PC has one.
    pub fn pinned(&self) -> PortResult<Pinned> {
        self.pins.pinned()?.ok_or(NOT_ENROLLED)
    }
}
