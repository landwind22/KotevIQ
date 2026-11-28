//! The sync envelope: one signed, encrypted event as it is stored in a Work Pack.
//!
//! ```json
//! {
//!   "workpack_id": "83e3d577…c721",
//!   "key_epoch": 3,
//!   "device_id": "0193c4aa-1234-7f00-9abc-def012345678",
//!   "content_hash": "975b0725…e08c",
//!   "nonce": "base64(24 bytes)",
//!   "ciphertext": "base64(XChaCha20-Poly1305(payload))",
//!   "signature": "base64(Ed25519 over every field above)"
//! }
//! ```
//!
//! The event type and all content are inside the ciphertext, so a host learns only sizes and
//! identifiers. The event's name is not a field: it is the hash of the four fields above the
//! nonce ([`crate::names`]), and the object is stored under it. Four things hold the clear
//! fields in place:
//!
//! - the signature covers all six fields above it, as a [`Framed`] message and not as JSON;
//! - the four naming fields are also the AEAD associated data, so a ciphertext does not
//!   decrypt under any other Work Pack, epoch, device or payload hash;
//! - `content_hash` is the SHA-256 of the exact decrypted bytes, and those bytes are the
//!   payload's one JSON form, so a name stands for exactly one payload;
//! - an envelope has exactly one byte form. [`verify`] and [`open`] refuse any other spelling
//!   of the same JSON.
//!
//! One body is bound to its envelope as well. A `TenderCreated` opens only in the Work Pack
//! that is its own name under the all-zero Work Pack field, so a second, different creation
//! event cannot open in a Work Pack that exists. It opens a Work Pack of its own.
//!
//! A host that holds no content key checks an upload with [`verify`]. A PC reads an event
//! with [`open`], which runs the same checks first and then decrypts.

use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use kotev_domain::event::{EventBody, EventMeta, EventPayload, PAYLOAD_SCHEMA_VERSION, RecordedEvent};
use kotev_domain::ids::{ContentHash, DeviceId, EventId, WorkpackId};
use serde::{Deserialize, Serialize};

use crate::b64;
use crate::content_key::{ContentKey, ContentKeyId, NONCE_LEN, TAG_LEN};
use crate::device::{DeviceDirectory, DeviceIdentity};
use crate::entropy::Entropy;
use crate::framing::Framed;
use crate::names;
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
/// The envelope's fields do not hash to the name it is stored under.
pub const WRONG_NAME: PortError = PortError::new(PortErrorKind::Corrupt, "envelope under another event's name");
/// No device with this ID is registered. The roster may not have synced yet.
pub const UNKNOWN_DEVICE: PortError = PortError::new(PortErrorKind::Denied, "envelope device unknown");
/// The signature does not match the envelope's fields and the device's registered key.
pub const BAD_SIGNATURE: PortError = PortError::new(PortErrorKind::Corrupt, "envelope signature");
/// This PC holds no key for the envelope's epoch. The rotation event may not have synced yet,
/// this device may have been removed, or the tender was shredded.
pub const UNKNOWN_EPOCH: PortError = PortError::new(PortErrorKind::NotFound, "envelope key epoch unknown");
/// The ciphertext does not decrypt under the epoch's key and the envelope's clear fields.
pub const BAD_CIPHERTEXT: PortError = PortError::new(PortErrorKind::Corrupt, "envelope ciphertext");
/// The decrypted bytes are not the bytes `content_hash` names.
pub const CONTENT_HASH: PortError = PortError::new(PortErrorKind::Corrupt, "envelope content hash");
/// The payload was written with a schema version this build does not know. Update the app.
pub const UNKNOWN_SCHEMA: PortError = PortError::new(PortErrorKind::Invalid, "envelope schema version unknown");
/// The decrypted payload is not an event, or not in the one JSON form an event payload has.
pub const BAD_PAYLOAD: PortError = PortError::new(PortErrorKind::Corrupt, "envelope payload");
/// The signing device is not the device the event names as its author.
pub const WRONG_AUTHOR_DEVICE: PortError = PortError::new(PortErrorKind::Invalid, "envelope author device");
/// The content key is not the key of the event's Work Pack and epoch.
pub const WRONG_KEY: PortError = PortError::new(PortErrorKind::Invalid, "envelope content key");
/// The event creates a tender, and the Work Pack ID is not the event's own name under the
/// all-zero Work Pack field. A creation event opens only the Work Pack it names.
pub const NOT_ITS_WORK_PACK: PortError =
    PortError::new(PortErrorKind::Denied, "creation event in a work pack that is not its own name");

