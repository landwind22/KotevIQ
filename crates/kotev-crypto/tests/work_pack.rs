#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! A Work Pack as another crate sees it: sealing and opening events and section files,
//! rotating the tender key, and destroying a tender. Only the public interface is used.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use kotev_app::ports::{Digest as _, ObjectName, PortResult};
use kotev_crypto::directory::{self, DeviceStatus, Directory, DirectoryEntry, VerifiedDirectory};
use kotev_crypto::entropy::SeededEntropy;
use kotev_crypto::envelope::{self, MAX_ENVELOPE_BYTES};
use kotev_crypto::grant::{self, Grant};
use kotev_crypto::names;
use kotev_crypto::object::{self, MAX_OBJECT_BYTES, open_object, seal_object};
use kotev_crypto::recovery::RecoveryKey;
use kotev_crypto::rotation::rotate;
use kotev_crypto::{ContentKey, ContentKeyId, DeviceIdentity, KeyVault, MemoryKeyVault, Sha256Digest, Sha256Names};
use kotev_domain::event::{EventBody, RecordedEvent};
use kotev_domain::ids::{DeviceId, EventId, KeyId, VersionId, WorkpackId};
use kotev_domain::org::Role;
use kotev_domain::tender::DocKind;
use kotev_testkit::fixtures::id;
use kotev_testkit::{ReqSpec, World};
use proptest::prelude::*;

/// One organisation: four PCs with their own keys and vaults, and one tender in epoch 1.
struct Org {
    world: World,
    entropy: SeededEntropy,
    pcs: BTreeMap<DeviceId, (DeviceIdentity, MemoryKeyVault)>,
    directory: Vec<DirectoryEntry>,
}

impl Org {
    fn new() -> Self {
        let mut world = World::with_names(Arc::new(Sha256Names));
        world.create_tender();
        let entropy = SeededEntropy::new(7);
        let first_key = ContentKey::first(world.workpack_id, &entropy).unwrap();
        let keys = [world.authority, world.bid_manager, world.hse_lead, world.finance_lead];
        let pcs: BTreeMap<_, _> = keys
            .into_iter()
            .map(|key| {
                let identity = DeviceIdentity::generate(world.device(key), &entropy).unwrap();
                let vault = MemoryKeyVault::new();
                vault.store(&first_key).unwrap();
                (identity.device_id(), (identity, vault))
            })
            .collect();
        let directory = keys
            .into_iter()
            .map(|key| DirectoryEntry {
                device: pcs[&world.device(key)].0.public().unwrap(),
                key_id: key,
                role: world.actor(key).role,
                status: DeviceStatus::Active,
            })
            .collect();
        Self { world, entropy, pcs, directory }
    }

    fn pc(&self, key: KeyId) -> &(DeviceIdentity, MemoryKeyVault) {
        &self.pcs[&self.world.device(key)]
    }

    /// Seals an event on its author's PC, with the key that PC holds for the event's epoch.
    fn seal(&self, event: &RecordedEvent) -> Vec<u8> {
        let (identity, vault) = &self.pcs[&event.meta.device_id];
        let key = vault
            .load(ContentKeyId { workpack_id: event.meta.workpack_id, epoch: event.meta.key_epoch })
            .unwrap()
            .expect("the author holds the key of the epoch it writes in");
        envelope::seal(event, &key, identity, &self.entropy).unwrap()
    }

    /// Opens an envelope found under the name `event_id` on the PC of `reader`.
    fn open_as(&self, reader: KeyId, event_id: EventId, bytes: &[u8]) -> PortResult<RecordedEvent> {
        envelope::open(bytes, self.world.workpack_id, event_id, &self.directory[..], &self.pc(reader).1)
    }

    /// The name of the tender's first event, under which its envelope is stored.
    fn first(&self) -> EventId {
        self.world.events[0].meta.event_id
    }

    fn first_sealed(&self) -> Vec<u8> {
        self.seal(&self.world.events[0])
    }

    /// The tender key of `epoch`, as the Authority's PC holds it.
    fn key(&self, epoch: u32) -> ContentKey {
        let id = ContentKeyId { workpack_id: self.world.workpack_id, epoch };
        self.pc(self.world.authority).1.load(id).unwrap().expect("the Authority holds every epoch")
    }
}

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

