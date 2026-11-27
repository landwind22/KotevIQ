//! The sync envelope: one signed, encrypted event as it is stored in a Work Pack.
//!
//! ```json
//! {
//!   "event_id": "0193c5e2-7b1a-7c3e-9a1f-4b2d6e8f0a11",
//!   "workpack_id": "0193c5e2-6f00-7aa0-8b3c-1d2e3f405162",
//!   "key_epoch": 3,
//!   "device_id": "0193c4aa-1234-7f00-9abc-def012345678",
//!   "seq": 42,
//!   "hlc": "1795262190981:0003",
//!   "nonce": "base64(24 bytes)",
//!   "ciphertext": "base64(XChaCha20-Poly1305(payload))",
//!   "signature": "base64(Ed25519 over every field above)"
//! }
//! ```
//!
//! The event type and all content are inside the ciphertext, so a host learns only sizes,
//! times and identifiers. Three things hold the clear fields in place:
//!
//! - the signature covers all eight fields above it, as a [`Framed`] message and not as JSON;
//! - the six identifying fields are also the AEAD associated data, so a ciphertext does not
//!   decrypt under any other event ID, Work Pack, epoch, device, sequence number or clock value;
//! - an envelope has exactly one byte form. [`verify`] and [`open`] refuse any other spelling
//!   of the same JSON.
//!
//! One body is bound to its envelope as well. A `TenderCreated` opens only when the Work Pack
//! ID is the one its signing device derives from the body's nonce ([`crate::creation`]), so
//! no second key holder can write a creation event for a Work Pack that exists.
//!
//! A host that holds no content key checks an upload with [`verify`]. A PC reads an event
//! with [`open`], which runs the same checks first and then decrypts.

use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use kotev_domain::event::{EventBody, EventMeta, EventPayload, PAYLOAD_SCHEMA_VERSION, RecordedEvent};
use kotev_domain::hlc::Hlc;
use kotev_domain::ids::{DeviceId, EventId, WorkpackId};
use serde::{Deserialize, Serialize};

use crate::b64;
use crate::content_key::{ContentKey, ContentKeyId, NONCE_LEN, TAG_LEN};
use crate::creation;
use crate::device::{DeviceDirectory, DeviceIdentity};
use crate::entropy::Entropy;
use crate::framing::Framed;
use crate::signature::Signature;
use crate::vault::KeyVault;

/// The largest envelope this build writes or reads.
pub const MAX_ENVELOPE_BYTES: usize = 8 * 1024 * 1024;

const SIGNATURE_DOMAIN: &str = "KotevIQ/sync-envelope/signature/v1";
const AEAD_DOMAIN: &str = "KotevIQ/sync-envelope/aead/v1";

/// The envelope is larger than [`MAX_ENVELOPE_BYTES`]. Nothing was parsed.
pub const TOO_LARGE: PortError = PortError::new(PortErrorKind::Invalid, "envelope too large");
/// The bytes are not an envelope: wrong JSON, an unknown field, or a field of the wrong shape.
pub const MALFORMED: PortError = PortError::new(PortErrorKind::Corrupt, "envelope malformed");
/// The bytes parse as an envelope but are not the one byte form an envelope has.
pub const NOT_CANONICAL: PortError = PortError::new(PortErrorKind::Corrupt, "envelope not canonical");
/// The envelope names a Work Pack other than the one it was fetched from.
pub const WRONG_WORKPACK: PortError = PortError::new(PortErrorKind::Invalid, "envelope from another work pack");
/// No device with this ID is registered. The roster may not have synced yet.
pub const UNKNOWN_DEVICE: PortError = PortError::new(PortErrorKind::Denied, "envelope device unknown");
/// The signature does not match the envelope's fields and the device's registered key.
pub const BAD_SIGNATURE: PortError = PortError::new(PortErrorKind::Corrupt, "envelope signature");
/// This PC holds no key for the envelope's epoch. The rotation event may not have synced yet,
/// this device may have been removed, or the tender was shredded.
pub const UNKNOWN_EPOCH: PortError = PortError::new(PortErrorKind::NotFound, "envelope key epoch unknown");
/// The ciphertext does not decrypt under the epoch's key and the envelope's clear fields.
pub const BAD_CIPHERTEXT: PortError = PortError::new(PortErrorKind::Corrupt, "envelope ciphertext");
/// The payload was written with a schema version this build does not know. Update the app.
pub const UNKNOWN_SCHEMA: PortError = PortError::new(PortErrorKind::Invalid, "envelope schema version unknown");
/// The decrypted payload is not an event.
pub const BAD_PAYLOAD: PortError = PortError::new(PortErrorKind::Corrupt, "envelope payload");
/// The signing device is not the device the event names as its author.
pub const WRONG_AUTHOR_DEVICE: PortError = PortError::new(PortErrorKind::Invalid, "envelope author device");
/// The content key is not the key of the event's Work Pack and epoch.
pub const WRONG_KEY: PortError = PortError::new(PortErrorKind::Invalid, "envelope content key");
/// The event creates a tender, and the Work Pack ID is not the one its signing device derives
/// from the event's nonce. Only the PC that opened a Work Pack writes its creation event.
pub const NOT_THE_CREATOR: PortError =
    PortError::new(PortErrorKind::Denied, "creation event from a device that did not open the work pack");

