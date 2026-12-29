#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! How tender keys reach the PCs and how the recovery kit brings them back, through the
//! public interface only: the signed device directory, key grants and the recovery slot.

use std::collections::BTreeMap;
use std::sync::Arc;

use kotev_app::ports::{ObjectKind, ObjectName, PortResult};
use kotev_crypto::directory::{self, DeviceStatus, Directory, DirectoryEntry, VerifiedDirectory};
use kotev_crypto::entropy::SeededEntropy;
use kotev_crypto::grant::{self, GrantTo};
use kotev_crypto::names::content_hash;
use kotev_crypto::object::{open_object, seal_object};
use kotev_crypto::recovery::{self, RecoveryKey, RecoveryShare};
use kotev_crypto::rotation::rotate;
use kotev_crypto::{
    ContentKey, ContentKeyId, DeviceIdentity, KeyVault, MemoryKeyVault, Sha256Names, VerifyingKey, envelope,
};
use kotev_domain::event::{EventBody, RecordedEvent, SectionVersionPublished};
use kotev_domain::ids::{DeviceId, EventId, KeyId};
use kotev_domain::org::Role;
use kotev_domain::tender::{DocKind, Sha256Hex};
use kotev_testkit::fixtures::id;
use kotev_testkit::{ReqSpec, World};

/// The event a listed name is for.
fn event_id(name: &ObjectName) -> EventId {
    let Some(ObjectKind::Event(event_id)) = name.kind() else { unreachable!("{} is not an event", name.as_str()) };
    event_id
}

/// One organisation as its PCs and its Work Pack host see it.
struct Org {
    world: World,
    entropy: SeededEntropy,
    pcs: BTreeMap<KeyId, DeviceIdentity>,
    vaults: BTreeMap<KeyId, MemoryKeyVault>,
    /// The Authority key every PC pinned when it was enrolled.
    pinned_authority: VerifyingKey,
    /// The Authority's working copy of the device list, and its latest signed form.
    directory: Directory,
    signed_directory: Vec<u8>,
    /// The printed recovery kit and the fingerprint the organisation record keeps.
    kit: [RecoveryShare; 3],
    recovery_fingerprint: Sha256Hex,
    /// Everything the Work Pack host stores. It is all the host ever sees.
    host: BTreeMap<ObjectName, Vec<u8>>,
}

impl Org {
    fn new() -> Self {
        let world = World::with_names(Arc::new(Sha256Names));
        let entropy = SeededEntropy::new(11);
        let roles = [
            (world.authority, Role::Authority),
            (world.bid_manager, Role::BidManager),
            (world.hse_lead, Role::DepartmentLead),
            (world.finance_lead, Role::DepartmentLead),
        ];
        let pcs: BTreeMap<_, _> = roles
            .iter()
            .map(|(key, _)| (*key, DeviceIdentity::generate(world.device(*key), &entropy).unwrap()))
            .collect();
        let vaults = roles.iter().map(|(key, _)| (*key, MemoryKeyVault::new())).collect();

        // The recovery key exists only long enough to print the kit.
        let recovery = RecoveryKey::generate(&entropy).unwrap();
        let kit = recovery.split(&entropy).unwrap();
        let recovery_fingerprint = recovery.fingerprint();
        let directory = Directory {
            org_id: id(71),
            serial: 1,
            recovery_public: recovery.public().unwrap(),
            recovery_change: None,
            earlier_recovery_changes: Vec::new(),
            earlier_attested: None,
            devices: roles
                .iter()
                .map(|(key, role)| DirectoryEntry {
                    device: pcs[key].public().unwrap(),
                    key_id: *key,
                    role: *role,
                    status: DeviceStatus::Active,
                })
                .collect(),
        };
        let signed_directory =
            directory::sign(&directory, &pcs[&world.authority], kotev_domain::org::Package::Core).unwrap();
        let pinned_authority = pcs[&world.authority].public().unwrap().ed25519_public;
        Self {
            world,
            entropy,
            pcs,
            vaults,
            pinned_authority,
            directory,
            signed_directory,
            kit,
            recovery_fingerprint,
            host: BTreeMap::new(),
        }
    }