/// The envelope exactly as the specification writes it. The field order is the byte order.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    workpack_id: WorkpackId,
    key_epoch: u32,
    device_id: DeviceId,
    content_hash: ContentHash,
    nonce: String,
    ciphertext: String,
    signature: String,
}

impl Wire {
    fn meta(&self) -> EventMeta {
        EventMeta {
            event_id: names::event_id(self.workpack_id, self.key_epoch, self.device_id, self.content_hash),
            workpack_id: self.workpack_id,
            key_epoch: self.key_epoch,
            device_id: self.device_id,
        }
    }
}

/// Only the version field of a decrypted payload. Every other field is ignored.
#[derive(Deserialize)]
struct PayloadVersion {
    v: u16,
}

/// The four clear fields an event's name is made of, framed under `domain` and followed by
/// `rest`.
fn framed(domain: &'static str, meta: &EventMeta, content: ContentHash, rest: &[&[u8]]) -> Framed {
    let workpack = meta.workpack_id.to_bytes();
    let device = meta.device_id.get().get().into_bytes();
    let (epoch, content) = (meta.key_epoch.to_be_bytes(), content.to_bytes());
    let mut fields: Vec<&[u8]> = vec![&workpack, &epoch, &device, &content];
    fields.extend_from_slice(rest);
    Framed::new(domain, &fields)
}

fn associated_data(meta: &EventMeta, content: ContentHash) -> Framed {
    framed(AEAD_DOMAIN, meta, content, &[])
}

fn signed_message(meta: &EventMeta, content: ContentHash, nonce: &[u8; NONCE_LEN], ciphertext: &[u8]) -> Framed {
    framed(SIGNATURE_DOMAIN, meta, content, &[nonce, ciphertext])
}

/// Whether the event may stand under its envelope's clear fields: a creation event only in
/// the Work Pack that is its own name.
fn body_fits_envelope(meta: &EventMeta, content: ContentHash, payload: &EventPayload) -> bool {
    match &payload.body {
        EventBody::TenderCreated(_) => {
            meta.workpack_id == names::creation_workpack(meta.key_epoch, meta.device_id, content)
        }
        _ => true,
    }
}

fn schema_is_known(payload: &EventPayload) -> bool {
    payload.v == PAYLOAD_SCHEMA_VERSION && payload.v == payload.body.schema_version()
}

/// Encrypts and signs one event written on this PC.
///
/// The key must be the key of the event's Work Pack and epoch, `device` must be the device
/// the event names, and the event's ID must be the name its content hashes to. All three are
/// checked, so an event cannot leave under the wrong key or the wrong name.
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
    let payload = names::payload_bytes(&event.payload).ok_or(BAD_PAYLOAD)?;
    let content = names::content_hash(&payload);
    if names::event_id(meta.workpack_id, meta.key_epoch, meta.device_id, content) != meta.event_id {
        return Err(WRONG_NAME);
    }
    if !body_fits_envelope(&meta, content, &event.payload) {
        return Err(NOT_ITS_WORK_PACK);
    }
    let (nonce, ciphertext) = key.encrypt(&associated_data(&meta, content), &payload, entropy)?;
    let signature = device.sign(&signed_message(&meta, content, &nonce, &ciphertext));
    let wire = Wire {
        workpack_id: meta.workpack_id,
        key_epoch: meta.key_epoch,
        device_id: meta.device_id,
        content_hash: content,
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
    content: ContentHash,
    nonce: [u8; NONCE_LEN],
    ciphertext: Vec<u8>,
}