/// The envelope exactly as the specification writes it. The field order is the byte order.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    event_id: EventId,
    workpack_id: WorkpackId,
    key_epoch: u32,
    device_id: DeviceId,
    seq: u64,
    hlc: Hlc,
    nonce: String,
    ciphertext: String,
    signature: String,
}

impl Wire {
    const fn meta(&self) -> EventMeta {
        EventMeta {
            event_id: self.event_id,
            workpack_id: self.workpack_id,
            key_epoch: self.key_epoch,
            device_id: self.device_id,
            seq: self.seq,
            hlc: self.hlc,
        }
    }
}

/// Only the version field of a decrypted payload. Every other field is ignored.
#[derive(Deserialize)]
struct PayloadVersion {
    v: u16,
}

/// The six clear fields that say which event this is, framed under `domain` and followed by
/// `rest`. The clock goes in by its text form, which is the only form the domain gives it.
fn framed(domain: &'static str, meta: &EventMeta, rest: &[&[u8]]) -> Framed {
    let event = meta.event_id.get().get().into_bytes();
    let workpack = meta.workpack_id.get().get().into_bytes();
    let device = meta.device_id.get().get().into_bytes();
    let (epoch, seq, hlc) = (meta.key_epoch.to_be_bytes(), meta.seq.to_be_bytes(), meta.hlc.to_string());
    let mut fields: Vec<&[u8]> = vec![&event, &workpack, &epoch, &device, &seq, hlc.as_bytes()];
    fields.extend_from_slice(rest);
    Framed::new(domain, &fields)
}

fn associated_data(meta: &EventMeta) -> Framed {
    framed(AEAD_DOMAIN, meta, &[])
}

fn signed_message(meta: &EventMeta, nonce: &[u8; NONCE_LEN], ciphertext: &[u8]) -> Framed {
    framed(SIGNATURE_DOMAIN, meta, &[nonce, ciphertext])
}

/// Whether the event may stand under its envelope's clear fields: a creation event only in
/// the Work Pack its signing device opened.
fn body_fits_envelope(meta: &EventMeta, payload: &EventPayload) -> bool {
    match &payload.body {
        EventBody::TenderCreated(created) => creation::created_by(meta.workpack_id, meta.device_id, &created.nonce),
        _ => true,
    }
}

fn schema_is_known(payload: &EventPayload) -> bool {
    payload.v == PAYLOAD_SCHEMA_VERSION && payload.v == payload.body.schema_version()
}