    /// The directory as a PC accepts it: against its pinned key, never older than `seen`.
    fn directory(&self, seen: u64) -> VerifiedDirectory {
        directory::verify(&self.signed_directory, &self.pinned_authority, seen).unwrap()
    }

    fn device(&self, key: KeyId) -> DeviceId {
        self.pcs[&key].device_id()
    }

    fn held_key(&self, holder: KeyId, epoch: u32) -> ContentKey {
        let id = ContentKeyId { workpack_id: self.world.workpack_id, epoch };
        self.vaults[&holder].load(id).unwrap().expect("this PC holds the key")
    }

    /// `granter` grants a key to every active device and the recovery slot, and uploads the
    /// grants. The first key goes out with the creation event's hash, as its creator sends it.
    fn publish_grants(&mut self, key: &ContentKey, granter: KeyId) {
        let creation = self.world.events[0].payload.clone();
        let proof = (key.id().epoch == 1).then(|| content_hash(&serde_json::to_vec(&creation).unwrap()));
        let grants = grant::issue_to_all(key, &self.directory(0), &self.pcs[&granter], proof, &self.entropy).unwrap();
        self.host.extend(grants.into_iter().map(|grant| (grant.name, grant.bytes)));
    }

    /// The author's PC seals the latest event and uploads it.
    fn upload_latest_event(&mut self) -> ObjectName {
        let event = self.world.events.last().unwrap().clone();
        let author = event.payload.author_key_id;
        let key = self.held_key(author, event.meta.key_epoch);
        let name = ObjectName::event(event.meta.event_id);
        self.host.insert(name.clone(), envelope::seal(&event, &key, &self.pcs[&author], &self.entropy).unwrap());
        name
    }

    /// The Bid Manager creates the tender: first key, grants for everyone, first event.
    fn create_tender(&mut self) -> ObjectName {
        self.world.create_tender();
        let creator = self.world.bid_manager;
        let key = ContentKey::first(self.world.workpack_id, &self.entropy).unwrap();
        self.vaults[&creator].store(&key).unwrap();
        self.publish_grants(&key, creator);
        self.upload_latest_event()
    }

    /// The Bid Manager and the Authority set the tender up until sections can be published.
    /// Both must hold the first key by then.
    fn open_for_work(&mut self) -> Vec<ObjectName> {
        let doc = self.world.add_document(DocKind::Main, 120);
        let mut uploaded = vec![self.upload_latest_event()];
        let (hse, finance) = (self.world.hse_section, self.world.finance_section);
        self.world.extract(doc, &[ReqSpec::weighted(hse, 600), ReqSpec::pass_fail(finance)]);
        uploaded.push(self.upload_latest_event());
        self.world.confirm_deadline();
        uploaded.push(self.upload_latest_event());
        uploaded
    }

    /// A PC fetches its own grant for `epoch`, keeps the key, and reports who granted it.
    fn take_grant(&self, reader: KeyId, epoch: u32) -> PortResult<DeviceId> {
        let name = ObjectName::key_grant(epoch, self.device(reader));
        let bytes = self.host.get(&name).map_or(&[][..], Vec::as_slice);
        let directory = self.directory(0);
        let (key, signed) = grant::accept(bytes, &name, self.world.workpack_id, &directory, &self.pcs[&reader])?;
        if !grant::may_grant(&directory, &signed) {
            return Err(grant::GRANTER_NOT_ALLOWED);
        }
        self.vaults[&reader].store(&key)?;
        Ok(signed.granted_by)
    }

    fn read(&self, reader: KeyId, name: &ObjectName) -> PortResult<RecordedEvent> {
        envelope::open(
            &self.host[name],
            self.world.workpack_id,
            event_id(name),
            &self.directory(0),
            &self.vaults[&reader],
        )
    }

    /// The Authority moves the tender to the next epoch and grants the new key to everyone active.
    fn rotate(&mut self) -> ObjectName {
        let authority = self.world.authority;
        let current = self.held_key(authority, self.world.state().tender.unwrap().key_epoch);
        let next = current.id().epoch + 1;
        let rotation =
            rotate(&current, next, &self.directory(0), std::collections::BTreeSet::new(), &self.entropy).unwrap();
        self.world.write(authority, EventBody::KeyEpochRotated(rotation.event));
        let rotated = self.upload_latest_event();
        self.vaults[&authority].store(&rotation.next_key).unwrap();
        self.publish_grants(&rotation.next_key, authority);
        rotated
    }
}