#[test]
fn the_envelope_is_the_json_the_specification_shows() {
    let org = Org::new();
    let event = &org.world.events[0];
    let sealed = org.first_sealed();
    let json: serde_json::Value = serde_json::from_slice(&sealed).unwrap();

    let fields = ["workpack_id", "key_epoch", "device_id", "content_hash", "nonce", "ciphertext", "signature"];
    let positions: Vec<_> = fields.iter().map(|f| text(&sealed).find(&format!("\"{f}\":")).unwrap()).collect();
    assert!(positions.is_sorted(), "fields are written in the specification's order");
    assert_eq!(json.as_object().unwrap().len(), fields.len());

    let content = names::content_hash(&serde_json::to_vec(&event.payload).unwrap());
    assert_eq!(json["workpack_id"], event.meta.workpack_id.to_string());
    assert_eq!(json["key_epoch"], 1);
    assert_eq!(json["device_id"], event.meta.device_id.to_string());
    assert_eq!(json["content_hash"], content.to_string());
    assert_eq!(names::event_id(event.meta.workpack_id, 1, event.meta.device_id, content), event.meta.event_id);
    assert_eq!(json["nonce"].as_str().unwrap().len(), 32, "base64 of 24 bytes");
    assert_eq!(json["signature"].as_str().unwrap().len(), 88, "base64 of 64 bytes");
}

#[test]
fn nothing_readable_is_outside_the_ciphertext() {
    let org = Org::new();
    let sealed = org.first_sealed();
    for readable in
        ["TenderCreated", "Gas Pipeline", "National Energy Authority", "author_key_id", "title", "hlc", "seq"]
    {
        assert!(!text(&sealed).contains(readable), "{readable}");
    }
}

#[test]
fn every_event_of_a_tender_opens_on_another_pc_as_the_event_that_was_written() {
    let mut org = Org::new();
    let doc = org.world.add_document(DocKind::Main, 120);
    let (hse, finance) = (org.world.hse_section, org.world.finance_section);
    org.world.extract(doc, &[ReqSpec::weighted(hse, 600), ReqSpec::pass_fail(finance)]);
    org.world.confirm_deadline();
    org.world.publish(org.world.hse_lead, hse);
    org.world.publish(org.world.finance_lead, finance);
    assert_eq!(org.world.events.len(), 6);

    for event in &org.world.events {
        let opened = org.open_as(org.world.authority, event.meta.event_id, &org.seal(event)).unwrap();
        assert_eq!(&opened, event, "{}", event.payload.body.type_name());
    }
}

#[test]
fn sealing_the_same_event_twice_gives_two_different_envelopes() {
    let org = Org::new();
    assert_ne!(org.first_sealed(), org.first_sealed());
}

#[test]
fn an_oversized_input_is_refused_before_it_is_parsed() {
    let org = Org::new();
    let mut oversized = org.first_sealed();
    oversized.resize(MAX_ENVELOPE_BYTES + 1, b' ');
    assert_eq!(org.open_as(org.world.authority, org.first(), &oversized), Err(envelope::TOO_LARGE));
}

#[test]
fn an_envelope_from_an_unregistered_device_is_refused() {
    let org = Org::new();
    let author = org.world.events[0].meta.device_id;
    let without_author: Vec<_> = org.directory.iter().copied().filter(|d| d.device.device_id != author).collect();
    let vault = &org.pc(org.world.authority).1;
    let opened = envelope::open(&org.first_sealed(), org.world.workpack_id, org.first(), &without_author[..], vault);
    assert_eq!(opened, Err(envelope::UNKNOWN_DEVICE));
}

#[test]
fn an_envelope_signed_by_a_key_other_than_the_registered_one_is_refused() {
    let org = Org::new();
    let author = org.world.events[0].meta.device_id;
    let impostor = DeviceIdentity::generate(author, &SeededEntropy::new(99)).unwrap();
    let forged = envelope::seal(&org.world.events[0], &org.key(1), &impostor, &org.entropy).unwrap();

    assert_eq!(org.open_as(org.world.authority, org.first(), &forged), Err(envelope::BAD_SIGNATURE));
}