/// Encrypts and signs one event written on this PC.
///
/// The key must be the key of the event's Work Pack and epoch, and `device` must be the
/// device the event names. Both are checked, so an event cannot leave under the wrong key
/// or the wrong name.
pub fn seal(
    event: &RecordedEvent,
    key: &ContentKey,
    device: &DeviceIdentity,
    entropy: &dyn Entropy,
) -> PortResult<Vec<u8>> {
    let meta = event.meta;
    if meta.device_id != device.device_id() {
        return Err(WRONG_AUTHOR_DEVICE);
    }
    if key.id() != (ContentKeyId { workpack_id: meta.workpack_id, epoch: meta.key_epoch }) {
        return Err(WRONG_KEY);
    }
    // A PC must not write what its peers on the same build would refuse to read.
    if !schema_is_known(&event.payload) {
        return Err(UNKNOWN_SCHEMA);
    }
    if !body_fits_envelope(&meta, &event.payload) {
        return Err(NOT_THE_CREATOR);
    }
    let payload = serde_json::to_vec(&event.payload).map_err(|_| BAD_PAYLOAD)?;
    let (nonce, ciphertext) = key.encrypt(&associated_data(&meta), &payload, entropy)?;
    let signature = device.sign(&signed_message(&meta, &nonce, &ciphertext));
    let wire = Wire {
        event_id: meta.event_id,
        workpack_id: meta.workpack_id,
        key_epoch: meta.key_epoch,
        device_id: meta.device_id,
        seq: meta.seq,
        hlc: meta.hlc,
        nonce: b64::encode(&nonce),
        ciphertext: b64::encode(&ciphertext),
        signature: b64::encode(&signature.to_bytes()),
    };
    let bytes = serde_json::to_vec(&wire).map_err(|_| MALFORMED)?;
    if bytes.len() > MAX_ENVELOPE_BYTES {
        return Err(TOO_LARGE);
    }
    Ok(bytes)
}

/// An envelope that has passed every check that needs no content key.
struct Signed {
    meta: EventMeta,
    nonce: [u8; NONCE_LEN],
    ciphertext: Vec<u8>,
}

/// The checks [`verify`] and [`open`] share, in their fixed order: bound the size, parse,
/// require the one byte form, check the Work Pack, find the device, verify the signature.
fn signed<D>(bytes: &[u8], workpack_id: WorkpackId, devices: &D) -> PortResult<Signed>
where
    D: DeviceDirectory + ?Sized,
{
    if bytes.len() > MAX_ENVELOPE_BYTES {
        return Err(TOO_LARGE);
    }
    let wire: Wire = serde_json::from_slice(bytes).map_err(|_| MALFORMED)?;
    if serde_json::to_vec(&wire).ok().as_deref() != Some(bytes) {
        return Err(NOT_CANONICAL);
    }
    let meta = wire.meta();
    let nonce: [u8; NONCE_LEN] = b64::decode_array(&wire.nonce).ok_or(MALFORMED)?;
    let signature = b64::decode_array(&wire.signature).map(Signature::from_bytes).ok_or(MALFORMED)?;
    let ciphertext = b64::decode(&wire.ciphertext).filter(|c| c.len() >= TAG_LEN).ok_or(MALFORMED)?;

    if meta.workpack_id != workpack_id {
        return Err(WRONG_WORKPACK);
    }
    let author = devices.device(meta.device_id)?.ok_or(UNKNOWN_DEVICE)?;
    author.ed25519_public.verify(&signed_message(&meta, &nonce, &ciphertext), &signature).map_err(|_| BAD_SIGNATURE)?;
    Ok(Signed { meta, nonce, ciphertext })
}

/// Checks an envelope without any content key and returns its clear fields.
///
/// A host that stores only ciphertext runs this before it accepts an upload. Success means
/// that a registered device signed exactly these bytes for this Work Pack. It says nothing
/// about what the ciphertext holds, or whether it decrypts. The refusals are the same
/// constants [`open`] gives for the same bytes: [`TOO_LARGE`], [`MALFORMED`],
/// [`NOT_CANONICAL`], [`WRONG_WORKPACK`], [`UNKNOWN_DEVICE`] and [`BAD_SIGNATURE`].
pub fn verify<D>(bytes: &[u8], workpack_id: WorkpackId, devices: &D) -> PortResult<EventMeta>
where
    D: DeviceDirectory + ?Sized,
{
    signed(bytes, workpack_id, devices).map(|envelope| envelope.meta)
}