#[test]
fn a_new_tender_reaches_every_pc_through_grants_signed_by_its_creator() {
    let mut org = Org::new();
    let first_event = org.create_tender();
    let creator = org.device(org.world.bid_manager);

    for reader in [org.world.authority, org.world.hse_lead, org.world.finance_lead] {
        assert_eq!(org.read(reader, &first_event), Err(envelope::UNKNOWN_EPOCH), "no key before the grant");
        // The caller's rule: epoch 1 is granted by the device that wrote the tender's first event.
        assert_eq!(org.take_grant(reader, 1), Ok(creator));
        assert_eq!(org.read(reader, &first_event).as_ref(), Ok(&org.world.events[0]));
    }
    assert!(org.host.contains_key(&ObjectName::recovery_grant(1)), "the recovery slot is granted the key too");
    assert_eq!(org.host.len(), 4 + 1 + 1, "four device grants, one recovery grant, one event");
}

#[test]
fn the_host_stores_grants_it_can_check_and_cannot_open() {
    let mut org = Org::new();
    org.create_tender();
    let directory = org.directory(0);

    for (name, bytes) in org.host.iter().filter(|(name, _)| name.as_str().starts_with("keys/")) {
        let meta = grant::verify(bytes, name, org.world.workpack_id, &directory).unwrap();
        assert_eq!((meta.epoch, meta.granted_by), (1, org.device(org.world.bid_manager)));
        assert_eq!(&meta.name(), name);
    }
    // A host with a device of its own is in no directory, so nothing it holds opens anything.
    let host_device = DeviceIdentity::generate(id(666), &org.entropy).unwrap();
    for (name, bytes) in org.host.iter().filter(|(name, _)| name.as_str().starts_with("keys/")) {
        let opened = grant::accept(bytes, name, org.world.workpack_id, &directory, &host_device);
        assert_eq!(opened.map(|_| ()), Err(grant::FOR_ANOTHER_RECIPIENT), "{}", name.as_str());
    }
}

#[test]
fn a_host_cannot_get_a_tender_key_by_listing_a_device_of_its_own() {
    let org = Org::new();
    let host_device = DeviceIdentity::generate(id(666), &org.entropy).unwrap();
    // The host's own list: every real device demoted, and its device as the Authority.
    let mut forged = org.directory.clone();
    forged.serial = 2;
    for entry in &mut forged.devices {
        entry.role = Role::DepartmentLead;
    }
    forged.devices.push(DirectoryEntry {
        device: host_device.public().unwrap(),
        key_id: id(9),
        role: Role::Authority,
        status: DeviceStatus::Active,
    });
    let forged = directory::sign(&forged, &host_device, kotev_domain::org::Package::Core).unwrap();

    // A PC that pinned the real Authority key refuses it, so no key is ever sealed to the host.
    assert_eq!(directory::verify(&forged, &org.pinned_authority, 1).map(|_| ()), Err(directory::BAD_SIGNATURE));
    // Only a PC that pinned the host's key would accept it, which is why pinning needs a check.
    let host_key = host_device.public().unwrap().ed25519_public;
    assert!(directory::verify(&forged, &host_key, 1).is_ok());
    assert_ne!(host_key.fingerprint_code(), org.pinned_authority.fingerprint_code());
}

/// A tender with two epochs, a section file in the second, and everything on the host.
fn tender_with_two_epochs(org: &mut Org) -> (Vec<ObjectName>, SectionVersionPublished, Vec<u8>) {
    let mut events = vec![org.create_tender()];
    for reader in [org.world.authority, org.world.hse_lead, org.world.finance_lead] {
        org.take_grant(reader, 1).unwrap();
    }
    events.extend(org.open_for_work());
    events.push(org.rotate());
    org.take_grant(org.world.hse_lead, 2).unwrap();

    let draft = b"Section 4: HSE plan, revision C".to_vec();
    let version = org.world.version_body(org.world.hse_section);
    let file = seal_object(&draft, &org.held_key(org.world.hse_lead, 2), &org.entropy).unwrap();
    let published = SectionVersionPublished { version_id: file.version_id, ..version };
    org.host.insert(ObjectName::section_version(published.version_id), file.bytes);
    org.world.write(org.world.hse_lead, EventBody::SectionVersionPublished(published.clone()));
    events.push(org.upload_latest_event());
    (events, published, draft)
}

