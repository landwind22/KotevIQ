//! Names made from content: an event, a Work Pack and a section version are each named by
//! a SHA-256 hash of what they are, so nobody chooses a name and one name can never carry two
//! contents. This departs from rule C-20 for names of content; devices, keys and
//! organisations keep `UUIDv7`.
//!
//! - `content_hash` is SHA-256 of the exact bytes of an event's payload, its one JSON form.
//!   The payload holds a random salt, so the public name cannot confirm a guess of a short
//!   payload.
//! - An event's name is SHA-256 over `Framed("KotevIQ/event-name/v1", [workpack_id,
//!   key_epoch, device_id, content_hash])`. The envelope carries every one of those in the
//!   clear, so a host checks a name with no key.
//! - A Work Pack's ID is the name of its creation event with the all-zero Work Pack field
//!   ([`WorkpackId::ZERO`]). It covers the creating device and the whole creation body.
//! - A section version is named by SHA-256 of its sealed bytes ([`version_id`]).
//!
//! [`crate::envelope`] checks every event name it seals or opens, and the [`EventNames`] port
//! gives the application layer the same rule through [`Sha256Names`].

use kotev_app::ports::EventNames;
use kotev_domain::event::{Draft, EventPayload};
use kotev_domain::ids::{ContentHash, DeviceId, EventId, VersionId, WorkpackId};

use crate::digest::sha256;
use crate::framing::Framed;

const EVENT_NAME_DOMAIN: &str = "KotevIQ/event-name/v1";

/// The bytes a payload is sealed as and named by.
pub(crate) fn payload_bytes(payload: &EventPayload) -> Option<Vec<u8>> {
    serde_json::to_vec(payload).ok()
}

pub fn content_hash(plaintext: &[u8]) -> ContentHash {
    ContentHash::from_bytes(sha256(plaintext))
}

/// The content hash of a payload as it is sealed.
pub fn payload_hash(payload: &EventPayload) -> Option<ContentHash> {
    payload_bytes(payload).map(|bytes| content_hash(&bytes))
}

/// The one name an event with these clear fields and this payload hash has.
pub fn event_id(workpack_id: WorkpackId, key_epoch: u32, device_id: DeviceId, content: ContentHash) -> EventId {
    let device = device_id.get().get().into_bytes();
    let framed = Framed::new(
        EVENT_NAME_DOMAIN,
        &[&workpack_id.to_bytes(), &key_epoch.to_be_bytes(), &device, &content.to_bytes()],
    );
    EventId::from_bytes(sha256(framed.as_bytes()))
}

/// The Work Pack that a creation event with these fields opens.
pub fn creation_workpack(key_epoch: u32, device_id: DeviceId, content: ContentHash) -> WorkpackId {
    WorkpackId::from_bytes(event_id(WorkpackId::ZERO, key_epoch, device_id, content).to_bytes())
}

/// The name of a sealed section object.
pub fn version_id(sealed: &[u8]) -> VersionId {
    VersionId::from_bytes(sha256(sealed))
}

/// The real implementation of the `EventNames` port.
#[derive(Debug, Clone, Copy, Default)]
pub struct Sha256Names;