/// Checks and decrypts one envelope fetched from the Work Pack `workpack_id`.
///
/// Everything [`verify`] checks comes first, so no key is touched for bytes a registered
/// device did not sign. Each failure has its own constant in this module.
/// [`UNKNOWN_DEVICE`] and [`UNKNOWN_EPOCH`] can clear up after more of the log has synced.
/// Every other refusal is final for these bytes. The last check is [`NOT_THE_CREATOR`]: a
/// `TenderCreated` body opens only in the Work Pack its signing device opened.
///
/// The caller still checks that `meta.event_id` matches the object's name, and the domain
/// checks that the payload's author key is bound to the signing device.
pub fn open<D, V>(bytes: &[u8], workpack_id: WorkpackId, devices: &D, vault: &V) -> PortResult<RecordedEvent>
where
    D: DeviceDirectory + ?Sized,
    V: KeyVault + ?Sized,
{
    let Signed { meta, nonce, ciphertext } = signed(bytes, workpack_id, devices)?;

    let key = vault.load(ContentKeyId { workpack_id, epoch: meta.key_epoch })?.ok_or(UNKNOWN_EPOCH)?;
    let payload = key.decrypt(&associated_data(&meta), &nonce, &ciphertext).ok_or(BAD_CIPHERTEXT)?;

    // The version is read on its own first: a newer build may have changed the body's shape,
    // and that must be reported as a version problem, not as corruption.
    let version: PayloadVersion = serde_json::from_slice(&payload).map_err(|_| BAD_PAYLOAD)?;
    if version.v != PAYLOAD_SCHEMA_VERSION {
        return Err(UNKNOWN_SCHEMA);
    }
    let payload: EventPayload = serde_json::from_slice(&payload).map_err(|_| BAD_PAYLOAD)?;
    if !schema_is_known(&payload) {
        return Err(UNKNOWN_SCHEMA);
    }
    if !body_fits_envelope(&meta, &payload) {
        return Err(NOT_THE_CREATOR);
    }
    Ok(RecordedEvent { meta, payload })
}

#[cfg(test)]
mod tests {
    use kotev_testkit::World;
    use kotev_testkit::fixtures::id;

    use super::*;
    use crate::device::DevicePublic;
    use crate::entropy::SeededEntropy;
    use crate::vault::MemoryKeyVault;

    /// One tender with a key, the Bid Manager's PC as author, and a second registered PC.
    struct Scene {
        entropy: SeededEntropy,
        author: DeviceIdentity,
        other: DeviceIdentity,
        devices: Vec<DevicePublic>,
        key: ContentKey,
        vault: MemoryKeyVault,
        event: RecordedEvent,
    }

    fn scene() -> Scene {
        let mut world = World::new();
        world.create_tender();
        let event = world.events[0].clone();
        let entropy = SeededEntropy::new(40);
        let author = DeviceIdentity::generate(event.meta.device_id, &entropy).unwrap();
        let other = DeviceIdentity::generate(world.device(world.authority), &entropy).unwrap();
        let key = ContentKey::first(world.workpack_id, &entropy).unwrap();
        let vault = MemoryKeyVault::new();
        vault.store(&key).unwrap();
        let devices = vec![author.public().unwrap(), other.public().unwrap()];
        Scene { entropy, author, other, devices, key, vault, event }
    }

    impl Scene {
        fn sealed(&self) -> Wire {
            serde_json::from_slice(&seal(&self.event, &self.key, &self.author, &self.entropy).unwrap()).unwrap()
        }

        fn open(&self, wire: &Wire) -> PortResult<RecordedEvent> {
            open(&serde_json::to_vec(wire).unwrap(), wire.workpack_id, &self.devices[..], &self.vault)
        }

        /// Signs the envelope's current fields again, as a registered device that wants to
        /// pass off an altered envelope as its own.
        fn resign(wire: &mut Wire, signer: &DeviceIdentity) {
            let nonce = b64::decode_array(&wire.nonce).unwrap();
            let ciphertext = b64::decode(&wire.ciphertext).unwrap();
            let signature = signer.sign(&signed_message(&wire.meta(), &nonce, &ciphertext));
            wire.signature = b64::encode(&signature.to_bytes());
        }
    }

    impl Scene {
        /// An envelope a modified client makes: correctly encrypted and signed by a registered
        /// device, with none of the checks `seal` runs first.
        fn sealed_unchecked(&self, event: &RecordedEvent, signer: &DeviceIdentity) -> Wire {
            let payload = serde_json::to_vec(&event.payload).unwrap();
            let (nonce, ciphertext) = self.key.encrypt(&associated_data(&event.meta), &payload, &self.entropy).unwrap();
            let mut wire = Wire {
                event_id: event.meta.event_id,
                workpack_id: event.meta.workpack_id,
                key_epoch: event.meta.key_epoch,
                device_id: event.meta.device_id,
                seq: event.meta.seq,
                hlc: event.meta.hlc,
                nonce: b64::encode(&nonce),
                ciphertext: b64::encode(&ciphertext),
                signature: String::new(),
            };
            Self::resign(&mut wire, signer);
            wire
        }
    }

