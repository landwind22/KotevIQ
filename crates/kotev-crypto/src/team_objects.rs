//! Shared signed wire formats for team objects that travel beside events: offered passages, alert
//! addresses, the standby PC choice, standby delivery credentials, and sealed reminder attempts.
//!
//! Folder mode writes these as loose files; hosted mode stores them as immutable versioned objects
//! inside a Work Pack so the server verifies signer membership and exact slot binding without
//! holding any content key or reading any plaintext.

use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use kotev_domain::ids::{DeviceId, KeyId, Uuid7, WorkpackId};
use kotev_domain::time::UtcMillis;
use serde::{Deserialize, Serialize};

use crate::b64;
use crate::device::{DeviceDirectory, DevicePublic};
use crate::framing::Framed;
use crate::signature::Signature;

pub const MAX_OFFERS_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_ALERT_ADDRESS_BYTES: usize = 64 * 1024;
pub const MAX_STANDBY_PC_BYTES: usize = 64 * 1024;
pub const MAX_STANDBY_DELIVERY_BYTES: usize = 256 * 1024;
pub const MAX_REMINDER_ATTEMPTS_BYTES: usize = 256 * 1024;
pub const MAX_DECISION_TRAIL_BYTES: usize = 16 * 1024 * 1024;

pub const OFFERS_PURPOSE: &str = "KotevIQ/offered-passages/v1";
pub const OFFERS_SIGNATURE: &str = "KotevIQ/offered-passages/signature/v1";
pub const DECISION_TRAIL_PURPOSE: &str = "KotevIQ/decision-trail/v1";
pub const DECISION_TRAIL_SIGNATURE: &str = "KotevIQ/decision-trail/signature/v1";
pub const ALERT_ADDRESS_PURPOSE: &str = "KotevIQ/alert-address/v1";
pub const ALERT_ADDRESS_SIGNATURE: &str = "KotevIQ/alert-address/signature/v1";
pub const STANDBY_PC_SIGNATURE: &str = "KotevIQ/standby-pc/signature/v1";
pub const STANDBY_DELIVERY_PURPOSE: &str = "KotevIQ/standby-delivery/v1";
pub const STANDBY_DELIVERY_SIGNATURE: &str = "KotevIQ/standby-delivery/signature/v1";
pub const SEALED_ATTEMPTS_DOMAIN: &str = "KotevIQ/reminder-attempts/sealed/v1";

pub const TOO_LARGE: PortError = PortError::new(PortErrorKind::Invalid, "team object too large");
pub const MALFORMED: PortError = PortError::new(PortErrorKind::Corrupt, "team object malformed");
pub const UNKNOWN_SIGNER: PortError = PortError::new(PortErrorKind::Denied, "team object signer unknown");
pub const BAD_SIGNATURE: PortError = PortError::new(PortErrorKind::Corrupt, "team object signature");
pub const WRONG_SLOT: PortError = PortError::new(PortErrorKind::Corrupt, "team object stored under another name");
pub const WRONG_WORKPACK: PortError = PortError::new(PortErrorKind::Invalid, "team object from another work pack");

fn id_bytes(id: Uuid7) -> [u8; 16] {
    id.get().into_bytes()
}

/// Binds both the seal and the signature of an offered-passages object to one tender, sender,
/// recipient Authority PC, and timestamp.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SealedRoute {
    pub tender_id: WorkpackId,
    pub signer_device_id: DeviceId,
    pub sealed_for: DeviceId,
    pub written_at: UtcMillis,
}

impl SealedRoute {
    pub fn framed(&self, label: &'static str, rest: &[u8]) -> Framed {
        let (tender, at) = (self.tender_id.to_bytes(), self.written_at.get().to_be_bytes());
        let (from, to) = (id_bytes(self.signer_device_id.get()), id_bytes(self.sealed_for.get()));
        Framed::new(label, &[&tender, &from, &to, &at, rest])
    }

    pub fn purpose(&self) -> Framed {
        self.framed(OFFERS_PURPOSE, &[])
    }