impl EventNames for Sha256Names {
    fn event_id(&self, draft: &Draft) -> EventId {
        // A payload that does not encode cannot be sealed either, so this name never leaves the PC.
        let content = content_hash(&payload_bytes(&draft.payload).unwrap_or_default());
        event_id(draft.workpack_id, draft.key_epoch, draft.device_id, content)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use std::collections::BTreeSet;

    use kotev_domain::event::{EventBody, TenderSubmitted};
    use kotev_domain::ids::Salt;
    use kotev_domain::org::Role;
    use kotev_testkit::World;
    use kotev_testkit::fixtures::{id, ts};
    use proptest::prelude::*;

    use super::*;

    fn draft(salt: u8) -> Draft {
        Draft {
            workpack_id: WorkpackId::from_bytes([0x11; 32]),
            key_epoch: 1,
            device_id: id(102),
            payload: EventPayload {
                rules: 1,
                salt: Salt::from_bytes([salt; 16]),
                author_key_id: id(2),
                office: Role::BidManager,
                own_prev: None,
                after: BTreeSet::new(),
                written_at: ts("2027-01-10T09:00:00Z"),
                order: Vec::new(),
                key_commitment: None,
                body: EventBody::TenderSubmitted(TenderSubmitted {}),
            },
        }
    }

    /// The expected values were computed outside this code, with Python's `hashlib`, from
    /// the framing in this module's documentation.
    #[test]
    fn an_event_name_is_this_fixed_sha_256_on_every_pc() {
        let draft = draft(7);
        let plaintext = payload_bytes(&draft.payload).unwrap();
        assert_eq!(
            String::from_utf8(plaintext.clone()).unwrap(),
            concat!(
                r#"{"rules":1,"salt":"07070707070707070707070707070707","#,
                r#""author_key_id":"01a0c450-6c02-7002-8000-000000000002","office":"bid_manager","#,
                r#""own_prev":null,"after":[],"written_at":1799571600000,"order":[],"#,
                r#""type":"TenderSubmitted","body":{}}"#
            )
        );
        assert_eq!(
            content_hash(&plaintext).to_string(),
            "3a980f6aff420c4bceabb2e9217759dd05bd3c36a274d55951b01e731a0b5337"
        );
        assert_eq!(
            Sha256Names.event_id(&draft).to_string(),
            "d2a56349cf949b28060a1b47ed550170533e6b07e1f88618726b4e7e843cf8fc"
        );
        assert_eq!(
            Sha256Names.name_creation(draft).meta.workpack_id.to_string(),
            "14fe930ecce1ef25c56b413a9a5464b1acbc2c1127b4a1983b0a571f30ac0e03"
        );
    }

    #[test]
    fn a_name_reused_in_another_work_pack_is_another_name() {
        let here = draft(7);
        let elsewhere = Draft { workpack_id: WorkpackId::from_bytes([0x22; 32]), ..here.clone() };
        assert_ne!(Sha256Names.event_id(&here), Sha256Names.event_id(&elsewhere));
        let other_epoch = Draft { key_epoch: 2, ..here.clone() };
        assert_ne!(Sha256Names.event_id(&here), Sha256Names.event_id(&other_epoch));
        let other_device = Draft { device_id: id(103), ..here.clone() };
        assert_ne!(Sha256Names.event_id(&here), Sha256Names.event_id(&other_device));
    }

    #[test]
    fn the_scripted_world_named_for_real_runs_in_the_work_pack_its_creation_event_hashes_to() {
        let mut world = World::with_names(Arc::new(Sha256Names));
        world.create_tender();
        let creation = &world.events[0];
        let content = content_hash(&payload_bytes(&creation.payload).unwrap());
        assert_eq!(world.workpack_id, creation_workpack(1, creation.meta.device_id, content));
        assert_eq!(creation.meta.event_id, event_id(world.workpack_id, 1, creation.meta.device_id, content));
    }

    proptest! {
        #[test]
        fn two_different_payloads_never_share_a_name(
            a in any::<[u8; 16]>(),
            b in any::<[u8; 16]>(),
            at in 0i64..4_000_000_000_000,
        ) {
            let (mut first, mut second) = (draft(0), draft(0));
            first.payload.salt = Salt::from_bytes(a);
            second.payload.salt = Salt::from_bytes(b);
            second.payload.written_at = kotev_domain::time::UtcMillis::new(at).unwrap();
            prop_assume!(first.payload != second.payload);
            prop_assert_ne!(Sha256Names.event_id(&first), Sha256Names.event_id(&second));
        }

        #[test]
        fn two_different_sealed_objects_never_share_a_version_name(
            a in proptest::collection::vec(any::<u8>(), 0..64),
            b in proptest::collection::vec(any::<u8>(), 0..64),
        ) {
            prop_assume!(a != b);
            prop_assert_ne!(version_id(&a), version_id(&b));
        }
    }
}