#[test]
fn uc_13_two_shares_of_the_kit_restore_every_tender_key_after_the_authority_pc_is_lost() {
    let mut org = Org::new();
    let (events, published, draft) = tender_with_two_epochs(&mut org);
    let (creator, authority) = (org.device(org.world.bid_manager), org.device(org.world.authority));

    // The Authority's PC is lost: its identity and its vault are gone.
    org.pcs.remove(&org.world.authority);
    org.vaults.remove(&org.world.authority);

    // Two people bring their sheets of the kit.
    let typed: Vec<_> = [&org.kit[0], &org.kit[2]].map(|share| share.to_printable().to_lowercase()).into();
    let (first, third) = (RecoveryShare::parse(&typed[0]).unwrap(), RecoveryShare::parse(&typed[1]).unwrap());
    let recovered = RecoveryKey::recover(&third, &first, &org.recovery_fingerprint).unwrap();

    // The recovery grants open, one per epoch, and say who granted them.
    let (directory, new_vault) = (org.directory(1), MemoryKeyVault::new());
    for (epoch, expected_granter) in [(1, creator), (2, authority)] {
        let name = ObjectName::recovery_grant(epoch);
        let (key, signed) =
            grant::accept_with_recovery(&org.host[&name], &name, org.world.workpack_id, &directory, &recovered)
                .unwrap();
        assert_eq!((key.id().epoch, signed.granted_by), (epoch, expected_granter));
        assert!(grant::may_grant(&directory, &signed), "epoch {epoch}");
        new_vault.store(&key).unwrap();
    }

    // Every event of both epochs and the section file decrypt again.
    assert_eq!(events.len(), org.world.events.len());
    for (name, written) in events.iter().zip(&org.world.events) {
        let opened = envelope::open(&org.host[name], org.world.workpack_id, event_id(name), &directory, &new_vault);
        assert_eq!(opened.as_ref(), Ok(written), "{}", written.payload.body.type_name());
    }
    let file = &org.host[&ObjectName::section_version(published.version_id)];
    assert_eq!(open_object(file, org.world.workpack_id, published.version_id, &new_vault), Ok(draft));
}

#[test]
fn uc_13_one_share_or_another_organisations_kit_opens_nothing() {
    let mut org = Org::new();
    tender_with_two_epochs(&mut org);
    let directory = org.directory(1);
    let name = ObjectName::recovery_grant(1);
    let grant_bytes = &org.host[&name];

    // One sheet alone, however it is presented.
    let alone = RecoveryKey::recover(&org.kit[1], &org.kit[1], &org.recovery_fingerprint);
    assert_eq!(alone.map(|_| ()), Err(recovery::SAME_SHARE_TWICE));

    // A sheet of ours with a sheet of another organisation's kit.
    let other_entropy = SeededEntropy::new(12);
    let other_key = RecoveryKey::generate(&other_entropy).unwrap();
    let other_kit = other_key.split(&other_entropy).unwrap();
    let mixed = RecoveryKey::recover(&org.kit[0], &other_kit[1], &org.recovery_fingerprint);
    assert_eq!(mixed.map(|_| ()), Err(recovery::WRONG_FINGERPRINT));
    let theirs_as_ours = RecoveryKey::recover(&other_kit[0], &other_kit[1], &org.recovery_fingerprint);
    assert_eq!(theirs_as_ours.map(|_| ()), Err(recovery::WRONG_FINGERPRINT));

    // The other organisation's whole kit, rebuilt against its own fingerprint, opens none of our grants.
    let theirs = RecoveryKey::recover(&other_kit[0], &other_kit[1], &other_key.fingerprint()).unwrap();
    let opened = grant::accept_with_recovery(grant_bytes, &name, org.world.workpack_id, &directory, &theirs);
    assert_eq!(opened.map(|_| ()), Err(grant::SEALED_KEY));

    // A team PC cannot open the recovery grant either.
    let team_pc = &org.pcs[&org.world.hse_lead];
    let as_device = grant::accept(grant_bytes, &name, org.world.workpack_id, &directory, team_pc);
    assert_eq!(as_device.map(|_| ()), Err(grant::FOR_ANOTHER_RECIPIENT));
}