    #[test]
    fn c_a_second_key_holder_cannot_write_a_creation_event_for_a_work_pack_that_exists() {
        use kotev_domain::ids::CreationNonce;

        let scene = scene();
        assert_eq!(scene.open(&scene.sealed()), Ok(scene.event.clone()), "the creator's own event opens");

        // The Authority's PC holds the tender key like every member. It signs a creation event
        // of its own for the Bid Manager's Work Pack and dates it before the real one.
        let mut forged = scene.event.clone();
        forged.meta.event_id = id(9_001);
        forged.meta.device_id = scene.other.device_id();
        forged.payload.author_key_id = id(1);
        for clock in [Hlc::new(1, 0), scene.event.meta.hlc, Hlc::new(u64::MAX, 0)] {
            forged.meta.hlc = clock;
            assert_eq!(seal(&forged, &scene.key, &scene.other, &scene.entropy), Err(NOT_THE_CREATOR), "at {clock}");
            let wire = scene.sealed_unchecked(&forged, &scene.other);
            assert_eq!(scene.open(&wire), Err(NOT_THE_CREATOR), "at {clock}");
        }
        // A nonce of its own choosing does not make the Work Pack ID its own either.
        if let EventBody::TenderCreated(created) = &mut forged.payload.body {
            created.nonce = CreationNonce::from_bytes([9; 16]);
        }
        assert_eq!(scene.open(&scene.sealed_unchecked(&forged, &scene.other)), Err(NOT_THE_CREATOR));
        // Any other event from that PC opens as before.
        forged.payload.body = EventBody::TenderSubmitted(kotev_domain::event::TenderSubmitted {});
        assert_eq!(scene.open(&scene.sealed_unchecked(&forged, &scene.other)), Ok(forged));
    }