    pub fn decision_trail_purpose(&self) -> Framed {
        self.framed(DECISION_TRAIL_PURPOSE, &[])
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionTrailFile {
    pub route: SealedRoute,
    pub sealed: String,
    pub signature: Signature,
}

impl DecisionTrailFile {
    pub fn is_signed_by(&self, device: &DevicePublic) -> bool {
        let message = self.route.framed(DECISION_TRAIL_SIGNATURE, self.sealed.as_bytes());
        device.ed25519_public.verify(&message, &self.signature).is_ok()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OffersFile {
    pub route: SealedRoute,
    pub sealed: String,
    pub signature: Signature,
}

impl OffersFile {
    pub fn is_signed_by(&self, device: &DevicePublic) -> bool {
        let message = self.route.framed(OFFERS_SIGNATURE, self.sealed.as_bytes());
        device.ed25519_public.verify(&message, &self.signature).is_ok()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AlertAddressFile {
    pub device_id: DeviceId,
    pub sealed_for: DeviceId,
    pub saved_at: UtcMillis,
    pub key_id: KeyId,
    pub sealed: String,
    pub signature: Signature,
}

pub fn address_purpose(authority: DeviceId, key_id: KeyId) -> Framed {
    Framed::new(ALERT_ADDRESS_PURPOSE, &[&id_bytes(authority.get()), &id_bytes(key_id.get())])
}

pub fn address_signature_message(
    device_id: DeviceId,
    sealed_for: DeviceId,
    saved_at: UtcMillis,
    key_id: KeyId,
    sealed: &str,
) -> Framed {
    Framed::new(
        ALERT_ADDRESS_SIGNATURE,
        &[
            &id_bytes(device_id.get()),
            &id_bytes(sealed_for.get()),
            &saved_at.get().to_be_bytes(),
            &id_bytes(key_id.get()),
            sealed.as_bytes(),
        ],
    )
}

impl AlertAddressFile {
    pub fn is_signed_by(&self, device: &DevicePublic) -> bool {
        let message =
            address_signature_message(self.device_id, self.sealed_for, self.saved_at, self.key_id, &self.sealed);
        device.ed25519_public.verify(&message, &self.signature).is_ok()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StandbyPcFile {
    pub signer_device_id: DeviceId,
    pub device_id: Option<DeviceId>,
    pub updated_at: i64,
    pub signature: Signature,
}

pub fn standby_signature_message(signer: DeviceId, named: Option<DeviceId>, updated_at: i64) -> Framed {
    let signer_bytes = id_bytes(signer.get());
    let flag = [u8::from(named.is_some())];
    let named_bytes = named.map_or([0; 16], |id| id_bytes(id.get()));
    let updated = updated_at.to_be_bytes();
    Framed::new(STANDBY_PC_SIGNATURE, &[&signer_bytes, &flag, &named_bytes, &updated])
}

impl StandbyPcFile {
    pub fn is_signed_by(&self, device: &DevicePublic) -> bool {
        let message = standby_signature_message(self.signer_device_id, self.device_id, self.updated_at);
        device.ed25519_public.verify(&message, &self.signature).is_ok()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StandbyDeliveryFile {
    pub signer_device_id: DeviceId,
    pub device_id: DeviceId,
    pub sealed: String,
    pub updated_at: i64,
    pub signature: Signature,
}

pub fn standby_delivery_purpose(authority: DeviceId, named: DeviceId) -> Framed {
    Framed::new(STANDBY_DELIVERY_PURPOSE, &[&id_bytes(authority.get()), &id_bytes(named.get())])
}

pub fn standby_delivery_signature(signer: DeviceId, named: DeviceId, updated_at: i64, sealed: &str) -> Framed {
    Framed::new(
        STANDBY_DELIVERY_SIGNATURE,
        &[&id_bytes(signer.get()), &id_bytes(named.get()), &updated_at.to_be_bytes(), sealed.as_bytes()],
    )
}

impl StandbyDeliveryFile {
    pub fn is_signed_by(&self, device: &DevicePublic) -> bool {
        let message = standby_delivery_signature(self.signer_device_id, self.device_id, self.updated_at, &self.sealed);
        device.ed25519_public.verify(&message, &self.signature).is_ok()
    }
}

/// Hosted reminder attempts, sealed under the tender's content key so `dedupe_key` metadata never
/// appears in plaintext on the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SealedAttemptsFile {
    pub signer_device_id: DeviceId,
    pub updated_at: i64,
    pub sealed: String,
    pub signature: Signature,
}

pub fn sealed_attempts_message(workpack_id: WorkpackId, signer: DeviceId, updated_at: i64, sealed: &str) -> Framed {
    Framed::new(
        SEALED_ATTEMPTS_DOMAIN,
        &[&workpack_id.to_bytes(), &id_bytes(signer.get()), &updated_at.to_be_bytes(), sealed.as_bytes()],
    )
}

impl SealedAttemptsFile {
    pub fn is_signed_by(&self, workpack_id: WorkpackId, device: &DevicePublic) -> bool {
        let message = sealed_attempts_message(workpack_id, self.signer_device_id, self.updated_at, &self.sealed);
        device.ed25519_public.verify(&message, &self.signature).is_ok()
    }
}

pub fn encode_sealed(bytes: &[u8]) -> String {
    b64::encode(bytes)
}

pub fn decode_sealed(sealed: &str) -> PortResult<Vec<u8>> {
    b64::decode(sealed).filter(|bytes| !bytes.is_empty()).ok_or(MALFORMED)
}

fn parse_bounded<T: serde::de::DeserializeOwned>(bytes: &[u8], limit: usize) -> PortResult<T> {
    if bytes.len() > limit {
        return Err(TOO_LARGE);
    }
    serde_json::from_slice(bytes).map_err(|_| MALFORMED)
}

fn matches_time(value: i64, expected: u64) -> bool {
    u64::try_from(value).ok() == Some(expected)
}

/// `sealed_for` is verified by the recipient PC rather than pinned on the server so Authority
/// replacement transitions do not fail with 400.
pub fn verify_offers(
    bytes: &[u8],
    workpack_id: WorkpackId,
    device_id: DeviceId,
    written_at: u64,
    members: &(impl DeviceDirectory + ?Sized),
) -> PortResult<OffersFile> {
    let file: OffersFile = parse_bounded(bytes, MAX_OFFERS_BYTES)?;
    if file.route.tender_id != workpack_id {
        return Err(WRONG_WORKPACK);
    }
    if file.route.signer_device_id != device_id || !matches_time(file.route.written_at.get(), written_at) {
        return Err(WRONG_SLOT);
    }
    let _ = decode_sealed(&file.sealed)?;
    let signer = members.device(device_id)?.ok_or(UNKNOWN_SIGNER)?;
    if !file.is_signed_by(&signer) {
        return Err(BAD_SIGNATURE);
    }
    Ok(file)
}

/// `sealed_for` is verified by the recipient PC rather than pinned on the server so Authority
/// replacement transitions do not fail with 400.
pub fn verify_alert_address(
    bytes: &[u8],
    device_id: DeviceId,
    saved_at: u64,
    members: &(impl DeviceDirectory + ?Sized),
) -> PortResult<AlertAddressFile> {
    let file: AlertAddressFile = parse_bounded(bytes, MAX_ALERT_ADDRESS_BYTES)?;
    if file.device_id != device_id || !matches_time(file.saved_at.get(), saved_at) {
        return Err(WRONG_SLOT);
    }
    let _ = decode_sealed(&file.sealed)?;
    let signer = members.device(device_id)?.ok_or(UNKNOWN_SIGNER)?;
    if !file.is_signed_by(&signer) {
        return Err(BAD_SIGNATURE);
    }
    Ok(file)
}

pub fn verify_standby_pc(bytes: &[u8], updated_at: u64, authority: &DevicePublic) -> PortResult<StandbyPcFile> {
    let file: StandbyPcFile = parse_bounded(bytes, MAX_STANDBY_PC_BYTES)?;
    if !matches_time(file.updated_at, updated_at) {
        return Err(WRONG_SLOT);
    }
    if file.signer_device_id != authority.device_id {
        return Err(UNKNOWN_SIGNER);
    }
    if !file.is_signed_by(authority) {
        return Err(BAD_SIGNATURE);
    }
    Ok(file)
}

pub fn verify_standby_delivery(
    bytes: &[u8],
    device_id: DeviceId,
    updated_at: u64,
    authority: &DevicePublic,
) -> PortResult<StandbyDeliveryFile> {
    let file: StandbyDeliveryFile = parse_bounded(bytes, MAX_STANDBY_DELIVERY_BYTES)?;
    if file.device_id != device_id || !matches_time(file.updated_at, updated_at) {
        return Err(WRONG_SLOT);
    }
    let _ = decode_sealed(&file.sealed)?;
    if file.signer_device_id != authority.device_id {
        return Err(UNKNOWN_SIGNER);
    }
    if !file.is_signed_by(authority) {
        return Err(BAD_SIGNATURE);
    }
    Ok(file)
}

pub fn verify_sealed_attempts(
    bytes: &[u8],
    workpack_id: WorkpackId,
    device_id: DeviceId,
    updated_at: u64,
    members: &(impl DeviceDirectory + ?Sized),
) -> PortResult<SealedAttemptsFile> {
    let file: SealedAttemptsFile = parse_bounded(bytes, MAX_REMINDER_ATTEMPTS_BYTES)?;
    if file.signer_device_id != device_id || !matches_time(file.updated_at, updated_at) {
        return Err(WRONG_SLOT);
    }
    let _ = decode_sealed(&file.sealed)?;
    let signer = members.device(device_id)?.ok_or(UNKNOWN_SIGNER)?;
    if !file.is_signed_by(workpack_id, &signer) {
        return Err(BAD_SIGNATURE);
    }
    Ok(file)
}

pub fn verify_decision_trail(
    bytes: &[u8],
    workpack_id: WorkpackId,
    device_id: DeviceId,
    written_at: u64,
    members: &(impl DeviceDirectory + ?Sized),
) -> PortResult<DecisionTrailFile> {
    let file: DecisionTrailFile = parse_bounded(bytes, MAX_DECISION_TRAIL_BYTES)?;
    if file.route.tender_id != workpack_id {
        return Err(WRONG_WORKPACK);
    }
    if file.route.signer_device_id != device_id || !matches_time(file.route.written_at.get(), written_at) {
        return Err(WRONG_SLOT);
    }
    let _ = decode_sealed(&file.sealed)?;
    let signer = members.device(device_id)?.ok_or(UNKNOWN_SIGNER)?;
    if !file.is_signed_by(&signer) {
        return Err(BAD_SIGNATURE);
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use kotev_testkit::fixtures::{id, ts, workpack};

    use super::*;
    use crate::device::DeviceIdentity;
    use crate::entropy::SeededEntropy;

    struct SingleMember(DevicePublic);

    impl DeviceDirectory for SingleMember {
        fn device(&self, device_id: DeviceId) -> PortResult<Option<DevicePublic>> {
            Ok((self.0.device_id == device_id).then_some(self.0))
        }
    }

    #[test]
    fn verify_decision_trail_checks_slot_signature_size_and_domain_separation() {
        let entropy = SeededEntropy::new(11);
        let authority = DeviceIdentity::generate(id(101), &entropy).unwrap();
        let successor = DeviceIdentity::generate(id(102), &entropy).unwrap();
        let outsider = DeviceIdentity::generate(id(103), &entropy).unwrap();
        let wp = workpack(1);
        let written_at = ts("2027-02-01T10:00:00Z");
        let written_u64 = u64::try_from(written_at.get()).unwrap();
        let route = SealedRoute {
            tender_id: wp,
            signer_device_id: authority.device_id(),
            sealed_for: successor.device_id(),
            written_at,
        };
        let sealed = encode_sealed(b"sealed-payload");
        let signature = authority.sign(&route.framed(DECISION_TRAIL_SIGNATURE, sealed.as_bytes()));
        let file = DecisionTrailFile { route, sealed: sealed.clone(), signature };
        let bytes = serde_json::to_vec(&file).unwrap();
        let members = SingleMember(authority.public().unwrap());

        assert_eq!(verify_decision_trail(&bytes, wp, authority.device_id(), written_u64, &members), Ok(file.clone()));
        assert_eq!(
            verify_decision_trail(&bytes, workpack(2), authority.device_id(), written_u64, &members),
            Err(WRONG_WORKPACK)
        );
        assert_eq!(verify_decision_trail(&bytes, wp, successor.device_id(), written_u64, &members), Err(WRONG_SLOT));
        assert_eq!(
            verify_decision_trail(&bytes, wp, authority.device_id(), written_u64 + 1, &members),
            Err(WRONG_SLOT)
        );
        let bad_b64 = serde_json::to_vec(&DecisionTrailFile { sealed: "!!!".to_owned(), ..file.clone() }).unwrap();
        assert_eq!(verify_decision_trail(&bad_b64, wp, authority.device_id(), written_u64, &members), Err(MALFORMED));
        let unknown = SingleMember(outsider.public().unwrap());
        assert_eq!(
            verify_decision_trail(&bytes, wp, authority.device_id(), written_u64, &unknown),
            Err(UNKNOWN_SIGNER)
        );
        let tampered =
            serde_json::to_vec(&DecisionTrailFile { sealed: encode_sealed(b"tampered-payload"), ..file }).unwrap();
        assert_eq!(
            verify_decision_trail(&tampered, wp, authority.device_id(), written_u64, &members),
            Err(BAD_SIGNATURE)
        );
        let huge = vec![b' '; MAX_DECISION_TRAIL_BYTES + 1];
        assert_eq!(verify_decision_trail(&huge, wp, authority.device_id(), written_u64, &members), Err(TOO_LARGE));
        let offers_sig = authority.sign(&route.framed(OFFERS_SIGNATURE, sealed.as_bytes()));
        let wrong_domain = serde_json::to_vec(&OffersFile { route, sealed, signature: offers_sig }).unwrap();
        assert_eq!(
            verify_decision_trail(&wrong_domain, wp, authority.device_id(), written_u64, &members),
            Err(BAD_SIGNATURE)
        );
    }
}