/// The checks [`verify`] and [`open`] share, in their fixed order: bound the size, parse,
/// require the one byte form, check the Work Pack and the name, find the device, verify the
/// signature.
fn signed<D>(bytes: &[u8], workpack_id: WorkpackId, event_id: EventId, devices: &D) -> PortResult<Signed>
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
    if meta.event_id != event_id {
        return Err(WRONG_NAME);
    }
    let author = devices.device(meta.device_id)?.ok_or(UNKNOWN_DEVICE)?;
    let message = signed_message(&meta, wire.content_hash, &nonce, &ciphertext);
    author.ed25519_public.verify(&message, &signature).map_err(|_| BAD_SIGNATURE)?;
    Ok(Signed { meta, content: wire.content_hash, nonce, ciphertext })
}

/// Checks an envelope stored under the name `event_id` without any content key, and returns
/// its clear fields.
///
/// A host that stores only ciphertext runs this before it accepts an upload. Success means
/// that a registered device signed exactly these bytes for this Work Pack, and that they hash
/// to the name they are stored under. It says nothing about what the ciphertext holds, or
/// whether it decrypts. The refusals are the same constants [`open`] gives for the same
/// bytes: [`TOO_LARGE`], [`MALFORMED`], [`NOT_CANONICAL`], [`WRONG_WORKPACK`], [`WRONG_NAME`],
/// [`UNKNOWN_DEVICE`] and [`BAD_SIGNATURE`].
pub fn verify<D>(bytes: &[u8], workpack_id: WorkpackId, event_id: EventId, devices: &D) -> PortResult<EventMeta>
where
    D: DeviceDirectory + ?Sized,
{
    signed(bytes, workpack_id, event_id, devices).map(|envelope| envelope.meta)
}