#[test]
fn an_envelope_of_an_epoch_this_pc_has_no_key_for_is_refused() {
    let org = Org::new();
    let empty = MemoryKeyVault::new();
    let opened = envelope::open(&org.first_sealed(), org.world.workpack_id, org.first(), &org.directory[..], &empty);
    assert_eq!(opened, Err(envelope::UNKNOWN_EPOCH));
}

#[test]
fn an_envelope_moved_into_another_work_pack_is_refused() {
    let org = Org::new();
    let elsewhere = WorkpackId::from_bytes([90; 32]);
    let vault = &org.pc(org.world.authority).1;
    let opened = envelope::open(&org.first_sealed(), elsewhere, org.first(), &org.directory[..], vault);
    assert_eq!(opened, Err(envelope::WRONG_WORKPACK));
}

#[test]
fn an_envelope_has_one_byte_form_and_any_other_spelling_is_refused() {
    let org = Org::new();
    let sealed = org.first_sealed();
    let json: serde_json::Value = serde_json::from_slice(&sealed).unwrap();

    let respelled = [
        ("trailing newline", [&sealed[..], &b"\n"[..]].concat()),
        ("leading space", [&b" "[..], &sealed[..]].concat()),
        ("pretty printed", serde_json::to_vec_pretty(&json).unwrap()),
        ("keys in another order", serde_json::to_vec(&json).unwrap()),
    ];
    for (case, bytes) in respelled {
        assert_eq!(org.open_as(org.world.authority, org.first(), &bytes), Err(envelope::NOT_CANONICAL), "{case}");
    }
}

#[test]
fn bytes_that_are_not_an_envelope_are_malformed() {
    let org = Org::new();
    let sealed = org.first_sealed();
    let with_extra_field = text(&sealed).replacen('{', "{\"type\":\"TenderCreated\",", 1);
    let with_duplicate_field = text(&sealed).replacen('{', "{\"key_epoch\":1,", 1);
    let without_signature = text(&sealed).rsplit_once(",\"signature\"").unwrap().0.to_owned() + "}";
    let device_id = org.world.events[0].meta.device_id.to_string();
    let version_4_id = text(&sealed).replace(&device_id, &format!("{}4{}", &device_id[..14], &device_id[15..]));
    assert_ne!(version_4_id, text(&sealed));
    let content =
        serde_json::from_slice::<serde_json::Value>(&sealed).unwrap()["content_hash"].as_str().unwrap().to_owned();
    let short_hash = text(&sealed).replace(&content, &content[1..]);

    let cases: [(&str, &[u8]); 10] = [
        ("empty", b""),
        ("not json", b"\x00\xff\x00"),
        ("json of another shape", b"[1,2,3]"),
        ("null", b"null"),
        ("truncated", &sealed[..sealed.len() / 2]),
        ("an extra field", with_extra_field.as_bytes()),
        ("a field twice", with_duplicate_field.as_bytes()),
        ("a missing field", without_signature.as_bytes()),
        ("an identifier that is not a UUIDv7", version_4_id.as_bytes()),
        ("a content hash of 63 characters", short_hash.as_bytes()),
    ];
    for (case, bytes) in cases {
        assert_eq!(org.open_as(org.world.authority, org.first(), bytes), Err(envelope::MALFORMED), "{case}");
    }
}

#[test]
fn c_07_no_single_changed_byte_of_a_stored_envelope_is_accepted() {
    let org = Org::new();
    let sealed = org.first_sealed();
    for position in 0..sealed.len() {
        let mut changed = sealed.clone();
        changed[position] ^= 0x01;
        assert!(org.open_as(org.world.authority, org.first(), &changed).is_err(), "byte {position}");
    }
}

#[test]
fn an_event_is_not_sealed_under_another_devices_name_or_another_tenders_key() {
    let org = Org::new();
    let event = &org.world.events[0];
    let (author, _) = &org.pcs[&event.meta.device_id];
    let (someone_else, _) = org.pc(org.world.finance_lead);
    let right_key = org.key(1);
    let other_tenders_key = ContentKey::first(WorkpackId::from_bytes([90; 32]), &org.entropy).unwrap();

    assert_eq!(envelope::seal(event, &right_key, someone_else, &org.entropy), Err(envelope::WRONG_AUTHOR_DEVICE));
    assert_eq!(envelope::seal(event, &other_tenders_key, author, &org.entropy), Err(envelope::WRONG_KEY));
}