    /// A named change to one envelope field.
    type Alteration = (&'static str, fn(&mut Wire));

    fn flip_first_byte(base64_text: &str) -> String {
        let mut bytes = b64::decode(base64_text).unwrap();
        bytes[0] ^= 0x01;
        b64::encode(&bytes)
    }

    /// One change to each of the nine envelope fields, made without the signing key.
    fn every_field_altered() -> [Alteration; 9] {
        [
            ("event_id", |w| w.event_id = id(9_001)),
            ("workpack_id", |w| w.workpack_id = id(9_002)),
            ("key_epoch", |w| w.key_epoch += 1),
            ("device_id", |w| w.device_id = id(101)),
            ("seq", |w| w.seq += 1),
            ("hlc", |w| w.hlc = Hlc::new(1, 0)),
            ("nonce", |w| w.nonce = flip_first_byte(&w.nonce)),
            ("ciphertext", |w| w.ciphertext = flip_first_byte(&w.ciphertext)),
            ("signature", |w| w.signature = flip_first_byte(&w.signature)),
        ]
    }

    #[test]
    fn altering_any_field_without_the_signing_key_is_refused_as_a_bad_signature() {
        let scene = scene();
        for (field, alter) in every_field_altered() {
            let mut wire = scene.sealed();
            alter(&mut wire);
            assert_eq!(scene.open(&wire), Err(BAD_SIGNATURE), "{field}");
        }
    }

    #[test]
    fn verify_refuses_every_altered_field_with_the_error_open_gives() {
        let scene = scene();
        for (field, alter) in every_field_altered() {
            let mut wire = scene.sealed();
            alter(&mut wire);
            let verified = verify(&serde_json::to_vec(&wire).unwrap(), wire.workpack_id, &scene.devices[..]);
            assert_eq!(verified, Err(BAD_SIGNATURE), "{field}");
            assert_eq!(verified.err(), scene.open(&wire).err(), "{field}");
        }
    }

    #[test]
    fn verify_refuses_a_field_of_the_wrong_size_as_open_does() {
        let scene = scene();
        let mut wire = scene.sealed();
        wire.signature = b64::encode(&[0; 63]);
        let verified = verify(&serde_json::to_vec(&wire).unwrap(), wire.workpack_id, &scene.devices[..]);
        assert_eq!(verified, Err(MALFORMED));
        assert_eq!(verified.err(), scene.open(&wire).err());
    }

    #[test]
    fn a_ciphertext_does_not_decrypt_under_altered_clear_fields_even_when_signed_again() {
        let scene = scene();
        // Keys for the Work Pack and epoch the altered envelopes point at, so the refusal
        // below comes from the associated data and not from a missing key.
        for pointed_at in
            [ContentKeyId { workpack_id: id(9_002), epoch: 1 }, ContentKeyId { epoch: 2, ..scene.key.id() }]
        {
            scene.vault.store(&ContentKey::from_secret(pointed_at, scene.key.secret())).unwrap();
        }
        let alterations: [Alteration; 6] = [
            ("event_id", |w| w.event_id = id(9_001)),
            ("workpack_id", |w| w.workpack_id = id(9_002)),
            ("key_epoch", |w| w.key_epoch += 1),
            ("device_id", |w| w.device_id = id(101)),
            ("seq", |w| w.seq += 1),
            ("hlc", |w| w.hlc = Hlc::new(1, 0)),
        ];
        for (field, alter) in alterations {
            let mut wire = scene.sealed();
            alter(&mut wire);
            let signer = if field == "device_id" { &scene.other } else { &scene.author };
            Scene::resign(&mut wire, signer);
            assert_eq!(scene.open(&wire), Err(BAD_CIPHERTEXT), "{field}");
        }
    }

    #[test]
    fn a_payload_with_an_unknown_schema_version_is_refused_by_name() {
        let scene = scene();
        let mut future = scene.event.clone();
        future.payload.v = PAYLOAD_SCHEMA_VERSION + 1;
        assert_eq!(seal(&future, &scene.key, &scene.author, &scene.entropy), Err(UNKNOWN_SCHEMA));

        // A newer build wrote this one: same envelope, a payload this build cannot know.
        for payload in [
            serde_json::to_vec(&future.payload).unwrap(),
            br#"{"v":2,"type":"SomethingNew","body":{"field":true}}"#.to_vec(),
        ] {
            let mut wire = scene.sealed();
            let (nonce, ciphertext) =
                scene.key.encrypt(&associated_data(&wire.meta()), &payload, &scene.entropy).unwrap();
            wire.nonce = b64::encode(&nonce);
            wire.ciphertext = b64::encode(&ciphertext);
            Scene::resign(&mut wire, &scene.author);
            assert_eq!(scene.open(&wire), Err(UNKNOWN_SCHEMA));
        }
    }

    #[test]
    fn a_payload_that_is_not_an_event_is_refused() {
        let scene = scene();
        for payload in
            [&b"not json"[..], br#"{"type":"TenderSubmitted","body":{}}"#, br#"{"v":1,"type":"Nope","body":{}}"#]
        {
            let mut wire = scene.sealed();
            let (nonce, ciphertext) =
                scene.key.encrypt(&associated_data(&wire.meta()), payload, &scene.entropy).unwrap();
            wire.nonce = b64::encode(&nonce);
            wire.ciphertext = b64::encode(&ciphertext);
            Scene::resign(&mut wire, &scene.author);
            assert_eq!(scene.open(&wire), Err(BAD_PAYLOAD));
        }
    }

    #[test]
    fn a_field_of_the_wrong_size_is_malformed() {
        let scene = scene();
        let alterations: [Alteration; 5] = [
            ("short nonce", |w| w.nonce = b64::encode(&[0; 23])),
            ("long nonce", |w| w.nonce = b64::encode(&[0; 25])),
            ("short signature", |w| w.signature = b64::encode(&[0; 63])),
            ("ciphertext shorter than its tag", |w| w.ciphertext = b64::encode(&[0; 15])),
            ("ciphertext that is not base64", |w| w.ciphertext = "****".to_owned()),
        ];
        for (case, alter) in alterations {
            let mut wire = scene.sealed();
            alter(&mut wire);
            assert_eq!(scene.open(&wire), Err(MALFORMED), "{case}");
        }
    }
}