/// Checks and decrypts one envelope fetched from the Work Pack `workpack_id` under the name
/// `event_id`.
///
/// Everything [`verify`] checks comes first, so no key is touched for bytes a registered
/// device did not sign. Then the decrypted bytes must be the ones `content_hash` names and
/// the payload's one JSON form. Each failure has its own constant in this module.
/// [`UNKNOWN_DEVICE`] and [`UNKNOWN_EPOCH`] can clear up after more of the log has synced.
/// Every other refusal is final for these bytes. The last check is [`NOT_ITS_WORK_PACK`]: a
/// `TenderCreated` body opens only in the Work Pack it names.
///
/// The domain still checks that the payload's author key is bound to the signing device.
pub fn open<D, V>(
    bytes: &[u8],
    workpack_id: WorkpackId,
    event_id: EventId,
    devices: &D,
    vault: &V,
) -> PortResult<RecordedEvent>
where
    D: DeviceDirectory + ?Sized,
    V: KeyVault + ?Sized,
{
    let Signed { meta, content, nonce, ciphertext } = signed(bytes, workpack_id, event_id, devices)?;

    let key = vault.load(ContentKeyId { workpack_id, epoch: meta.key_epoch })?.ok_or(UNKNOWN_EPOCH)?;
    let plaintext = key.decrypt(&associated_data(&meta, content), &nonce, &ciphertext).ok_or(BAD_CIPHERTEXT)?;
    if names::content_hash(&plaintext) != content {
        return Err(CONTENT_HASH);
    }

    // The version is read on its own first: a newer build may have changed the body's shape,
    // and that must be reported as a version problem, not as corruption.
    let version: PayloadVersion = serde_json::from_slice(&plaintext).map_err(|_| BAD_PAYLOAD)?;
    if version.v != PAYLOAD_SCHEMA_VERSION {
        return Err(UNKNOWN_SCHEMA);
    }
    let payload: EventPayload = serde_json::from_slice(&plaintext).map_err(|_| BAD_PAYLOAD)?;
    // The stored event must name and re-seal to these very bytes.
    if names::payload_bytes(&payload).as_deref() != Some(&plaintext[..]) {
        return Err(BAD_PAYLOAD);
    }
    if !schema_is_known(&payload) {
        return Err(UNKNOWN_SCHEMA);
    }
    if !body_fits_envelope(&meta, content, &payload) {
        return Err(NOT_ITS_WORK_PACK);
    }
    Ok(RecordedEvent { meta, payload })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use kotev_app::ports::EventNames as _;
    use kotev_domain::event::{Draft, TenderSubmitted};
    use kotev_domain::ids::Salt;
    use kotev_testkit::World;
    use kotev_testkit::fixtures::{id, text};

    use super::*;
    use crate::device::DevicePublic;
    use crate::entropy::SeededEntropy;
    use crate::names::Sha256Names;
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
        let mut world = World::with_names(Arc::new(Sha256Names));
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

    fn draft_of(event: &RecordedEvent) -> Draft {
        Draft {
            workpack_id: event.meta.workpack_id,
            key_epoch: event.meta.key_epoch,
            device_id: event.meta.device_id,
            payload: event.payload.clone(),
        }
    }

    impl Scene {
        fn sealed(&self) -> Wire {
            serde_json::from_slice(&seal(&self.event, &self.key, &self.author, &self.entropy).unwrap()).unwrap()
        }

        /// Opens the envelope under the name its own fields hash to, as a PC does that finds
        /// it under that name.
        fn open(&self, wire: &Wire) -> PortResult<RecordedEvent> {
            self.open_as(wire, wire.meta().event_id)
        }

        fn open_as(&self, wire: &Wire, event_id: EventId) -> PortResult<RecordedEvent> {
            open(&serde_json::to_vec(wire).unwrap(), wire.workpack_id, event_id, &self.devices[..], &self.vault)
        }

        /// Signs the envelope's current fields again, as a registered device that wants to
        /// pass off an altered envelope as its own.
        fn resign(wire: &mut Wire, signer: &DeviceIdentity) {
            let nonce = b64::decode_array(&wire.nonce).unwrap();
            let ciphertext = b64::decode(&wire.ciphertext).unwrap();
            let signature = signer.sign(&signed_message(&wire.meta(), wire.content_hash, &nonce, &ciphertext));
            wire.signature = b64::encode(&signature.to_bytes());
        }

        /// An envelope a modified client makes: `plaintext` encrypted under the clear fields
        /// of `meta` and a content hash of its own choosing, and signed by a registered device,
        /// with none of the checks `seal` runs first.
        fn sealed_raw(
            &self,
            meta: &EventMeta,
            content: ContentHash,
            plaintext: &[u8],
            signer: &DeviceIdentity,
        ) -> Wire {
            let (nonce, ciphertext) =
                self.key.encrypt(&associated_data(meta, content), plaintext, &self.entropy).unwrap();
            let mut wire = Wire {
                workpack_id: meta.workpack_id,
                key_epoch: meta.key_epoch,
                device_id: meta.device_id,
                content_hash: content,
                nonce: b64::encode(&nonce),
                ciphertext: b64::encode(&ciphertext),
                signature: String::new(),
            };
            Self::resign(&mut wire, signer);
            wire
        }

        /// The same, with the true hash of the plaintext.
        fn sealed_unchecked(&self, event: &RecordedEvent, signer: &DeviceIdentity) -> Wire {
            let plaintext = serde_json::to_vec(&event.payload).unwrap();
            self.sealed_raw(&event.meta, names::content_hash(&plaintext), &plaintext, signer)
        }
    }

    #[test]
    fn f7_a_second_creation_event_cannot_be_sealed_or_opened_into_the_first_ones_work_pack() {
        let scene = scene();
        assert_eq!(scene.open(&scene.sealed()), Ok(scene.event.clone()), "the creator's own event opens");

        // The creator's own PC, and then another key holder's, sign a second, different
        // creation event in the Work Pack that exists: one that makes the signer the owner of
        // every section. Each is named correctly inside that Work Pack.
        for (signer, author_key) in [(&scene.author, id(2)), (&scene.other, id(1))] {
            let mut second = draft_of(&scene.event);
            second.device_id = signer.device_id();
            second.payload.author_key_id = author_key;
            second.payload.salt = Salt::from_bytes([9; 16]);
            if let EventBody::TenderCreated(created) = &mut second.payload.body {
                created.title = text("Hijacked");
                created.sections.iter_mut().for_each(|s| s.owner_key_id = author_key);
            }
            let hijack = Sha256Names.name(second.clone());
            assert_eq!(seal(&hijack, &scene.key, signer, &scene.entropy), Err(NOT_ITS_WORK_PACK));
            assert_eq!(scene.open(&scene.sealed_unchecked(&hijack, signer)), Err(NOT_ITS_WORK_PACK));

            // Named as a creation, it is the creation of another Work Pack.
            let own = Sha256Names.name_creation(second);
            assert_ne!(own.meta.workpack_id, scene.event.meta.workpack_id);
        }
        // Any other event from that PC opens as before.
        let mut other = draft_of(&scene.event);
        other.device_id = scene.other.device_id();
        other.payload.body = EventBody::TenderSubmitted(TenderSubmitted {});
        let other = Sha256Names.name(other);
        assert_eq!(scene.open(&scene.sealed_unchecked(&other, &scene.other)), Ok(other));
    }

    #[test]
    fn f3_open_refuses_a_validly_signed_body_under_a_name_it_does_not_hash_to() {
        let scene = scene();
        let name = scene.event.meta.event_id;
        // The author signs a second payload and stores it under the first one's name.
        let mut second = draft_of(&scene.event);
        second.payload.body = EventBody::TenderSubmitted(TenderSubmitted {});
        let second = Sha256Names.name(second);
        let wire = scene.sealed_unchecked(&second, &scene.author);
        assert_eq!(scene.open(&wire), Ok(second.clone()), "under its own name it is another event");
        assert_eq!(scene.open_as(&wire, name), Err(WRONG_NAME));
        let bytes = serde_json::to_vec(&wire).unwrap();
        assert_eq!(verify(&bytes, wire.workpack_id, name, &scene.devices[..]).map(|_| ()), Err(WRONG_NAME));

        // Or it keeps the first payload's hash in the clear, so the name matches, and
        // encrypts the second payload. The decrypted bytes are not the ones the name hashes.
        let first = names::content_hash(&serde_json::to_vec(&scene.event.payload).unwrap());
        let other_bytes = serde_json::to_vec(&second.payload).unwrap();
        let lie = scene.sealed_raw(&scene.event.meta, first, &other_bytes, &scene.author);
        assert_eq!(lie.meta().event_id, name);
        assert_eq!(scene.open_as(&lie, name), Err(CONTENT_HASH));
    }

    #[test]
    fn a_payload_in_another_spelling_is_refused_so_one_name_stands_for_one_payload() {
        let scene = scene();
        let canonical = serde_json::to_vec(&scene.event.payload).unwrap();
        let spaced = serde_json::to_vec_pretty(&scene.event.payload).unwrap();
        assert_ne!(canonical, spaced);
        let wire = scene.sealed_raw(&scene.event.meta, names::content_hash(&spaced), &spaced, &scene.author);
        assert_eq!(scene.open(&wire), Err(BAD_PAYLOAD));
    }

    #[test]
    fn seal_refuses_an_event_whose_id_is_not_its_name() {
        let scene = scene();
        let mut renamed = scene.event.clone();
        renamed.meta.event_id = EventId::from_bytes([5; 32]);
        assert_eq!(seal(&renamed, &scene.key, &scene.author, &scene.entropy), Err(WRONG_NAME));
        let mut edited = scene.event.clone();
        edited.payload.seq += 1;
        assert_eq!(seal(&edited, &scene.key, &scene.author, &scene.entropy), Err(WRONG_NAME));
    }

    /// A named change to one envelope field.
    type Alteration = (&'static str, fn(&mut Wire));

    fn flip_first_byte(base64_text: &str) -> String {
        let mut bytes = b64::decode(base64_text).unwrap();
        bytes[0] ^= 0x01;
        b64::encode(&bytes)
    }

    /// One change to each of the seven envelope fields, made without the signing key, and
    /// the refusal it gets under the name the envelope was stored under.
    fn every_field_altered() -> [(Alteration, PortError); 7] {
        [
            (("workpack_id", |w| w.workpack_id = WorkpackId::from_bytes([2; 32])), WRONG_WORKPACK),
            (("key_epoch", |w| w.key_epoch += 1), WRONG_NAME),
            (("device_id", |w| w.device_id = id(101)), WRONG_NAME),
            (("content_hash", |w| w.content_hash = ContentHash::from_bytes([3; 32])), WRONG_NAME),
            (("nonce", |w| w.nonce = flip_first_byte(&w.nonce)), BAD_SIGNATURE),
            (("ciphertext", |w| w.ciphertext = flip_first_byte(&w.ciphertext)), BAD_SIGNATURE),
            (("signature", |w| w.signature = flip_first_byte(&w.signature)), BAD_SIGNATURE),
        ]
    }

    #[test]
    fn altering_any_field_without_the_signing_key_is_refused() {
        let scene = scene();
        let name = scene.event.meta.event_id;
        for ((field, alter), refusal) in every_field_altered() {
            let mut wire = scene.sealed();
            alter(&mut wire);
            let opened = open(
                &serde_json::to_vec(&wire).unwrap(),
                scene.key.id().workpack_id,
                name,
                &scene.devices[..],
                &scene.vault,
            );
            assert_eq!(opened, Err(refusal), "{field}");
        }
    }

    #[test]
    fn altering_a_field_and_filing_it_under_the_name_it_now_hashes_to_is_a_bad_signature() {
        let scene = scene();
        for ((field, alter), _) in every_field_altered().into_iter().skip(1) {
            let mut wire = scene.sealed();
            alter(&mut wire);
            assert_eq!(scene.open(&wire), Err(BAD_SIGNATURE), "{field}");
        }
    }

    #[test]
    fn verify_refuses_every_altered_field_with_the_error_open_gives() {
        let scene = scene();
        let name = scene.event.meta.event_id;
        for ((field, alter), refusal) in every_field_altered() {
            let mut wire = scene.sealed();
            alter(&mut wire);
            let bytes = serde_json::to_vec(&wire).unwrap();
            let workpack = scene.key.id().workpack_id;
            let verified = verify(&bytes, workpack, name, &scene.devices[..]);
            assert_eq!(verified, Err(refusal), "{field}");
            assert_eq!(verified.err(), open(&bytes, workpack, name, &scene.devices[..], &scene.vault).err(), "{field}");
        }
    }

    #[test]
    fn verify_refuses_a_field_of_the_wrong_size_as_open_does() {
        let scene = scene();
        let mut wire = scene.sealed();
        wire.signature = b64::encode(&[0; 63]);
        let verified =
            verify(&serde_json::to_vec(&wire).unwrap(), wire.workpack_id, wire.meta().event_id, &scene.devices[..]);
        assert_eq!(verified, Err(MALFORMED));
        assert_eq!(verified.err(), scene.open(&wire).err());
    }

    #[test]
    fn a_ciphertext_does_not_decrypt_under_altered_clear_fields_even_when_signed_again() {
        let scene = scene();
        // Keys for the Work Pack and epoch the altered envelopes point at, so the refusal
        // below comes from the associated data and not from a missing key.
        let elsewhere = WorkpackId::from_bytes([2; 32]);
        for pointed_at in
            [ContentKeyId { workpack_id: elsewhere, epoch: 1 }, ContentKeyId { epoch: 2, ..scene.key.id() }]
        {
            scene.vault.store(&ContentKey::from_secret(pointed_at, scene.key.secret())).unwrap();
        }
        let alterations: [Alteration; 4] = [
            ("workpack_id", |w| w.workpack_id = WorkpackId::from_bytes([2; 32])),
            ("key_epoch", |w| w.key_epoch += 1),
            ("device_id", |w| w.device_id = id(101)),
            ("content_hash", |w| w.content_hash = ContentHash::from_bytes([3; 32])),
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
            let wire = scene.sealed_raw(&scene.event.meta, names::content_hash(&payload), &payload, &scene.author);
            assert_eq!(scene.open(&wire), Err(UNKNOWN_SCHEMA));
        }
    }

    #[test]
    fn a_payload_that_is_not_an_event_is_refused() {
        let scene = scene();
        for payload in
            [&b"not json"[..], br#"{"type":"TenderSubmitted","body":{}}"#, br#"{"v":1,"type":"Nope","body":{}}"#]
        {
            let wire = scene.sealed_raw(&scene.event.meta, names::content_hash(payload), payload, &scene.author);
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