#[test]
fn a_host_with_no_content_key_verifies_an_envelope_and_learns_only_its_clear_fields() {
    let org = Org::new();
    let event = &org.world.events[0];
    let sealed = org.first_sealed();
    let no_keys = MemoryKeyVault::new();

    assert_eq!(envelope::verify(&sealed, org.world.workpack_id, org.first(), &org.directory[..]), Ok(event.meta));
    // The same bytes on the same host cannot be opened: it has no key to open them with.
    assert_eq!(
        envelope::open(&sealed, org.world.workpack_id, org.first(), &org.directory[..], &no_keys),
        Err(envelope::UNKNOWN_EPOCH)
    );
    // A host checks the name an upload is put under, with no key.
    let another = org.world.events.get(1).map_or(EventId::from_bytes([1; 32]), |e| e.meta.event_id);
    assert_eq!(
        envelope::verify(&sealed, org.world.workpack_id, another, &org.directory[..]),
        Err(envelope::WRONG_NAME)
    );
}

/// A name for a case, the bytes, where they were found, and the refusal they get.
type Case<'a> = (&'a str, &'a [u8], WorkpackId, EventId, &'a [DirectoryEntry], kotev_app::ports::PortError);

#[test]
fn verify_refuses_what_open_refuses_before_any_key_is_used_with_the_same_error() {
    let org = Org::new();
    let sealed = org.first_sealed();
    let workpack_id = org.world.workpack_id;
    let author = org.world.events[0].meta.device_id;
    let without_author: Vec<_> = org.directory.iter().copied().filter(|d| d.device.device_id != author).collect();
    let impostor = DeviceIdentity::generate(author, &SeededEntropy::new(99)).unwrap();
    let forged = envelope::seal(&org.world.events[0], &org.key(1), &impostor, &org.entropy).unwrap();
    let mut oversized = sealed.clone();
    oversized.resize(MAX_ENVELOPE_BYTES + 1, b' ');
    let elsewhere = WorkpackId::from_bytes([90; 32]);
    let (name, other_name) = (org.first(), EventId::from_bytes([1; 32]));

    let cases: [Case<'_>; 7] = [
        ("too large", &oversized, workpack_id, name, &org.directory, envelope::TOO_LARGE),
        ("not an envelope", b"[1,2,3]", workpack_id, name, &org.directory, envelope::MALFORMED),
        (
            "another spelling",
            &[&sealed[..], &b"\n"[..]].concat(),
            workpack_id,
            name,
            &org.directory,
            envelope::NOT_CANONICAL,
        ),
        ("another work pack", &sealed, elsewhere, name, &org.directory, envelope::WRONG_WORKPACK),
        ("another name", &sealed, workpack_id, other_name, &org.directory, envelope::WRONG_NAME),
        ("an unregistered device", &sealed, workpack_id, name, &without_author, envelope::UNKNOWN_DEVICE),
        ("a signature by another key", &forged, workpack_id, name, &org.directory, envelope::BAD_SIGNATURE),
    ];
    let vault = &org.pc(org.world.authority).1;
    for (case, bytes, pack, event_id, directory, refusal) in cases {
        assert_eq!(envelope::verify(bytes, pack, event_id, directory), Err(refusal), "{case}");
        assert_eq!(envelope::open(bytes, pack, event_id, directory, vault), Err(refusal), "{case}");
    }
}