#[test]
fn uc_16_a_successor_pc_reads_the_history_through_grants_and_the_old_pc_gets_no_new_key() {
    let mut org = Org::new();
    let first_event = org.create_tender();
    for reader in [org.world.authority, org.world.hse_lead, org.world.finance_lead] {
        org.take_grant(reader, 1).unwrap();
    }
    org.open_for_work();
    // The finance lead writes while still on the old PC.
    org.world.publish(org.world.finance_lead, org.world.finance_section);
    let written_on_old_pc = org.upload_latest_event();

    // The Authority hands the finance key to a successor's PC: a new list with a higher serial.
    let (finance, authority) = (org.world.finance_lead, org.world.authority);
    let old_pc = org.pcs.remove(&finance).unwrap();
    let old_vault = org.vaults.remove(&finance).unwrap();
    let successor = DeviceIdentity::generate(id(204), &org.entropy).unwrap();
    let old_directory = org.signed_directory.clone();
    org.directory.serial = 2;
    for entry in org.directory.devices.iter_mut().filter(|entry| entry.key_id == finance) {
        entry.status = DeviceStatus::Inactive;
    }
    org.directory.devices.push(DirectoryEntry {
        device: successor.public().unwrap(),
        key_id: finance,
        role: Role::DepartmentLead,
        status: DeviceStatus::Active,
    });
    org.signed_directory =
        directory::sign(&org.directory, &org.pcs[&authority], kotev_domain::org::Package::Core).unwrap();
    assert_eq!(
        directory::verify(&old_directory, &org.pinned_authority, 2).map(|_| ()),
        Err(directory::ROLLED_BACK),
        "the list that still names the old PC as active is not accepted again"
    );

    // The key is rotated for the devices that are active now, and the successor is granted
    // the epoch it never held as well.
    let epoch_one = org.held_key(authority, 1);
    org.pcs.insert(finance, successor);
    org.vaults.insert(finance, MemoryKeyVault::new());
    let rotated = org.rotate();
    let late = grant::issue(
        &epoch_one,
        GrantTo::Device(&org.pcs[&finance].public().unwrap()),
        &org.pcs[&authority],
        None,
        &org.entropy,
    )
    .unwrap();
    org.host.insert(late.name, late.bytes);

    // The successor reads everything, including what was written on the PC it replaces.
    assert_eq!(org.take_grant(finance, 1), Ok(org.device(authority)));
    assert_eq!(org.take_grant(finance, 2), Ok(org.device(authority)));
    for name in [&first_event, &written_on_old_pc, &rotated] {
        assert!(org.read(finance, name).is_ok(), "{}", name.as_str());
    }

    // The old PC keeps what it had and gets nothing new.
    let (workpack_id, directory) = (org.world.workpack_id, org.directory(2));
    assert!(!org.host.contains_key(&ObjectName::key_grant(2, old_pc.device_id())));
    let successors_grant = ObjectName::key_grant(2, org.device(finance));
    let stolen = grant::accept(&org.host[&successors_grant], &successors_grant, workpack_id, &directory, &old_pc);
    assert_eq!(stolen.map(|_| ()), Err(grant::FOR_ANOTHER_RECIPIENT));
    org.take_grant(org.world.bid_manager, 2).unwrap();
    org.world.add_document(DocKind::Main, 10);
    let after_rotation = org.upload_latest_event();
    assert_eq!(
        envelope::open(&org.host[&after_rotation], workpack_id, event_id(&after_rotation), &directory, &old_vault),
        Err(envelope::UNKNOWN_EPOCH)
    );
    assert!(org.read(finance, &after_rotation).is_ok());
}