#[test]
fn c_07_no_single_changed_byte_of_a_stored_envelope_verifies() {
    let org = Org::new();
    let sealed = org.first_sealed();
    for position in 0..sealed.len() {
        let mut changed = sealed.clone();
        changed[position] ^= 0x01;
        let verified = envelope::verify(&changed, org.world.workpack_id, org.first(), &org.directory[..]);
        assert!(verified.is_err(), "byte {position}");
        assert_eq!(verified.err(), org.open_as(org.world.authority, org.first(), &changed).err(), "byte {position}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn arbitrary_bytes_never_panic_and_never_verify(bytes in proptest::collection::vec(any::<u8>(), 0..2_048)) {
        let org = Org::new();
        prop_assert!(envelope::verify(&bytes, org.world.workpack_id, org.first(), &org.directory[..]).is_err());
    }

    #[test]
    fn arbitrary_bytes_never_panic_and_never_open(bytes in proptest::collection::vec(any::<u8>(), 0..2_048)) {
        let org = Org::new();
        prop_assert!(org.open_as(org.world.authority, org.first(), &bytes).is_err());
    }

    #[test]
    fn arbitrary_json_never_panics_and_never_opens(json in "\\{(\"[a-z_]{1,12}\":(\"[ -~]{0,40}\"|[0-9]{1,6}),?){0,9}\\}") {
        let org = Org::new();
        prop_assert!(org.open_as(org.world.authority, org.first(), json.as_bytes()).is_err());
    }
}

/// The directory the Authority signs after it revokes the finance lead: that PC is inactive.
fn directory_without_the_finance_lead(org: &Org) -> VerifiedDirectory {
    let world = &org.world;
    let entry = |key: KeyId, role, status| DirectoryEntry {
        device: org.pc(key).0.public().unwrap(),
        key_id: key,
        role,
        status,
    };
    let listed = Directory {
        org_id: id(71),
        serial: 2,
        recovery_public: RecoveryKey::generate(&org.entropy).unwrap().public().unwrap(),
        recovery_change: None,
        earlier_recovery_changes: Vec::new(),
        earlier_attested: None,
        devices: vec![
            entry(world.authority, Role::Authority, DeviceStatus::Active),
            entry(world.bid_manager, Role::BidManager, DeviceStatus::Active),
            entry(world.hse_lead, Role::DepartmentLead, DeviceStatus::Active),
            entry(world.finance_lead, Role::DepartmentLead, DeviceStatus::Inactive),
        ],
    };
    let authority = &org.pc(world.authority).0;
    let signed = directory::sign(&listed, authority, kotev_domain::org::Package::Core).unwrap();
    directory::verify(&signed, &authority.public().unwrap().ed25519_public, 0).unwrap()
}

/// Revokes the finance lead and rotates the tender key on the Authority's PC. Every
/// remaining PC takes the new key from its grant. Returns the event, the directory and the grants.
fn rotate_out_the_finance_lead(org: &mut Org) -> (RecordedEvent, VerifiedDirectory, Vec<Grant>) {
    let directory = directory_without_the_finance_lead(org);
    let finance_pc = org.world.device(org.world.finance_lead);
    let removed = BTreeSet::from([finance_pc]);
    let rotation = rotate(&org.key(1), 2, &directory, removed, &org.entropy).unwrap();
    let authority = &org.pc(org.world.authority).0;
    let grants = grant::issue_to_all(&rotation.next_key, &directory, authority, None, &org.entropy).unwrap();

    let event_id = org.world.write(org.world.authority, EventBody::KeyEpochRotated(rotation.event));
    let event = org.world.events.iter().find(|e| e.meta.event_id == event_id).unwrap().clone();
    for key in [org.world.authority, org.world.bid_manager, org.world.hse_lead] {
        let (identity, vault) = org.pc(key);
        let mine = grants.iter().find(|g| g.name == ObjectName::key_grant(2, identity.device_id())).unwrap();
        let (new_key, signed) =
            grant::accept(&mine.bytes, &mine.name, org.world.workpack_id, &directory, identity).unwrap();
        assert!(grant::may_grant(&directory, &signed));
        vault.store(&new_key).unwrap();
    }
    (event, directory, grants)
}

#[test]
fn uc_13_after_a_rotation_the_remaining_pcs_read_the_new_epoch() {
    let mut org = Org::new();
    let (rotated, _, _) = rotate_out_the_finance_lead(&mut org);
    assert_eq!(rotated.meta.key_epoch, 1, "the rotation event travels under the old key, so everyone receives it");

    let doc = org.world.add_document(DocKind::Main, 10);
    let written_after = org.world.events.last().unwrap().clone();
    assert_eq!(written_after.meta.key_epoch, 2);
    let sealed = org.seal(&written_after);

    for reader in [org.world.authority, org.world.hse_lead] {
        let opened = org.open_as(reader, written_after.meta.event_id, &sealed).unwrap();
        assert!(matches!(opened.payload.body, EventBody::DocumentAdded(ref added) if added.doc_id == doc));
    }
}

#[test]
fn uc_13_a_removed_device_cannot_open_an_envelope_of_the_new_epoch() {
    let mut org = Org::new();
    let (rotated, directory, grants) = rotate_out_the_finance_lead(&mut org);
    let (removed, removed_vault) = org.pc(org.world.finance_lead);
    let next = ContentKeyId { workpack_id: org.world.workpack_id, epoch: 2 };

    // It receives the rotation event, and no grant of the new key is for it.
    assert_eq!(org.open_as(org.world.finance_lead, rotated.meta.event_id, &org.seal(&rotated)).as_ref(), Ok(&rotated));
    assert_eq!(grants.len(), 4, "three active PCs and the recovery slot");
    assert!(grants.iter().all(|g| g.name != ObjectName::key_grant(2, removed.device_id())));
    for other in &grants {
        let opened = grant::accept(&other.bytes, &other.name, org.world.workpack_id, &directory, removed);
        assert_eq!(opened.map(|_| ()), Err(grant::FOR_ANOTHER_RECIPIENT));
    }
    assert!(removed_vault.load(next).unwrap().is_none());

    // So an event written in the new epoch stays closed to it.
    org.world.add_document(DocKind::Main, 10);
    let last = org.world.events.last().unwrap().clone();
    let sealed = org.seal(&last);
    assert_eq!(org.open_as(org.world.finance_lead, last.meta.event_id, &sealed), Err(envelope::UNKNOWN_EPOCH));
    assert!(org.open_as(org.world.bid_manager, last.meta.event_id, &sealed).is_ok());
}

#[test]
fn a_rotation_moves_the_epoch_on_by_exactly_one_and_each_recipient_gets_its_own_sealed_copy() {
    let mut org = Org::new();
    let (rotated, _, grants) = rotate_out_the_finance_lead(&mut org);

    assert!(matches!(rotated.payload.body, EventBody::KeyEpochRotated(ref body) if body.new_epoch == 2));
    assert_eq!(org.key(2).id(), ContentKeyId { workpack_id: org.world.workpack_id, epoch: 2 });
    let sealed: BTreeSet<_> = grants.iter().map(|g| g.bytes.clone()).collect();
    assert_eq!(sealed.len(), grants.len());
}

#[test]
fn a_section_file_opens_as_the_draft_that_was_sealed() {
    let org = Org::new();
    let key = org.key(1);
    let draft = b"Section 4: HSE plan, revision C".repeat(100);
    let sealed = seal_object(&draft, &key, &org.entropy).unwrap();

    let vault = &org.pc(org.world.authority).1;
    assert_eq!(open_object(&sealed.bytes, org.world.workpack_id, sealed.version_id, vault), Ok(draft.clone()));
    assert!(!sealed.bytes.windows(8).any(|window| window == b"HSE plan"), "the stored file is not readable");
    assert_eq!(sealed.bytes.len(), draft.len() + 48, "header, nonce and tag");
}

#[test]
fn a_version_id_is_the_hash_of_the_stored_file_so_any_holder_can_check_it() {
    let org = Org::new();
    let key = org.key(1);
    let sealed = seal_object(b"draft", &key, &org.entropy).unwrap();
    let again = seal_object(b"draft", &key, &org.entropy).unwrap();

    assert_eq!(sealed.version_id.to_string(), Sha256Digest.sha256(&sealed.bytes).as_str());
    assert_ne!(sealed.version_id.to_string(), Sha256Digest.sha256(b"draft").as_str());
    assert_ne!(sealed.version_id, again.version_id, "the name says nothing about the draft");
}

#[test]
fn c_07_a_stored_file_that_differs_from_its_name_by_one_byte_is_refused_before_decrypting() {
    let org = Org::new();
    let key = org.key(1);
    let sealed = seal_object(b"draft text", &key, &org.entropy).unwrap();
    // No vault holds a key here: the refusal must come from the name alone.
    let no_keys = MemoryKeyVault::new();

    for position in 0..sealed.bytes.len() {
        let mut changed = sealed.bytes.clone();
        changed[position] ^= 0x80;
        assert_eq!(
            open_object(&changed, org.world.workpack_id, sealed.version_id, &no_keys),
            Err(object::OBJECT_FINGERPRINT),
            "byte {position}"
        );
    }
    let truncated = &sealed.bytes[..sealed.bytes.len() - 1];
    assert_eq!(
        open_object(truncated, org.world.workpack_id, sealed.version_id, &no_keys),
        Err(object::OBJECT_FINGERPRINT)
    );
}

#[test]
fn a_section_file_does_not_open_under_another_version_id() {
    let org = Org::new();
    let key = org.key(1);
    let sealed = seal_object(b"draft", &key, &org.entropy).unwrap();
    let other = seal_object(b"another draft", &key, &org.entropy).unwrap();

    let vault = &org.pc(org.world.authority).1;
    assert_eq!(
        open_object(&sealed.bytes, org.world.workpack_id, other.version_id, vault),
        Err(object::OBJECT_FINGERPRINT)
    );
}

#[test]
fn bytes_that_are_not_a_section_file_are_refused_even_under_their_own_hash() {
    let org = Org::new();
    let vault = MemoryKeyVault::new();
    let cases: [(&str, Vec<u8>); 4] = [
        ("empty", Vec::new()),
        ("shorter than a header and a tag", vec![0; 47]),
        ("another file type", b"%PDF-1.7 a file that was never sealed, long enough to hold a header".to_vec()),
        ("the magic of a later format", [&b"KIQ2"[..], &[0; 60]].concat()),
    ];
    for (case, bytes) in cases {
        let named = names::version_id(&bytes);
        assert_eq!(open_object(&bytes, org.world.workpack_id, named, &vault), Err(object::OBJECT_MALFORMED), "{case}");
    }
}

#[test]
fn an_oversized_section_file_is_refused_in_both_directions() {
    let org = Org::new();
    let key = org.key(1);
    let oversized = vec![0u8; MAX_OBJECT_BYTES + 1];

    assert_eq!(seal_object(&oversized, &key, &org.entropy).map(|_| ()), Err(object::OBJECT_TOO_LARGE));
    assert_eq!(
        open_object(&oversized, org.world.workpack_id, VersionId::from_bytes([0; 32]), &MemoryKeyVault::new()),
        Err(object::OBJECT_TOO_LARGE)
    );
}

#[test]
fn uc_12_fr_88_deleting_a_tenders_keys_makes_its_events_and_files_unreadable() {
    let mut org = Org::new();
    let before_rotation = org.first_sealed();
    rotate_out_the_finance_lead(&mut org);
    org.world.add_document(DocKind::Main, 10);
    let last = org.world.events.last().unwrap().meta.event_id;
    let after_rotation = org.seal(org.world.events.last().unwrap());
    let file = seal_object(b"draft", &org.key(2), &org.entropy).unwrap();
    let (_, vault) = org.pc(org.world.authority);
    let workpack_id = org.world.workpack_id;

    // A second tender on the same PC, which must survive.
    let other_pack = WorkpackId::from_bytes([90; 32]);
    let other_key = ContentKey::first(other_pack, &org.entropy).unwrap();
    vault.store(&other_key).unwrap();

    assert!(org.open_as(org.world.authority, org.first(), &before_rotation).is_ok());
    assert!(org.open_as(org.world.authority, last, &after_rotation).is_ok());
    assert!(open_object(&file.bytes, workpack_id, file.version_id, vault).is_ok());

    vault.shred(workpack_id, 2).unwrap();

    assert_eq!(org.open_as(org.world.authority, org.first(), &before_rotation), Err(envelope::UNKNOWN_EPOCH));
    assert_eq!(org.open_as(org.world.authority, last, &after_rotation), Err(envelope::UNKNOWN_EPOCH));
    assert_eq!(open_object(&file.bytes, workpack_id, file.version_id, vault), Err(object::OBJECT_UNKNOWN_EPOCH));
    assert!(vault.load(other_key.id()).unwrap().is_some(), "another tender's key is untouched");
    // The ciphertext is unchanged and still passes every check that needs no key.
    assert_eq!(object::check_name(&file.bytes, file.version_id), Ok(()));
}
