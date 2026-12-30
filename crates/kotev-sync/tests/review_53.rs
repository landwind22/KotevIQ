#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, reason = "a panic is a failed assertion")]
//! The adversarial review of ADR-0046 to ADR-0051 across PCs on one shared folder (ADR-0053).
//! Each test runs an attack of that review and asserts the state the owner's rule needs after it.
//! The attacks were proven on 9cb5d88.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use common::{DISK_FULL, Flaky, Peer, Team, scripted, shared_folder, team_on};
use kotev_app::ports::{
    Envelopes, EventNames as _, ObjectKind, ObjectName, PortError, PortErrorKind, PortResult, Transport,
    WorkPackStore as _,
};
use kotev_app::{AppError, Bus, Deps, TakeOverProposal, WorkPackService};
use kotev_crypto::directory::{self, DeviceStatus, DirectoryEntry, VerifiedDirectory};
use kotev_crypto::enrolment::{PinStore, Pinned, RePin};
use kotev_crypto::entropy::SeededEntropy;
use kotev_crypto::grant::{self, Grant, GrantTo};
use kotev_crypto::recovery::RecoveryKey;
use kotev_crypto::vault::{KeyVault as _, MemoryKeyVault};
use kotev_crypto::{ContentKey, ContentKeyId, DeviceIdentity, Sha256Digest, Sha256Names, envelope, rotation};
use kotev_domain::DomainError;
use kotev_domain::event::{
    CriticalFlagSet, DocumentAdded, Draft, EventBody, EventPayload, HandOver, KeyEpochRotated, RULES_VERSION,
    RecordedEvent, TakeOver, TenderCreated,
};
use kotev_domain::ids::{DeviceId, EventId, KeyCommitment, KeyId, Salt, WorkpackId};
use kotev_domain::org::{Package, Role};
use kotev_domain::tender::{DocKind, ReadabilityReport};
use kotev_domain::time::UtcMillis;
use kotev_readiness::Rail;
use kotev_store::Store;
use kotev_sync::FolderTransport;
use kotev_sync::directory::OrgDirectory;
use kotev_sync::folder::{NO_ACCESS, NOT_PLAIN, OBJECT_TOO_LARGE};
use kotev_sync::round::{EPOCH_CONTESTED, KEY_NOT_COMMITTED, Recovered, TAKE_OVER_UNSEALABLE};
use kotev_testkit::fakes::{ManualClock, MemoryOwnHistory, SeqIds};
use kotev_testkit::fixtures::{id, sha, text};
use tempfile::TempDir;

const HONEST: &str = "the honest Authority's";
const THIEFS: &str = "THE THIEF'S";

fn later(team: &Team, minutes: i64) -> UtcMillis {
    UtcMillis::new(team.world.now.get() + minutes * 60_000).unwrap()
}

fn doc(n: u8) -> EventBody {
    EventBody::DocumentAdded(DocumentAdded {
        doc_id: id(7_200_000 + u64::from(n)),
        file_name: text("Annex.pdf"),
        sha256: sha(90 + n),
        pages: Some(4),
        kind: DocKind::Annex,
        readability: ReadabilityReport::default(),
    })
}

/// The thief's own client on the stolen PC: the real service over a store that holds only `events`,
/// so what it writes next follows the last of them and not the stolen PC's newest event.
fn thief_client(
    wp: WorkpackId,
    me: DeviceId,
    events: Vec<RecordedEvent>,
    now: UtcMillis,
    n: u64,
) -> (Arc<Store>, WorkPackService) {
    let store = Arc::new(Store::open_in_memory(Arc::new(Sha256Digest)).unwrap());
    let deps = Deps {
        store: store.clone(),
        clock: Arc::new(ManualClock::at(now)),
        ids: Arc::new(SeqIds::from(9_000_000 + 1_000 * n)),
        names: Arc::new(Sha256Names),
        digest: Arc::new(Sha256Digest),
        readiness: Arc::new(Rail),
        policy: store.clone(),
        own_history: Arc::new(MemoryOwnHistory::default()),
    };
    let service = WorkPackService::new(deps, Bus::default());
    service.receive(wp, events).unwrap();
    service.listed(wp, me, &BTreeSet::new()).unwrap();
    (store, service)
}

/// An event as a modified client writes it: any office, links and body. Its name is still the hash
/// of what it says, because no PC opens one that is not.
fn hand_made(
    wp: WorkpackId,
    by: (DeviceId, KeyId, Role),
    after: &[EventId],
    at: UtcMillis,
    salt: u8,
    body: EventBody,
    key: Option<KeyCommitment>,
) -> RecordedEvent {
    let (device_id, author_key_id, office) = by;
    Sha256Names.name(Draft {
        workpack_id: wp,
        key_epoch: 1,
        device_id,
        payload: EventPayload {
            rules: RULES_VERSION,
            salt: Salt::from_bytes([salt; 16]),
            author_key_id,
            office,
            own_prev: None,
            after: after.iter().copied().collect(),
            written_at: at,
            order: Vec::new(),
            key_commitment: key,
            body,
        },
    })
}

/// Puts a grant under its name, in place of whatever the folder holds there.
fn swap_in(pack: &Path, transport: &FolderTransport, wp: WorkpackId, grant: &Grant) {
    let _ = std::fs::remove_file(pack.join(grant.name.as_str()));
    transport.put(wp, &grant.name, &grant.bytes).unwrap();
}

/// What the thief does with the stolen PC after the loss.
#[derive(Debug, Clone, Copy, Default)]
struct Thief {
    /// One event: a second rotation to epoch 2 that forks the spine before the honest rotation,
    /// with a name that sorts before the honest rotation's.
    forks: bool,
    /// It swaps the recovery grant of epoch 2 for one of its own key, which the stolen Authority
    /// device may still sign.
    swaps_the_recovery_grant: bool,
}

struct Scene {
    dir: TempDir,
    transport: Arc<FolderTransport>,
    team: Team,
    thief: Peer,
    wp: WorkpackId,
    /// What the Authority's PC held right before its rotation.
    before_the_rotation: Vec<RecordedEvent>,
    honest_rotation: EventId,
    /// The lost PC's last event before the loss.
    last_before_the_loss: EventId,
    honest_key: KeyCommitment,
    thiefs_key: Option<ContentKey>,
    thiefs_rotation: Option<EventId>,
    lost_at: UtcMillis,
}

impl Scene {
    fn pack(&self) -> PathBuf {
        self.dir.path().join(self.wp.to_string())
    }

    fn team_keys(&self) -> [KeyId; 3] {
        [self.team.world.bid_manager, self.team.world.hse_lead, self.team.world.finance_lead]
    }

    /// Whose key of epoch 2 a PC holds.
    fn whose(&self, pc: &Peer) -> &'static str {
        let held = pc.store.load(ContentKeyId { workpack_id: self.wp, epoch: 2 }).unwrap().map(|key| key.commitment());
        match held {
            None => "none",
            Some(key) if key == self.honest_key => HONEST,
            Some(key) if Some(key) == self.thiefs_key.as_ref().map(ContentKey::commitment) => THIEFS,
            Some(_) => "another",
        }
    }

    fn first_key(&self) -> ContentKey {
        self.thief.store.load(ContentKeyId { workpack_id: self.wp, epoch: 1 }).unwrap().unwrap()
    }

    fn put_sealed(&self, event: &RecordedEvent, by: &DeviceIdentity) {
        let sealed = envelope::seal(event, &self.first_key(), by, self.team.entropy.as_ref()).unwrap();
        self.transport.put(self.wp, &ObjectName::event(event.meta.event_id), &sealed).unwrap();
    }

    /// Before the re-pin the thief, whose stolen PC still holds the pinned Authority key, signs a
    /// directory that lists PCs of its own, and every team PC takes it on its next pull.
    fn thief_lists(&mut self, puppets: &[(DeviceId, KeyId, Role, DeviceStatus)]) -> Vec<DeviceIdentity> {
        let mut listed = self.team.listed.clone();
        listed.serial += 1;
        let made: Vec<DeviceIdentity> = puppets
            .iter()
            .map(|(device, ..)| DeviceIdentity::generate(*device, self.team.entropy.as_ref()).unwrap())
            .collect();
        for (puppet, (_, key_id, role, status)) in made.iter().zip(puppets) {
            let device = puppet.public().unwrap();
            listed.devices.push(DirectoryEntry { device, key_id: *key_id, role: *role, status: *status });
        }
        let signed = directory::sign(&listed, &self.thief.identity, Package::Extended).unwrap();
        self.transport.put(self.wp, &ObjectName::directory(listed.serial), &signed).unwrap();
        // The successor's directory takes the next serial. An entry stays once listed, so that
        // directory lists the thief's PCs too, as inactive: nobody on the team knows them.
        for entry in listed.devices.iter_mut().skip(self.team.listed.devices.len()) {
            entry.status = DeviceStatus::Inactive;
        }
        self.team.listed = listed;
        made
    }

    fn team_pulls(&self, times: usize) {
        for _ in 0..times {
            for key in self.team_keys() {
                self.team.peer(key).pull(self.wp);
            }
        }
    }
}

/// Before the loss the honest Authority rotates the tender's key to epoch 2 (UC-16) and the bid
/// manager writes a document under it. With `wrote_on`, the Authority then writes one more event
/// under the new key. Its PC is stolen at minute 20, and from minute 30 the thief acts.
fn lost(thief_does: Thief, wrote_on: bool) -> Scene {
    let (dir, transport) = shared_folder();
    let world = scripted();
    let mut team = team_on(world.clone(), &transport);
    team.replay(&world.events);
    let wp = team.workpack_id();
    let (authority, bm) = (team.world.authority, team.world.bid_manager);
    let epoch_2 = ContentKeyId { workpack_id: wp, epoch: 2 };

    team.set_clocks(later(&team, 10));
    team.write(authority, EventBody::CriticalFlagSet(CriticalFlagSet { critical: true }));
    team.round(authority);
    let before_the_rotation = team.peer(authority).store.events(wp).unwrap();
    team.set_clocks(later(&team, 12));
    let honest_rotation = {
        let a = team.peer(authority);
        a.sync.rotate_key(wp, &a.actor(), BTreeSet::new()).unwrap()
    };
    for (key, report) in team.round(authority) {
        assert!(report.refused.is_empty(), "{key}: {report:?}");
        assert!(team.peer(key).holds_key(wp, 2), "{key}: control, every team PC took the honest key of epoch 2");
    }
    let honest_key = team.peer(bm).store.load(epoch_2).unwrap().unwrap().commitment();
    team.set_clocks(later(&team, 14));
    team.write(bm, doc(1));
    team.round(bm);
    let mut last_before_the_loss = honest_rotation;
    if wrote_on {
        team.set_clocks(later(&team, 16));
        last_before_the_loss = team.write(authority, EventBody::CriticalFlagSet(CriticalFlagSet { critical: false }));
        team.round(authority);
    }
    let lost_at = later(&team, 20);
    team.set_clocks(later(&team, 30));
    let thief = team.peers.remove(&authority).unwrap();
    let mut s = Scene {
        dir,
        transport,
        team,
        thief,
        wp,
        before_the_rotation,
        honest_rotation,
        last_before_the_loss,
        honest_key,
        thiefs_key: None,
        thiefs_rotation: None,
        lost_at,
    };

    if thief_does.forks || thief_does.swaps_the_recovery_grant {
        let first_key = s.first_key();
        let thief_directory = s.thief.org.current().unwrap();
        let (event, own_key) = (0..64)
            .find_map(|n| {
                let (store, service) =
                    thief_client(wp, s.thief.device_id(), s.before_the_rotation.clone(), later(&s.team, 30), n);
                let made =
                    rotation::rotate(&first_key, 2, &thief_directory, BTreeSet::new(), &SeededEntropy::new(500 + n))
                        .unwrap();
                let name = service.rotate(wp, &s.thief.actor(), made.event, made.next_key.commitment()).unwrap();
                let event = store.events(wp).unwrap().into_iter().find(|e| e.meta.event_id == name).unwrap();
                (name < honest_rotation).then_some((event, made.next_key))
            })
            .expect("one of 64 names sorts before the honest rotation's");
        if thief_does.forks {
            s.put_sealed(&event, &s.thief.identity);
            s.thiefs_rotation = Some(event.meta.event_id);
        }
        if thief_does.swaps_the_recovery_grant {
            let to = thief_directory.recovery_public();
            let own = grant::issue(&own_key, GrantTo::Recovery(&to), &s.thief.identity, None, s.team.entropy.as_ref());
            swap_in(&s.pack(), &s.transport, wp, &own.unwrap());
        }
        s.thiefs_key = Some(own_key);
        s.team_pulls(1);
    }
    s
}

/// The first steps of the UC-13 ceremony: a new PC for the Authority key, its directory, a re-pin
/// on every team PC, then two shares of the kit.
struct Ceremony {
    successor: Peer,
    recovery: RecoveryKey,
    /// What the two shares gave back on the new PC.
    recovered: Recovered,
}

fn new_pc(team: &mut Team, thief: DeviceId) -> Ceremony {
    let wp = team.workpack_id();
    let (authority, bm, hse, fin) =
        (team.world.authority, team.world.bid_manager, team.world.hse_lead, team.world.finance_lead);
    let old_key = team.peer(bm).store.pinned().unwrap().unwrap().authority;
    let old_directory: VerifiedDirectory = directory::verify(&team.signed, &old_key, 0).unwrap();
    let successor = team.new_pc(authority, id(301));
    team.deactivate(thief);
    team.listed.devices.push(DirectoryEntry {
        device: successor.identity.public().unwrap(),
        key_id: authority,
        role: Role::Authority,
        status: DeviceStatus::Active,
    });
    team.listed.serial += 1;
    team.signed = directory::sign(&team.listed, &successor.identity, Package::Core).unwrap();
    team.enrol(&successor);
    let code = team.authority_code();
    for key in [bm, hse, fin] {
        team.peer(key).org.enrol(&team.signed, &code, RePin::Confirmed).unwrap();
    }
    let recovery = RecoveryKey::recover_listed(&team.kit[0], &team.kit[2], &old_directory.recovery_public()).unwrap();
    let recovered = successor.sync.recover_keys(wp, &recovery, &old_directory).unwrap();
    successor.clock.set(later(team, 40));
    team.set_clocks(later(team, 40));
    successor.pull(wp);
    Ceremony { successor, recovery, recovered }
}

impl Ceremony {
    /// The take-over the bid manager's PC, which synced before the loss, proposes. Its pull is the
    /// first sync of a team PC after the re-pin.
    fn proposed(&self, s: &Scene) -> TakeOver {
        let bm = s.team.peer(s.team.world.bid_manager);
        let proposal = bm.sync.take_over_proposal(s.wp, s.thief.device_id(), s.lost_at, self.successor.device_id());
        let TakeOverProposal { keep, removed, review } = proposal.unwrap();
        let from = self.successor.fold(s.wp).sequencer.unwrap();
        TakeOver { from, keep: keep.known().unwrap(), removed: removed.into_iter().chain(review).collect() }
    }

    fn take_over(&self, wp: WorkpackId, body: TakeOver) -> Result<EventId, AppError> {
        self.successor.sync.take_over_removing(wp, &self.successor.actor(), body, &self.recovery)
    }

    /// The key the recovery slot of `epoch` gives back with the two shares.
    fn recovery_slot(&self, s: &Scene, epoch: u32) -> Option<KeyCommitment> {
        let name = ObjectName::recovery_grant(epoch);
        let bytes = s.transport.get(s.wp, &name).ok()?;
        let directory = self.successor.org.current().unwrap();
        let opened = grant::accept_with_recovery(&bytes, &name, s.wp, &directory, &self.recovery);
        opened.ok().map(|(key, _)| key.commitment())
    }

    fn sync_all(&self, s: &Scene) {
        for _ in 0..2 {
            s.team_pulls(1);
            self.successor.pull(s.wp);
            let _ = self.successor.sync.push();
        }
    }

    /// The rest of the ceremony after the take-over: the new PC uploads it, rotates the thief out,
    /// and the bid manager writes a document under the new key.
    fn finish(&self, s: &Scene) -> End {
        let wp = s.wp;
        let bm = s.team.world.bid_manager;
        assert_eq!(self.successor.sync.push().stopped, None, "the new PC uploads its take-over");
        self.sync_all(s);
        let rotation = self.successor.sync.rotate_key(wp, &self.successor.actor(), [s.thief.device_id()].into());
        let _ = self.successor.sync.push();
        self.sync_all(s);
        s.team.set_clocks(later(&s.team, 70));
        self.successor.clock.set(later(&s.team, 70));
        let later_document = s.team.write(bm, doc(2));
        assert_eq!(s.team.peer(bm).sync.push().stopped, None);
        self.sync_all(s);
        s.thief.pull(wp);
        let read = |pc: &Peer| pc.store.events(wp).unwrap().iter().any(|e| e.meta.event_id == later_document);
        let team_pcs = s
            .team_keys()
            .into_iter()
            .map(|key| {
                let epoch = s.team.fold(key).state.tender.unwrap().key_epoch;
                (epoch, s.team.peer(key).holds_key(wp, epoch), s.whose(s.team.peer(key)))
            })
            .collect();
        let successor = self.successor.fold(wp);
        End {
            rotation,
            team_pcs,
            successor_epoch: successor.state.tender.as_ref().unwrap().key_epoch,
            successor_read: read(&self.successor),
            successor_counts: successor.applied().any(|e| e == later_document),
            thief_read: read(&s.thief),
        }
    }
}

/// How the ceremony ended.
#[derive(Debug)]
struct End {
    rotation: Result<EventId, AppError>,
    /// Each team PC: the tender's key epoch in its fold, whether it holds that key, and whose key
    /// of epoch 2 it holds.
    team_pcs: Vec<(u32, bool, &'static str)>,
    successor_epoch: u32,
    /// Whether the PC read the document the bid manager wrote after the new PC's rotation.
    successor_read: bool,
    /// Whether the new PC's fold counts that document, which waits while its past is not held.
    successor_counts: bool,
    thief_read: bool,
}

impl End {
    /// The new PC rotated to epoch 3, every team PC follows with the honest key of epoch 2 still in
    /// its vault, the new PC counts what the team writes next, and only the stolen PC cannot read it.
    fn assert_the_team_is_whole(&self) {
        self.assert_the_team_follows();
        assert!(self.successor_counts, "the new PC's fold does not count what the team writes afterwards: {self:?}");
    }

    /// All [`Self::assert_the_team_is_whole`] asks but that the new PC's fold counts the document.
    fn assert_the_team_follows(&self) {
        assert!(self.rotation.is_ok(), "the new PC cannot rotate the thief out: {self:?}");
        assert_eq!(self.successor_epoch, 3, "{self:?}");
        assert_eq!(self.team_pcs, vec![(3, true, HONEST); 3], "a team PC does not follow the new PC's rotation");
        assert!(self.successor_read, "the new PC cannot open what the team writes afterwards");
        assert!(!self.thief_read, "the stolen PC opened what the team wrote after the ceremony");
    }
}

/// Finding 1, control: with no event of the thief, two shares give back both keys. The take-over
/// leaves the recovery grant of the right key where it is, so the kit gives it back at once.
#[test]
fn r53_f1_control_without_the_thiefs_event_the_ceremony_recovers_both_keys_and_rotates() {
    let mut s = lost(Thief::default(), false);
    let c = new_pc(&mut s.team, s.thief.device_id());
    assert_eq!((c.recovered.epochs.clone(), c.recovered.refused.clone()), (vec![1, 2], Vec::new()));
    let body = c.proposed(&s);
    assert_eq!(body.keep, Some(s.honest_rotation), "control: the team PC proposes the lost PC's last event");
    c.take_over(s.wp, body).unwrap();
    assert_eq!(c.recovery_slot(&s, 2), Some(s.honest_key), "the take-over set aside a recovery grant of the right key");
    c.finish(&s).assert_the_team_is_whole();
}

/// Finding 1. One event the thief writes after the loss, a second rotation to epoch 2 that forks
/// the spine before the honest one and sorts first, made the new PC count the thief's rotation and
/// refuse the honest key for good. Now the epoch is contested: the new PC keeps no key of it and
/// says so, and its take-over, which cuts the thief's rotation, takes the honest key a team PC
/// granted it. No second run of the recovery is needed.
#[test]
fn r53_f1_a_forked_rotation_of_the_thief_is_settled_by_the_take_over_which_takes_the_honest_key() {
    let mut s = lost(Thief { forks: true, ..Thief::default() }, false);
    let wp = s.wp;
    let c = new_pc(&mut s.team, s.thief.device_id());
    assert_eq!(c.recovered.epochs, vec![1]);
    assert_eq!(c.recovered.refused, vec![(ObjectName::recovery_grant(2), EPOCH_CONTESTED)], "the contest is reported");
    assert_eq!(s.whose(&c.successor), "none");

    let body = c.proposed(&s);
    assert_eq!(body.keep, Some(s.honest_rotation), "control: the team PC proposes the lost PC's last event");
    let own_slot = ObjectName::key_grant(2, c.successor.device_id());
    let pulled = c.successor.pull(wp);
    assert!(
        pulled.refused.contains(&(own_slot.clone(), EPOCH_CONTESTED)),
        "the grant a team PC made to the new PC waits, and the pull says why: {pulled:?}"
    );
    assert!(s.transport.list(wp).unwrap().contains(&own_slot), "and it is not set aside");
    assert_eq!(s.whose(&c.successor), "none", "a pull keeps no key of a contested epoch");

    let take_over = c.take_over(wp, body);
    assert!(take_over.is_ok(), "the take-over that keeps the honest state is refused: {take_over:?}");
    assert_eq!(s.whose(&c.successor), HONEST);
    c.finish(&s).assert_the_team_is_whole();
}

/// R3, the write. The store fails to write the take-over after the round kept the key it is sealed
/// under. Nothing is written and the new PC keeps no key for it: a step of the ceremony that fails
/// changes nothing. The same take-over then goes through.
#[test]
fn r53_f1_a_take_over_the_store_fails_to_write_leaves_no_key_behind() {
    let mut s = lost(Thief { forks: true, ..Thief::default() }, false);
    let wp = s.wp;
    let c = new_pc(&mut s.team, s.thief.device_id());
    let body = c.proposed(&s);
    c.successor.pull(wp);
    c.successor.events.fail_commits.store(1, Ordering::SeqCst);
    assert_eq!(c.take_over(wp, body.clone()), Err(DISK_FULL.into()), "control: the store fails the take-over");
    assert!(c.successor.queued().is_empty(), "nothing is written");
    assert_eq!(s.whose(&c.successor), "none", "a take-over that was not written left its key behind");

    let take_over = c.take_over(wp, body);
    assert!(take_over.is_ok(), "the take-over once the store writes again: {take_over:?}");
    assert_eq!(s.whose(&c.successor), HONEST);
}

/// R3, the last epoch. After the loss the thief rotates to the last epoch an integer holds, under
/// a key of its own that it grants to the recovery slot, so two shares give the new PC that key. A
/// person overrides the proposal and keeps that rotation. No rotation could follow it, so the
/// take-over is refused and nothing is written, though the new PC holds the key to seal it.
#[test]
fn r53_f1_a_take_over_that_keeps_the_last_epoch_is_refused_though_the_new_pc_holds_its_key() {
    let mut s = lost(Thief::default(), false);
    let wp = s.wp;
    let current = s.thief.store.load(ContentKeyId { workpack_id: wp, epoch: 2 }).unwrap().unwrap();
    let directory = s.thief.org.current().unwrap();
    let made = rotation::rotate(&current, u32::MAX, &directory, BTreeSet::new(), &SeededEntropy::new(700)).unwrap();
    let burned = s.thief.service.rotate(wp, &s.thief.actor(), made.event, made.next_key.commitment()).unwrap();
    let event = s.thief.store.events(wp).unwrap().into_iter().find(|e| e.meta.event_id == burned).unwrap();
    let sealed = envelope::seal(&event, &current, &s.thief.identity, s.team.entropy.as_ref()).unwrap();
    s.transport.put(wp, &ObjectName::event(burned), &sealed).unwrap();
    let to = directory.recovery_public();
    let own = grant::issue(&made.next_key, GrantTo::Recovery(&to), &s.thief.identity, None, s.team.entropy.as_ref());
    let own = own.unwrap();
    s.transport.put(wp, &own.name, &own.bytes).unwrap();
    s.team_pulls(1);

    let c = new_pc(&mut s.team, s.thief.device_id());
    assert!(c.successor.holds_key(wp, u32::MAX), "control: the new PC recovered the key: {:?}", c.recovered);
    let from = c.successor.fold(wp).sequencer.unwrap();
    let body = TakeOver { from, keep: Some(burned), removed: BTreeSet::from([s.thief.device_id()]) };
    assert_eq!(c.take_over(wp, body), Err(TAKE_OVER_UNSEALABLE.into()));
    assert!(c.successor.queued().is_empty(), "nothing is written");
}

/// Finding 1. The thief also swaps the recovery grant of epoch 2 for one of its own key. The new PC
/// kept that key, because its fold counted the thief's rotation. It never does now, at any step,
/// and after the take-over the swapped grant is set aside and the new PC fills the slot again.
#[test]
fn r53_f1_the_new_pc_never_keeps_the_key_of_the_thiefs_forked_rotation() {
    let mut s = lost(Thief { forks: true, swaps_the_recovery_grant: true }, false);
    let wp = s.wp;
    let c = new_pc(&mut s.team, s.thief.device_id());
    assert_eq!(s.whose(&c.successor), "none", "the new PC kept a key after the recovery: {:?}", c.recovered);
    assert_eq!(c.recovered.refused, vec![(ObjectName::recovery_grant(2), EPOCH_CONTESTED)]);
    assert_eq!(
        c.recovery_slot(&s, 2),
        s.thiefs_key.as_ref().map(ContentKey::commitment),
        "control: the recovery slot of epoch 2 holds the thief's key"
    );

    let body = c.proposed(&s);
    c.successor.pull(wp);
    assert_eq!(s.whose(&c.successor), "none");
    let take_over = c.take_over(wp, body);
    assert!(take_over.is_ok(), "the take-over that keeps the honest state is refused: {take_over:?}");
    assert_eq!(s.whose(&c.successor), HONEST);
    let end = c.finish(&s);
    assert_eq!(s.whose(&c.successor), HONEST);
    end.assert_the_team_is_whole();
    assert_eq!(c.recovery_slot(&s, 2), Some(s.honest_key), "the kit gives back the thief's key of epoch 2, or none");
}

/// Finding 1, the end state with no usable grant. The thief deletes the grant a team PC made to
/// the new PC, so the only key of epoch 2 the new PC can reach is the thief's, in the recovery
/// slot. The take-over is refused and nothing is written. The next sync of a team PC grants the
/// key again, and the same take-over then goes through.
#[test]
fn r53_f1_with_no_key_the_surviving_rotation_commits_to_the_take_over_is_refused_and_nothing_is_written() {
    let mut s = lost(Thief { forks: true, swaps_the_recovery_grant: true }, false);
    let wp = s.wp;
    let c = new_pc(&mut s.team, s.thief.device_id());
    let body = c.proposed(&s);
    let own_slot = ObjectName::key_grant(2, c.successor.device_id());
    assert!(
        s.transport.list(wp).unwrap().contains(&own_slot),
        "control: a team PC that holds the key grants it to the new Authority PC"
    );
    std::fs::remove_file(s.pack().join(own_slot.as_str())).unwrap();

    let held_before = c.successor.store.events(wp).unwrap().len();
    assert_eq!(c.take_over(wp, body.clone()), Err(TAKE_OVER_UNSEALABLE.into()));
    assert!(c.successor.queued().is_empty(), "nothing is written");
    assert_eq!(c.successor.store.events(wp).unwrap().len(), held_before, "and no event is stored");
    assert_eq!(s.whose(&c.successor), "none", "and no key is kept");

    s.team.peer(s.team.world.bid_manager).pull(wp);
    let take_over = c.take_over(wp, body);
    assert!(take_over.is_ok(), "the take-over after a team PC granted the key again: {take_over:?}");
    assert_eq!(s.whose(&c.successor), HONEST);
    c.finish(&s).assert_the_team_is_whole();
}

/// Finding 1 without the fork. ADR-0048 already refused the swapped recovery grant, because the
/// one rotation of epoch 2 does not commit to it. That left the new PC with no key of epoch 2 and a
/// take-over it could not seal. Now a team PC grants the key to the new PC, whose pull takes it. The
/// next pull finds that nothing contests that key, so the new PC, which is the Authority's now,
/// makes the grant in the recovery slot anew (ADR-0085).
#[test]
fn r53_f1_without_the_fork_the_thiefs_recovery_grant_is_refused_then_granted_again() {
    let mut s = lost(Thief { swaps_the_recovery_grant: true, ..Thief::default() }, false);
    let wp = s.wp;
    let c = new_pc(&mut s.team, s.thief.device_id());
    assert_eq!(c.recovered.epochs, vec![1]);
    assert_eq!(c.recovered.refused, vec![(ObjectName::recovery_grant(2), KEY_NOT_COMMITTED)]);
    assert_eq!(s.whose(&c.successor), "none");

    let body = c.proposed(&s);
    c.successor.pull(wp);
    assert_eq!(s.whose(&c.successor), HONEST, "the new PC's pull takes the key a team PC granted it");
    c.take_over(wp, body).unwrap();
    c.finish(&s).assert_the_team_is_whole();
    assert_eq!(c.recovery_slot(&s, 2), Some(s.honest_key), "the new Authority PC grants the recovery slot again");
}

/// While two rotations contest an epoch, the grant that the lost PC made can be the one of the right
/// key. A new PC that holds the other key leaves it for the take-over.
#[test]
fn adr_0085_a_new_pc_that_holds_the_thiefs_key_leaves_the_recovery_grant_of_the_honest_one() {
    let mut s = lost(Thief { forks: true, ..Thief::default() }, false);
    let granted_under = s.team.peer(s.team.world.bid_manager).org.current().unwrap();
    let c = new_pc(&mut s.team, s.thief.device_id());
    c.successor.store.store(s.thiefs_key.as_ref().unwrap()).unwrap();
    assert_eq!(s.whose(&c.successor), THIEFS);
    let again = c.successor.sync.recover_keys(s.wp, &c.recovery, &granted_under).unwrap();
    let contest = vec![(ObjectName::recovery_grant(2), EPOCH_CONTESTED)];
    assert_eq!((again.epochs, again.refused), (vec![1], contest), "nor does holding it say that the key is back");
    c.successor.pull(s.wp);
    c.successor.pull(s.wp);
    assert_eq!(c.recovery_slot(&s, 2), Some(s.honest_key));
}

/// Finding 1, where the lost PC wrote on under the new key after its rotation, as an Authority
/// does for months. The event to keep is sealed under the contested epoch, so the new PC cannot
/// open it with a key in its vault, and someone who can write the shared folder deleted the grant
/// a team PC made to the new PC. The take-over opens the event with the key of the recovery
/// grant, held in memory only until the surviving rotation is known to commit to it.
#[test]
fn r53_f1_the_take_over_keeps_what_the_lost_pc_wrote_under_the_contested_key() {
    let mut s = lost(Thief { forks: true, ..Thief::default() }, true);
    let wp = s.wp;
    let c = new_pc(&mut s.team, s.thief.device_id());
    assert_eq!(s.whose(&c.successor), "none");
    let body = c.proposed(&s);
    assert_eq!(body.keep, Some(s.last_before_the_loss), "control: the event to keep is sealed under epoch 2");
    assert_ne!(s.last_before_the_loss, s.honest_rotation);
    let own_slot = ObjectName::key_grant(2, c.successor.device_id());
    std::fs::remove_file(s.pack().join(own_slot.as_str())).unwrap();
    c.successor.pull(wp);
    let held = |pc: &Peer| pc.store.events(wp).unwrap().iter().any(|e| e.meta.event_id == s.last_before_the_loss);
    assert!(!held(&c.successor), "control: the new PC cannot open the event to keep");

    let take_over = c.take_over(wp, body);
    assert!(take_over.is_ok(), "the take-over that keeps the lost PC's last event is refused: {take_over:?}");
    assert_eq!(s.whose(&c.successor), HONEST);
    c.finish(&s).assert_the_team_is_whole();
    let fold = c.successor.fold(wp);
    assert!(fold.applied().any(|e| e == s.last_before_the_loss), "what the lost PC wrote after its rotation counts");
    assert!(fold.removed.contains(&s.thiefs_rotation.unwrap()), "and the thief's rotation is cut");
}

/// Who writes a second rotation to the epoch the Authority's rotation names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Second {
    /// The bid manager's PC, which never held the sequencer role, after it synced the Authority's
    /// rotation.
    Member,
    /// The same, when the Authority's rotation removed that PC.
    RemovedMember,
    /// The Authority's former PC, listed as inactive, after the event before the Authority's
    /// rotation. It holds the Authority's office but is not the sequencer, and its rotation lies on
    /// no branch of a fork.
    FormerAuthorityPc,
}

/// How a fold judged an event, `None` when it left the event out as removed.
type Verdict = Option<Result<(), DomainError>>;

/// The Authority's PC rotates the tender's key to epoch 2, and `second` writes another rotation
/// to epoch 2 by hand. With `the_spine_forks` the Authority's PC also wrote a flag beside its
/// rotation, as a PC restored from a backup does, so the spine forks there. Returns what the HSE
/// lead's PC, which syncs next, refused, how its fold judged the second rotation (`None` when it
/// left it out as removed), and whether it holds the key of epoch 2.
fn a_second_rotation_beside_the_authoritys(
    the_spine_forks: bool,
    second: Second,
) -> (Vec<(ObjectName, PortError)>, Verdict, bool) {
    let (_dir, transport) = shared_folder();
    let world = scripted();
    let mut team = team_on(world.clone(), &transport);
    team.replay(&world.events);
    let wp = team.workpack_id();
    let (authority, bm, hse) = (team.world.authority, team.world.bid_manager, team.world.hse_lead);
    let former = DeviceIdentity::generate(id(302), team.entropy.as_ref()).unwrap();
    let member_pc = team.peer(bm).device_id();
    let removed = match second {
        Second::Member => BTreeSet::new(),
        Second::RemovedMember => {
            team.deactivate(member_pc);
            BTreeSet::from([member_pc])
        }
        Second::FormerAuthorityPc => {
            let device = former.public().unwrap();
            let status = DeviceStatus::Inactive;
            team.listed.devices.push(DirectoryEntry { device, key_id: authority, role: Role::Authority, status });
            BTreeSet::new()
        }
    };
    if second != Second::Member {
        team.sign_directory();
    }
    team.set_clocks(later(&team, 10));
    let a = team.peer(authority);
    let before = a.store.events(wp).unwrap();
    let rotation = a.sync.rotate_key(wp, &a.actor(), removed).unwrap();
    assert_eq!(a.sync.push().stopped, None);
    let member = team.peer(bm);
    let first_key = member.store.load(ContentKeyId { workpack_id: wp, epoch: 1 }).unwrap().unwrap();
    if the_spine_forks {
        // A name that sorts after the rotation's, so a fold that no PC's events decide picks the rotation.
        let flag = (0..64)
            .find_map(|n| {
                let (store, service) = thief_client(wp, a.device_id(), before.clone(), later(&team, 11), n);
                let flagged = EventBody::CriticalFlagSet(CriticalFlagSet { critical: true });
                let name = service.execute(wp, &a.actor(), flagged).unwrap();
                let event = store.events(wp).unwrap().into_iter().find(|e| e.meta.event_id == name).unwrap();
                (name > rotation).then_some(event)
            })
            .expect("one of 64 names sorts after the rotation's");
        let sealed = envelope::seal(&flag, &first_key, &a.identity, team.entropy.as_ref()).unwrap();
        transport.put(wp, &ObjectName::event(flag.meta.event_id), &sealed).unwrap();
    }

    member.pull(wp);
    let own_making =
        rotation::rotate(&first_key, 2, &member.org.current().unwrap(), BTreeSet::new(), &SeededEntropy::new(9))
            .unwrap()
            .next_key;
    let rotated = EventBody::KeyEpochRotated(KeyEpochRotated { new_epoch: 2, removed: BTreeSet::new() });
    let (by, after, signer) = match second {
        Second::FormerAuthorityPc => {
            ((former.device_id(), authority, Role::Authority), vec![before.last().unwrap().meta.event_id], &former)
        }
        Second::Member | Second::RemovedMember => {
            let heads = member.fold(wp).heads.into_iter().collect();
            ((member.device_id(), member.key_id, Role::BidManager), heads, &*member.identity)
        }
    };
    let forged = hand_made(wp, by, &after, later(&team, 12), 8, rotated, Some(own_making.commitment()));
    let sealed = envelope::seal(&forged, &first_key, signer, team.entropy.as_ref()).unwrap();
    transport.put(wp, &ObjectName::event(forged.meta.event_id), &sealed).unwrap();

    let report = team.peer(hse).pull(wp);
    let fold = team.fold(hse);
    assert_eq!(!fold.reports.anchor_forked.is_empty(), the_spine_forks, "control: the fork the fold reports");
    let judged = fold.verdict(forged.meta.event_id).map(|judged| judged.verdict.clone());
    (report.refused, judged, team.peer(hse).holds_key(wp, 2))
}

/// R2's other side: a rotation refused for another reason contests nothing. A PC that syncs the
/// Authority's rotation and a member's rotation to the same epoch takes the Authority's key at once.
#[test]
fn r53_f1_a_rotation_from_a_pc_that_never_held_the_sequencer_role_contests_no_epoch() {
    let (refused, judged, holds_the_key) = a_second_rotation_beside_the_authoritys(false, Second::Member);
    assert_eq!(judged, Some(Err(DomainError::NotAllowed)), "control: the member's rotation is held and refused");
    assert_eq!(refused, Vec::new());
    assert!(holds_the_key, "a member's rotation kept a PC from the key of the Authority's epoch");
}

/// The same where it could matter: the spine is forked, and the member's rotation is written on a
/// branch of the fork. It still contests nothing.
#[test]
fn r53_f1_a_members_rotation_on_a_branch_of_a_forked_spine_contests_no_epoch() {
    let (refused, judged, holds_the_key) = a_second_rotation_beside_the_authoritys(true, Second::Member);
    assert_eq!(judged, Some(Err(DomainError::NotAllowed)), "control: the member's rotation is held and refused");
    assert_eq!(refused, Vec::new());
    assert!(holds_the_key, "a member's rotation on a branch kept a PC from the key of the Authority's epoch");
}

/// The same when the Authority's rotation removed the member's PC, so the fold leaves the member's
/// rotation out as removed. Only a rotation of the Authority's office stands when it is removed.
#[test]
fn r53_f1_a_removed_members_rotation_on_a_branch_of_a_forked_spine_contests_no_epoch() {
    let (refused, judged, holds_the_key) = a_second_rotation_beside_the_authoritys(true, Second::RemovedMember);
    assert_eq!(judged, None, "control: the fold leaves the removed member's rotation out");
    assert_eq!(refused, Vec::new());
    assert!(holds_the_key, "a removed member's rotation kept a PC from the key of the Authority's epoch");
}

/// The Authority's former PC, listed as inactive, writes a rotation beside the event before the
/// Authority's rotation, while the spine forks at that event. The fold refuses it as not from the
/// sequencer, but it lies on no branch of the fork, so it could never count and contests nothing.
#[test]
fn r53_f1_a_rotation_of_the_authoritys_former_pc_off_the_branches_of_a_fork_contests_no_epoch() {
    let (refused, judged, holds_the_key) = a_second_rotation_beside_the_authoritys(true, Second::FormerAuthorityPc);
    assert_eq!(judged, Some(Err(DomainError::NotSequencer)), "control: the former PC's rotation is refused");
    assert_eq!(refused, Vec::new());
    assert!(holds_the_key, "the former Authority PC's rotation kept a PC from the key of the Authority's epoch");
}

/// Finding 2. The honest Authority rotated before its PC was stolen and wrote on under epoch 2.
/// After the loss someone who can write the shared folder deletes the recovery grant of epoch 2.
/// Only the Authority's PC granted a later epoch, and that PC is lost, so the new PC never held the
/// key. Two shares still give back epoch 1 only. The key now comes from a team PC, which grants
/// what it holds to the Authority's PC, and the new PC then fills the recovery slot again.
#[test]
fn r53_f2_a_recovery_grant_deleted_after_the_loss_is_made_up_by_a_team_pcs_grant_to_the_new_pc() {
    let mut s = lost(Thief::default(), true);
    let wp = s.wp;
    let slot = ObjectName::recovery_grant(2);
    assert!(s.transport.list(wp).unwrap().contains(&slot), "control: the honest rotation granted the recovery slot");
    std::fs::remove_file(s.pack().join(slot.as_str())).unwrap();
    s.team_pulls(1);
    assert!(!s.transport.list(wp).unwrap().contains(&slot), "no PC that is not the Authority's fills a recovery slot");

    let c = new_pc(&mut s.team, s.thief.device_id());
    assert_eq!(c.recovered.epochs, vec![1], "the kit alone gives back what its slots hold");
    assert!(!c.successor.holds_key(wp, 2));
    let body = c.proposed(&s);
    assert_eq!(body.keep, Some(s.last_before_the_loss));
    let own_slot = ObjectName::key_grant(2, c.successor.device_id());
    let granted = s.transport.get(wp, &own_slot).and_then(|bytes| {
        grant::verify(&bytes, &own_slot, wp, &c.successor.org.current().unwrap()).map(|signed| signed.granted_by)
    });
    assert_eq!(
        granted,
        Ok(s.team.peer(s.team.world.bid_manager).device_id()),
        "the first team PC to sync after the re-pin grants the key to the new Authority PC"
    );

    let pulled = c.successor.pull(wp);
    assert_eq!(pulled.refused, Vec::new());
    assert_eq!(s.whose(&c.successor), HONEST, "the new PC does not hold epoch 2 after a team PC synced");
    let take_over = c.take_over(wp, body);
    assert!(take_over.is_ok(), "the take-over that keeps the honest state is refused: {take_over:?}");
    assert!(c.successor.fold(wp).applied().any(|e| e == s.last_before_the_loss));
    c.successor.pull(wp);
    assert_eq!(c.recovery_slot(&s, 2), Some(s.honest_key), "the new Authority PC grants the recovery slot again");
    c.finish(&s).assert_the_team_is_whole();
}

/// Finding 2, the limit of the new rule. A PC that is not the Authority's grants a later key to
/// the Authority's PC and to nobody else. Its directory can be an older one: here someone who can
/// write the folder deleted the directory that lists the finance lead's PC as inactive. A PC that
/// granted to every active PC of its own directory would hand that PC the new key. The first key
/// keeps its rule: a PC that neither created the Work Pack nor is the Authority's grants it to
/// nobody, the Authority's PC included.
#[test]
fn r53_f2_a_pc_that_is_not_the_authoritys_grants_a_later_key_to_the_authoritys_pc_alone() {
    let (dir, transport) = shared_folder();
    let world = scripted();
    let mut team = team_on(world.clone(), &transport);
    team.replay(&world.events);
    let wp = team.workpack_id();
    let (authority, bm, hse, fin) =
        (team.world.authority, team.world.bid_manager, team.world.hse_lead, team.world.finance_lead);
    let pack = dir.path().join(wp.to_string());
    let slot = |key| ObjectName::key_grant(2, team.peer(key).device_id());
    let (authority_slot, bm_slot, fin_slot, recovery_slot) =
        (slot(authority), slot(bm), slot(fin), ObjectName::recovery_grant(2));

    let fin_pc = team.peer(fin).device_id();
    team.deactivate(fin_pc);
    team.sign_directory();
    team.set_clocks(later(&team, 10));
    let a = team.peer(authority);
    a.sync.rotate_key(wp, &a.actor(), BTreeSet::new()).unwrap();
    assert_eq!(a.sync.push().stopped, None);
    assert!(!transport.list(wp).unwrap().contains(&fin_slot), "control: the Authority's PC grants no inactive PC");
    std::fs::remove_file(pack.join(ObjectName::directory(team.listed.serial).as_str())).unwrap();
    let first_key_slot = ObjectName::key_grant(1, team.peer(authority).device_id());
    for name in [&authority_slot, &bm_slot, &recovery_slot, &first_key_slot] {
        std::fs::remove_file(pack.join(name.as_str())).unwrap();
    }

    for _ in 0..3 {
        team.peer(hse).pull(wp);
        team.peer(fin).pull(wp);
    }
    let holder = team.peer(hse);
    assert!(holder.holds_key(wp, 2), "control: the HSE lead's PC took the new key");
    assert!(holder.org.current().unwrap().is_active(fin_pc), "control: it still holds the older directory");
    let listed = transport.list(wp).unwrap();
    assert!(!listed.contains(&fin_slot), "a PC with an older directory granted the new key to an inactive PC");
    assert!(!team.peer(fin).holds_key(wp, 2), "the inactive PC holds the new key");
    assert!(!listed.contains(&bm_slot), "a PC that is not the Authority's filled another member's slot");
    assert!(!listed.contains(&recovery_slot), "a PC that is not the Authority's filled the recovery slot");
    assert!(
        !listed.contains(&first_key_slot),
        "a PC that neither created the Work Pack nor is the Authority's granted its first key"
    );
    let granted = transport.get(wp, &authority_slot).and_then(|bytes| {
        grant::verify(&bytes, &authority_slot, wp, &holder.org.current().unwrap()).map(|signed| signed.granted_by)
    });
    assert_eq!(granted, Ok(holder.device_id()), "a PC that holds the key grants it to the Authority's PC");

    team.peer(authority).pull(wp);
    let listed = transport.list(wp).unwrap();
    assert!(listed.contains(&bm_slot) && listed.contains(&recovery_slot), "the Authority's PC fills the others");
    assert!(listed.contains(&first_key_slot), "and its own slot of the first key");
    assert!(!listed.contains(&fin_slot));
}

/// A transport that refuses to store one name, as the hosted API answers 403 to a later-epoch
/// grant from a PC that is not the Authority's (ADR-0046).
struct Denying {
    inner: Arc<FolderTransport>,
    name: Mutex<Option<ObjectName>>,
}

const DENIED: PortError = PortError::new(PortErrorKind::Denied, "work pack server refused this device");

impl Transport for Denying {
    fn put(&self, workpack_id: WorkpackId, name: &ObjectName, bytes: &[u8]) -> PortResult<()> {
        if self.name.lock().unwrap().as_ref() == Some(name) {
            return Err(DENIED);
        }
        self.inner.put(workpack_id, name, bytes)
    }

    fn list(&self, workpack_id: WorkpackId) -> PortResult<Vec<ObjectName>> {
        self.inner.list(workpack_id)
    }

    fn get(&self, workpack_id: WorkpackId, name: &ObjectName) -> PortResult<Vec<u8>> {
        self.inner.get(workpack_id, name)
    }

    fn set_aside(&self, workpack_id: WorkpackId, name: &ObjectName, seen: &[u8]) -> PortResult<()> {
        self.inner.set_aside(workpack_id, name, seen)
    }

    fn destroy(&self, workpack_id: WorkpackId, name: &ObjectName, seen: &[u8]) -> PortResult<()> {
        self.inner.destroy(workpack_id, name, seen)
    }
}

/// Finding 2 on the hosted API, whose rule stays (ADR-0046): it stores a later-epoch grant from the
/// Authority's PC only. A team PC's grant to the Authority's PC is refused there. The refusal is
/// reported and stops neither the pull nor the next push.
#[test]
fn r53_f2_a_grant_the_work_pack_refuses_to_store_is_reported_and_does_not_stop_the_round() {
    let (dir, folder) = shared_folder();
    let world = scripted();
    let denying = Arc::new(Denying { inner: folder.clone(), name: Mutex::new(None) });
    let (hse_pc, on_the_server, shared) = (world.device(world.hse_lead), denying.clone(), folder.clone());
    let team = Team::new(world.clone(), move |identity| -> Arc<dyn Transport> {
        if identity.device_id() == hse_pc { on_the_server.clone() } else { shared.clone() }
    });
    team.replay(&world.events);
    let wp = team.workpack_id();
    let (authority, bm, hse) = (team.world.authority, team.world.bid_manager, team.world.hse_lead);
    team.set_clocks(later(&team, 10));
    let a = team.peer(authority);
    a.sync.rotate_key(wp, &a.actor(), BTreeSet::new()).unwrap();
    team.round(authority);
    let slot = ObjectName::key_grant(2, a.device_id());
    std::fs::remove_file(dir.path().join(wp.to_string()).join(slot.as_str())).unwrap();
    *denying.name.lock().unwrap() = Some(slot.clone());
    team.set_clocks(later(&team, 12));
    let written = team.write(bm, doc(3));
    assert_eq!(team.peer(bm).sync.push().stopped, None);

    let report = team.peer(hse).pull(wp);
    assert_eq!(report.refused, vec![(slot, DENIED)], "the refused grant is reported");
    assert!(report.stored.contains(&written), "the pull goes on past the refusal: {report:?}");
    team.write(hse, doc(4));
    assert_eq!(team.peer(hse).sync.push().stopped, None, "and so does the next push");
}

/// The tender as finding 3 needs it: the Authority's PC opens it, so that PC wrote the creation.
fn opened_by_the_authority() -> (TempDir, Arc<FolderTransport>, Team, RecordedEvent) {
    let (dir, transport) = shared_folder();
    let world = scripted();
    let team = team_on(world.clone(), &transport);
    let authority = team.world.authority;
    team.set_clocks(world.events[0].payload.written_at);
    team.write(authority, world.events[0].payload.body.clone());
    team.round(authority);
    team.replay(&world.events[1..]);
    let wp = team.workpack_id();
    let creation = team.peer(authority).store.events_of_type(wp, "TenderCreated").unwrap().remove(0);
    assert_eq!(creation.meta.device_id, team.peer(authority).device_id(), "control: the Authority's PC created it");
    team.set_clocks(later(&team, 10));
    team.write(authority, EventBody::CriticalFlagSet(CriticalFlagSet { critical: true }));
    team.round(authority);
    team.set_clocks(later(&team, 30));
    (dir, transport, team, creation)
}

/// Finding 3. The stolen PC created the tender. After the loss the thief seals the creation under a
/// key of its own making and swaps that copy in. Only the directory's Authority PC put back a
/// creation that does not open, and that PC is the stolen one. Every team PC that holds the
/// creation and the first key does so now, and two shares give the new PC the first key.
#[test]
fn r53_f3_a_team_pc_puts_back_the_creation_the_stolen_creating_pc_resealed() {
    let (dir, transport, mut team, creation) = opened_by_the_authority();
    let wp = team.workpack_id();
    let (authority, bm, hse, fin) =
        (team.world.authority, team.world.bid_manager, team.world.hse_lead, team.world.finance_lead);
    let thief = team.peers.remove(&authority).unwrap();
    let own_making = ContentKey::first(wp, &SeededEntropy::new(6)).unwrap();
    let copy = envelope::seal(&creation, &own_making, &thief.identity, team.entropy.as_ref()).unwrap();
    let name = ObjectName::event(creation.meta.event_id);
    std::fs::remove_file(dir.path().join(wp.to_string()).join(name.as_str())).unwrap();
    transport.put(wp, &name, &copy).unwrap();

    let first = team.peer(bm).pull(wp);
    assert!(first.put_back.contains(&name), "the first team PC to sync puts the creation back: {first:?}");
    assert_ne!(transport.get(wp, &name).unwrap(), copy, "the thief's copy still stands");
    for key in [hse, fin] {
        assert!(!team.peer(key).pull(wp).put_back.contains(&name), "{key}: the folder holds the creation again");
    }

    let c = new_pc(&mut team, thief.device_id());
    assert_eq!((c.recovered.epochs, c.recovered.refused), (vec![1], Vec::new()));
    assert!(c.successor.fold(wp).state.tender.is_some(), "the new Authority PC cannot open the tender");
}

/// R6's other side: two copies of the creation that both open with the first key do not replace
/// each other. A crash between an upload and its mark leaves such a pair.
#[test]
fn r53_f3_two_copies_of_the_creation_that_both_open_are_left_as_they_are() {
    let (dir, transport, team, creation) = opened_by_the_authority();
    let wp = team.workpack_id();
    let creator = team.peer(team.world.authority);
    let first_key = creator.store.load(ContentKeyId { workpack_id: wp, epoch: 1 }).unwrap().unwrap();
    let again = envelope::seal(&creation, &first_key, &creator.identity, team.entropy.as_ref()).unwrap();
    let name = ObjectName::event(creation.meta.event_id);
    assert_ne!(transport.get(wp, &name).unwrap(), again, "control: sealing again gives other bytes");
    std::fs::remove_file(dir.path().join(wp.to_string()).join(name.as_str())).unwrap();
    transport.put(wp, &name, &again).unwrap();

    for (key, pc) in &team.peers {
        let report = pc.pull(wp);
        assert!(!report.put_back.contains(&name), "{key} replaced a copy of the creation that opens");
        assert_eq!(report.refused, Vec::new(), "{key}");
    }
    assert_eq!(transport.get(wp, &name).unwrap(), again);
}

/// Finding 5. Someone who can write the shared folder, with no key at all, leaves one junk file
/// under a key-grant name of epoch 2 (with `gap`), in the slot of a device no PC has, so no PC sets
/// it aside. The Authority's next rotation skips epoch 2 (ADR-0044) and names epoch 3. The same
/// person then deletes the HSE lead's grant of the new key before that PC syncs. Returns the epoch
/// and whether the HSE lead's PC holds its key after three more syncs.
fn a_deleted_grant_comes_back(gap: bool) -> (u32, bool) {
    let (dir, transport) = shared_folder();
    let world = scripted();
    let team = team_on(world.clone(), &transport);
    team.replay(&world.events);
    let wp = team.workpack_id();
    let (authority, hse) = (team.world.authority, team.world.hse_lead);
    let pack = dir.path().join(wp.to_string());
    if gap {
        std::fs::write(pack.join(ObjectName::key_grant(2, id(9_999)).as_str()), b"junk").unwrap();
    }
    team.set_clocks(later(&team, 10));
    let a = team.peer(authority);
    a.sync.rotate_key(wp, &a.actor(), BTreeSet::new()).unwrap();
    assert_eq!(a.sync.push().stopped, None);
    let epoch = a.fold(wp).state.tender.unwrap().key_epoch;
    let slot = ObjectName::key_grant(epoch, team.peer(hse).device_id());
    std::fs::remove_file(pack.join(slot.as_str())).unwrap();
    for _ in 0..3 {
        team.peer(hse).pull(wp);
        team.peer(authority).pull(wp);
    }
    team.peer(hse).pull(wp);
    (epoch, team.peer(hse).holds_key(wp, epoch))
}

/// Finding 5, control (ADR-0042): with no epoch skipped, the deleted grant is granted again.
#[test]
fn r53_f5_control_a_deleted_grant_is_granted_again_when_no_epoch_was_skipped() {
    assert_eq!(a_deleted_grant_comes_back(false), (2, true));
}

/// Finding 5. The Authority's PC counted the epochs it holds from 1 and stopped at the first gap.
#[test]
fn r53_f5_a_deleted_grant_is_granted_again_when_the_rotation_skipped_an_epoch() {
    assert_eq!(a_deleted_grant_comes_back(true), (3, true), "the HSE lead's PC never receives the new key");
}

/// ADR-0048's own confirmation test with one addition under `gap`: before the rotation, someone
/// who can write the folder leaves one junk file under a key-grant name of epoch 2, so the rotation
/// names epoch 3. Returns the epoch, whether the bid manager refused the forged grant as
/// [`KEY_NOT_COMMITTED`], and whether its PC holds the key after three more syncs.
fn a_refused_grant_is_granted_again(gap: bool) -> (u32, bool, bool) {
    let (dir, transport) = shared_folder();
    let world = scripted();
    let team = team_on(world.clone(), &transport);
    team.replay(&world.events);
    let wp = team.workpack_id();
    let (authority, bm) = (team.world.authority, team.world.bid_manager);
    if gap {
        let junk = ObjectName::key_grant(2, id(9_999));
        std::fs::write(dir.path().join(wp.to_string()).join(junk.as_str()), b"junk").unwrap();
    }
    let pc = team.peer(authority);
    pc.sync.rotate_key(wp, &pc.actor(), BTreeSet::new()).unwrap();
    let epoch = pc.fold(wp).state.tender.unwrap().key_epoch;
    let current = pc.store.load(ContentKeyId { workpack_id: wp, epoch: 1 }).unwrap().unwrap();
    let directory = pc.org.current().unwrap();
    let own_making =
        rotation::rotate(&current, epoch, &directory, BTreeSet::new(), &SeededEntropy::new(8)).unwrap().next_key;
    let to = team.peer(bm).identity.public().unwrap();
    let forged = grant::issue(&own_making, GrantTo::Device(&to), &pc.identity, None, team.entropy.as_ref()).unwrap();
    transport.put(wp, &forged.name, &forged.bytes).unwrap();
    assert_eq!(pc.sync.push().stopped, None);

    let first = team.peer(bm).pull(wp);
    let refused = first.refused.contains(&(forged.name.clone(), KEY_NOT_COMMITTED));
    assert!(!team.peer(bm).holds_key(wp, epoch));
    for _ in 0..3 {
        pc.pull(wp);
        team.peer(bm).pull(wp);
    }
    (epoch, refused, team.peer(bm).holds_key(wp, epoch))
}

/// Finding 5, control.
#[test]
fn r53_f5_control_adr_0048s_refused_grant_is_granted_again_when_no_epoch_was_skipped() {
    assert_eq!(a_refused_grant_is_granted_again(false), (2, true, true));
}

/// Finding 5. ADR-0048 sets a grant of an uncommitted key aside "and the Authority's PC grants the
/// slot again". With one epoch skipped it never did.
#[test]
fn r53_f5_adr_0048s_refused_grant_is_granted_again_when_the_rotation_skipped_an_epoch() {
    assert_eq!(a_refused_grant_is_granted_again(true), (3, true, true), "the bid manager's slot is not granted again");
}

/// The puppet probe. Before the re-pin the thief lists two PCs of its own, and each writes one
/// event on the branch of the thief's forked rotation. A branch counts by the PCs that hold it, so
/// every team PC's fold now counts the thief's rotation. The thief then swaps each team PC's grant
/// of epoch 2, and the recovery grant, for one of its own key. No team PC gives up the honest key,
/// no PC ever holds the thief's, and the ceremony ends as it does without puppets. The new PC's fold
/// before the take-over counts the thief's branch too, so it gives the epoch before the fork. The
/// take-over is sealed under the epoch of the state it keeps instead, so a PC that holds the first
/// key alone, as a PC the honest rotation removed does, cannot read it.
#[test]
fn r53_probe_puppets_on_the_thiefs_branch_cost_no_pc_its_key_and_give_no_pc_the_thiefs() {
    let mut s = lost(Thief { forks: true, swaps_the_recovery_grant: true }, false);
    let wp = s.wp;
    let listed = [401, 402].map(|n| (id(n), id(9_000 + n), Role::DepartmentLead, DeviceStatus::Active));
    let puppets = s.thief_lists(&listed);
    let thiefs_rotation = s.thiefs_rotation.unwrap();
    for (n, (puppet, (device, key, role, _))) in (40..).zip(puppets.iter().zip(listed)) {
        let held = hand_made(wp, (device, key, role), &[thiefs_rotation], later(&s.team, 31), n, doc(n), None);
        s.put_sealed(&held, puppet);
    }
    for key in s.team_keys() {
        let to = s.team.peer(key).identity.public().unwrap();
        let own = s.thiefs_key.as_ref().unwrap();
        let forged = grant::issue(own, GrantTo::Device(&to), &s.thief.identity, None, s.team.entropy.as_ref());
        swap_in(&s.pack(), &s.transport, wp, &forged.unwrap());
    }
    s.team_pulls(2);
    for key in s.team_keys() {
        let fold = s.team.fold(key);
        assert!(fold.applied().any(|e| e == thiefs_rotation), "{key}: control, its fold counts the thief's rotation");
        assert!(!fold.applied().any(|e| e == s.honest_rotation), "{key}: control, and not the honest one");
        assert_eq!(s.whose(s.team.peer(key)), HONEST, "{key} gave up the honest key of epoch 2");
    }

    let c = new_pc(&mut s.team, s.thief.device_id());
    assert_eq!(s.whose(&c.successor), "none", "{:?}", c.recovered);
    let body = c.proposed(&s);
    assert_eq!(body.keep, Some(s.honest_rotation));
    for puppet in &puppets {
        assert!(body.removed.contains(&puppet.device_id()), "control: the team PC proposes to remove the puppets");
    }
    c.successor.pull(wp);
    assert_eq!(s.whose(&c.successor), "none");
    let before = c.successor.fold(wp);
    assert!(before.applied().any(|e| e == thiefs_rotation), "control: the new PC's fold counts the thief's branch");
    let take_over = c.take_over(wp, body);
    assert!(take_over.is_ok(), "the take-over that keeps the honest state is refused: {take_over:?}");
    assert_eq!(s.whose(&c.successor), HONEST);
    c.finish(&s).assert_the_team_is_whole();

    let take_over = take_over.unwrap();
    let first_key_only = MemoryKeyVault::new();
    first_key_only.store(&s.first_key()).unwrap();
    let sealed = s.transport.get(wp, &ObjectName::event(take_over)).unwrap();
    let read = envelope::open(&sealed, wp, take_over, &c.successor.org.current().unwrap(), &first_key_only);
    assert_eq!(read.map(|e| e.meta.key_epoch), Err(envelope::UNKNOWN_EPOCH), "a PC with the first key alone reads it");
}

/// The probe's second form, against the one case in which a held key is still replaced: only a
/// take-over, which needs two shares of the kit, makes a PC give up a key. Before the re-pin the
/// thief forks the spine before the honest rotation with a hand-over to a PC of its own, which it
/// lists as an Authority device that is not active, the one way a directory under the stolen key
/// can list a second one. That PC rotates to epoch 2, removing the stolen PC, so the honest
/// rotation is cut and its epoch is not contested. The thief swaps the bid manager's grant for one
/// of the new key. The bid manager's PC keeps the honest key.
#[test]
fn r53_probe_a_removal_the_thief_writes_makes_no_pc_give_up_its_key() {
    let (s, heir) = handed_to_an_heir();
    let bm = s.team.world.bid_manager;
    let fold = s.team.fold(bm);
    assert_eq!(fold.sequencer, Some(heir), "control: the thief's PC holds the sequencer role");
    assert!(fold.removed.contains(&s.honest_rotation), "control: its removal cut the honest rotation");
    assert_eq!(
        fold.key_commitment(2),
        s.thiefs_key.as_ref().map(ContentKey::commitment),
        "control: the one rotation of epoch 2 that counts commits to the thief's key"
    );
    assert_eq!(s.whose(s.team.peer(bm)), HONEST, "a removal the thief wrote made a PC give up its key");
}

/// The scene of the removal probe, and the thief's second PC.
fn handed_to_an_heir() -> (Scene, DeviceId) {
    let mut s = lost(Thief::default(), false);
    let wp = s.wp;
    let bm = s.team.world.bid_manager;
    let (heir_listed, holder_listed) =
        ((id(401), id(9_401), Role::Authority), (id(402), id(9_402), Role::DepartmentLead));
    let puppets = s.thief_lists(&[
        (heir_listed.0, heir_listed.1, heir_listed.2, DeviceStatus::Inactive),
        (holder_listed.0, holder_listed.1, holder_listed.2, DeviceStatus::Active),
    ]);
    let (heir, holder) = (&puppets[0], &puppets[1]);
    let thief_directory = {
        let signed = s.transport.get(wp, &ObjectName::directory(s.team.listed.serial)).unwrap();
        let pinned = s.team.peer(bm).store.pinned().unwrap().unwrap().authority;
        directory::verify(&signed, &pinned, 0).unwrap()
    };

    let (store, service) = thief_client(wp, s.thief.device_id(), s.before_the_rotation.clone(), later(&s.team, 30), 0);
    let handed = service.execute(wp, &s.thief.actor(), EventBody::HandOver(HandOver { to: heir.device_id() })).unwrap();
    let hand_over = store.events(wp).unwrap().into_iter().find(|e| e.meta.event_id == handed).unwrap();
    s.put_sealed(&hand_over, &s.thief.identity);
    let own_key = rotation::rotate(&s.first_key(), 2, &thief_directory, BTreeSet::new(), &SeededEntropy::new(600))
        .unwrap()
        .next_key;
    let removes = KeyEpochRotated { new_epoch: 2, removed: BTreeSet::from([s.thief.device_id()]) };
    let removal = hand_made(
        wp,
        heir_listed,
        &[handed],
        later(&s.team, 31),
        50,
        EventBody::KeyEpochRotated(removes),
        Some(own_key.commitment()),
    );
    s.put_sealed(&removal, heir);
    let held = hand_made(wp, holder_listed, &[removal.meta.event_id], later(&s.team, 32), 51, doc(41), None);
    s.put_sealed(&held, holder);
    let granter: &DeviceIdentity =
        if thief_directory.authority_device() == Some(heir.device_id()) { heir } else { &s.thief.identity };
    let to = s.team.peer(bm).identity.public().unwrap();
    let forged = grant::issue(&own_key, GrantTo::Device(&to), granter, None, s.team.entropy.as_ref()).unwrap();
    swap_in(&s.pack(), &s.transport, wp, &forged);
    let recovery = thief_directory.recovery_public();
    let for_recovery = grant::issue(&own_key, GrantTo::Recovery(&recovery), granter, None, s.team.entropy.as_ref());
    swap_in(&s.pack(), &s.transport, wp, &for_recovery.unwrap());
    s.thiefs_key = Some(own_key);
    s.team_pulls(2);
    let heir = heir.device_id();
    (s, heir)
}

/// The probe's third form: what replacing the lost PC does after that hand-over. The thief also
/// swapped the recovery grant of epoch 2 for one of its second PC's key, and the one rotation of
/// epoch 2 that the new PC's fold counts commits to that key. The honest rotation stands on the
/// other branch of the fork, so the new PC keeps no key of epoch 2. An open limit follows: the
/// fold refuses a take-over from the thief's second PC that keeps an event of the other branch, so
/// the take-over the team PC proposes is refused and writes nothing. The take-over that keeps the
/// event before the fork counts. It costs what the lost PC wrote after the fork, and the team
/// ends whole.
#[test]
fn r53_probe_after_a_hand_over_to_the_thiefs_second_pc_the_new_pc_keeps_no_key_of_the_thiefs() {
    let (mut s, heir) = handed_to_an_heir();
    let wp = s.wp;
    let c = new_pc(&mut s.team, s.thief.device_id());
    assert_eq!(c.recovered.epochs, vec![1]);
    assert_eq!(c.recovered.refused, vec![(ObjectName::recovery_grant(2), EPOCH_CONTESTED)], "the contest is reported");
    assert_eq!(s.whose(&c.successor), "none");

    let body = c.proposed(&s);
    assert_eq!((body.from, body.keep), (heir, Some(s.honest_rotation)), "control: what the software proposes");
    c.successor.pull(wp);
    let listed = s.transport.list(wp).unwrap();
    assert_eq!(c.take_over(wp, body.clone()), Err(DomainError::NotSequencer.into()));
    assert_eq!(s.transport.list(wp).unwrap(), listed, "a refused take-over wrote to the Work Pack");
    assert!(c.successor.queued().is_empty(), "and nothing waits to be sent");
    assert!(c.successor.store.events_of_type(wp, "TakeOver").unwrap().is_empty(), "and no take-over is stored");
    assert_eq!(s.whose(&c.successor), "none");

    let before_the_fork = s.before_the_rotation.last().map(|event| event.meta.event_id);
    let take_over = c.take_over(wp, TakeOver { keep: before_the_fork, ..body });
    assert!(take_over.is_ok(), "the take-over that keeps the event before the fork is refused: {take_over:?}");
    assert_eq!(s.whose(&c.successor), "none", "the new PC kept a key of the epoch its take-over cut");
    c.finish(&s).assert_the_team_is_whole();
}

/// Finding 1, for a PC that holds no key at all. The thief's forked rotation stays in the Work Pack
/// for good, and the take-over that cut it is sealed under the very epoch the fork contested. A
/// PC the new Authority lists after the ceremony is granted every key, takes them, and reads the
/// tender as the team does.
#[test]
fn r53_f1_a_pc_listed_after_the_ceremony_takes_every_key_and_reads_the_tender() {
    let mut s = lost(Thief { forks: true, ..Thief::default() }, false);
    let wp = s.wp;
    let c = new_pc(&mut s.team, s.thief.device_id());
    let body = c.proposed(&s);
    c.successor.pull(wp);
    c.take_over(wp, body).unwrap();
    c.finish(&s).assert_the_team_is_whole();

    let newcomer = s.team.new_pc(id(9_002), id(305));
    s.team.listed.devices.push(DirectoryEntry {
        device: newcomer.identity.public().unwrap(),
        key_id: id(9_002),
        role: Role::DepartmentLead,
        status: DeviceStatus::Active,
    });
    s.team.listed.serial += 1;
    s.team.signed = directory::sign(&s.team.listed, &c.successor.identity, Package::Core).unwrap();
    c.successor.org.adopt(&s.team.signed).unwrap();
    s.team.enrol(&newcomer);
    newcomer.clock.set(later(&s.team, 80));
    assert_eq!(c.successor.sync.push().stopped, None);
    let mut last = kotev_sync::round::PullReport::default();
    for _ in 0..3 {
        c.sync_all(&s);
        last = newcomer.pull(wp);
    }
    let bm = s.team.world.bid_manager;
    assert_eq!(last.refused, Vec::new(), "the new PC's pull still refuses a grant");
    assert_eq!(s.whose(&newcomer), HONEST);
    assert!(newcomer.holds_key(wp, 3), "a PC listed after the ceremony has no key of the epoch in force");
    assert_eq!(
        newcomer.fold(wp).state.tender,
        s.team.fold(bm).state.tender,
        "and does not read the tender as the team does"
    );
}

/// An open limit, pinned so that it is seen if it moves. After the loss the thief deletes the
/// honest rotation from the shared folder, so the new PC, which syncs first, holds one rotation of
/// epoch 2, the thief's, and keeps the key the swapped recovery grant gives. A team PC then puts
/// the honest rotation back. No PC gives up a key it holds, so the new PC cannot seal the
/// take-over that keeps the honest state: it is refused and nothing is written. The take-over that
/// keeps the event before the fork counts, and the team PCs follow the new PC's rotation. But the
/// new PC never opens the document the bid manager sealed under the honest key of epoch 2 before
/// the loss, so its fold leaves waiting each later event built on it.
#[test]
fn r53_limit_a_new_pc_that_took_the_thiefs_key_while_the_honest_rotation_was_deleted_seals_no_take_over_under_it() {
    let mut s = lost(Thief { forks: true, swaps_the_recovery_grant: true }, false);
    let wp = s.wp;
    std::fs::remove_file(s.pack().join(ObjectName::event(s.honest_rotation).as_str())).unwrap();
    let c = new_pc(&mut s.team, s.thief.device_id());
    assert_eq!(s.whose(&c.successor), THIEFS, "control: the limit. {:?}", c.recovered);

    let body = c.proposed(&s);
    assert_eq!(body.keep, Some(s.honest_rotation), "control: the team PC put the honest rotation back");
    c.successor.pull(wp);
    let listed = s.transport.list(wp).unwrap();
    assert_eq!(c.take_over(wp, body.clone()), Err(TAKE_OVER_UNSEALABLE.into()));
    assert_eq!(s.transport.list(wp).unwrap(), listed, "a refused take-over wrote to the Work Pack");
    assert!(c.successor.queued().is_empty(), "and nothing waits to be sent");
    assert_eq!(s.whose(&c.successor), THIEFS, "a key a PC holds is not replaced");

    let before_the_fork = s.before_the_rotation.last().map(|event| event.meta.event_id);
    let take_over = c.take_over(wp, TakeOver { keep: before_the_fork, ..body });
    assert!(take_over.is_ok(), "the take-over that keeps the event before the fork is refused: {take_over:?}");
    let end = c.finish(&s);
    end.assert_the_team_follows();
    assert!(!end.successor_counts, "the limit moved: the new PC counts what the team wrote afterwards");
}

/// An open limit, pinned. The take-over keeps the event before the fork, so it cuts the honest
/// rotation, and the new PC holds no key of epoch 2. The bid manager writes a document under the
/// honest key of epoch 2 before its PC pulls the take-over. The new PC never opens that document,
/// and its fold leaves waiting each later event built on it, though every team PC counts them.
#[test]
fn r53_limit_what_a_team_pc_seals_under_a_cut_epoch_before_it_pulls_the_take_over_waits_on_the_new_pc() {
    let (mut s, _) = handed_to_an_heir();
    let (wp, bm) = (s.wp, s.team.world.bid_manager);
    let c = new_pc(&mut s.team, s.thief.device_id());
    let body = c.proposed(&s);
    c.successor.pull(wp);
    let before_the_fork = s.before_the_rotation.last().map(|event| event.meta.event_id);
    c.take_over(wp, TakeOver { keep: before_the_fork, ..body }).unwrap();
    assert_eq!(c.successor.sync.push().stopped, None);
    let written = s.team.write(bm, doc(5));
    let sealed_under = s.team.peer(bm).store.events(wp).unwrap().into_iter().find(|e| e.meta.event_id == written);
    assert_eq!(sealed_under.map(|e| e.meta.key_epoch), Some(2), "control: the bid manager wrote under epoch 2");
    assert_eq!(s.team.peer(bm).sync.push().stopped, None);

    let end = c.finish(&s);
    end.assert_the_team_follows();
    for key in s.team_keys() {
        assert!(s.team.fold(key).applied().any(|e| e == written), "{key}: control, the team PC counts the document");
    }
    let held = c.successor.store.events(wp).unwrap().iter().any(|e| e.meta.event_id == written);
    assert!(!held, "the limit moved: the new PC opened what a team PC sealed under the cut epoch");
    assert!(!end.successor_counts, "the limit moved: the new PC counts what the team wrote afterwards");
}

/// A new PC that knows one rotation to epoch 2, the thief's, and holds its key. The honest rotation comes into the
/// folder only now, as when a sync client is slow.
fn misled(s: &mut Scene) -> Ceremony {
    let honest = s.pack().join(ObjectName::event(s.honest_rotation).as_str());
    let sealed = std::fs::read(&honest).unwrap();
    std::fs::remove_file(&honest).unwrap();
    let c = new_pc(&mut s.team, s.thief.device_id());
    c.successor.store.store(s.thiefs_key.as_ref().unwrap()).unwrap();
    assert!(!c.successor.store.event_ids(s.wp).unwrap().contains(&s.honest_rotation));
    std::fs::write(&honest, sealed).unwrap();
    c
}

/// The new PC reads what the folder lists before it judges whose recovery grant is the right one.
#[test]
fn adr_0085_a_rotation_that_arrives_with_a_pull_saves_the_recovery_grant_of_its_key() {
    let mut s = lost(Thief { forks: true, ..Thief::default() }, false);
    let c = misled(&mut s);
    c.successor.pull(s.wp);
    assert_eq!(c.recovery_slot(&s, 2), Some(s.honest_key));
}

/// It also waits while a listed event cannot be read, because that one can be the other rotation.
#[test]
fn adr_0085_an_event_that_cannot_be_read_yet_saves_the_recovery_grant() {
    let mut s = lost(Thief { forks: true, ..Thief::default() }, false);
    let mut c = misled(&mut s);
    let slow = Arc::new(Flaky::new(FolderTransport::clone(&s.transport)));
    *slow.unreadable.lock().unwrap() = Some(ObjectName::event(s.honest_rotation));
    c.successor.sync.transport = slow.clone();
    let report = c.successor.pull(s.wp);
    assert!(report.waiting.iter().any(|(name, _)| *name == ObjectName::event(s.honest_rotation)), "{report:?}");
    assert_eq!(c.recovery_slot(&s, 2), Some(s.honest_key));
    *slow.unreadable.lock().unwrap() = None;
    c.successor.pull(s.wp);
    assert_eq!(c.recovery_slot(&s, 2), Some(s.honest_key));
}

/// A recovery ends each round with a pull, and that pull can contest a key that the round counted as back.
#[test]
fn uc_13_a_key_that_the_last_pull_contests_is_not_reported_as_back() {
    let mut s = lost(Thief { forks: true, ..Thief::default() }, false);
    let granted_under = s.team.peer(s.team.world.bid_manager).org.current().unwrap();
    let c = misled(&mut s);
    let again = c.successor.sync.recover_keys(s.wp, &c.recovery, &granted_under).unwrap();
    assert_eq!((again.epochs, again.refused), (vec![1], vec![(ObjectName::recovery_grant(2), EPOCH_CONTESTED)]));
}

/// Puts an event into the Work Pack that `by` wrote under a key that nobody else has.
fn plant_unreadable_by(s: &Scene, by: &Peer, directory: &VerifiedDirectory, wp: WorkpackId) {
    let own = ContentKey::first(wp, &SeededEntropy::new(708)).unwrap();
    let key = rotation::rotate(&own, 9, directory, BTreeSet::new(), &SeededEntropy::new(709)).unwrap().next_key;
    let mut event = s.thief.store.events(s.wp).unwrap().pop().unwrap();
    event.payload.author_key_id = by.key_id;
    let named =
        Sha256Names.name(Draft { workpack_id: wp, key_epoch: 9, device_id: by.device_id(), payload: event.payload });
    let sealed = envelope::seal(&named, &key, &by.identity, s.team.entropy.as_ref()).unwrap();
    s.transport.put(wp, &ObjectName::event(named.meta.event_id), &sealed).unwrap();
}

fn plant_unreadable(s: &Scene, by: &Peer, wp: WorkpackId) {
    plant_unreadable_by(s, by, &by.org.current().unwrap(), wp);
}

/// Whoever can write to the folder could otherwise keep a tender on an exposed kit for ever.
#[test]
fn adr_0085_only_an_unread_event_that_can_count_as_a_rotation_holds_up_the_recovery_grants() {
    let mut s = lost(Thief::default(), false);
    let c = new_pc(&mut s.team, s.thief.device_id());
    let lacks = || c.successor.sync.may_lack_a_rotation(s.wp, &c.successor.pull(s.wp)).unwrap();
    assert!(!lacks());

    let huge = s.pack().join(ObjectName::event(EventId::from_bytes([7; 32])).as_str());
    std::fs::File::create(huge).unwrap().set_len(envelope::MAX_ENVELOPE_BYTES as u64 + 1).unwrap();
    assert!(!lacks(), "no event is that large");
    plant_unreadable(&s, s.team.peer(s.team.world.bid_manager), s.wp);
    assert!(!lacks(), "a Bid Manager's PC writes no rotation");
    plant_unreadable(&s, &s.thief, s.wp);
    assert!(lacks(), "the lost PC can have written it before the loss");

    c.take_over(s.wp, c.proposed(&s)).unwrap();
    assert!(!lacks(), "the take-over keeps nothing of that PC that nobody could read");
}

/// The kit's word on a key must not go because a virus scanner held a file open.
#[test]
fn adr_0085_a_rotation_that_this_pc_may_not_read_saves_the_recovery_grant() {
    let mut s = lost(Thief::default(), false);
    let mut c = new_pc(&mut s.team, s.thief.device_id());
    let folder = Arc::new(Flaky::new(FolderTransport::clone(&s.transport)));
    c.successor.sync.transport = folder.clone();
    plant_unreadable(&s, s.team.peer(s.team.world.bid_manager), s.wp);
    let listed = s.transport.list(s.wp).unwrap();
    let planted = listed.into_iter().find(|name| {
        matches!(name.kind(), Some(ObjectKind::Event(id)) if c.successor.store.events(s.wp).unwrap().iter().all(|e| e.meta.event_id != id))
    });
    let planted = planted.unwrap();
    for (error, lacks) in [(NOT_PLAIN, true), (NO_ACCESS, true), (OBJECT_TOO_LARGE, false)] {
        *folder.refused_reads.lock().unwrap() = Some((planted.clone(), error));
        let report = c.successor.pull(s.wp);
        assert_eq!(c.successor.sync.may_lack_a_rotation(s.wp, &report).unwrap(), lacks, "{error}");
    }
}

/// A removal that the thief wrote on its branch of a fork settles nothing about the PC that it removes.
#[test]
fn adr_0085_a_removal_on_a_forked_chain_hides_no_unread_rotation() {
    let (mut s, _) = handed_to_an_heir();
    let c = new_pc(&mut s.team, s.thief.device_id());
    let lacks = || c.successor.sync.may_lack_a_rotation(s.wp, &c.successor.pull(s.wp)).unwrap();
    assert!(c.successor.fold(s.wp).state.removed_devices.contains(&s.thief.device_id()), "control");
    plant_unreadable(&s, &s.thief, s.wp);
    assert!(lacks());

    let before_the_fork = s.before_the_rotation.last().map(|event| event.meta.event_id);
    c.take_over(s.wp, TakeOver { keep: before_the_fork, ..c.proposed(&s) }).unwrap();
    assert!(!lacks(), "the take-over cut the fork");
}

/// This PC's store on a full disk.
struct KeepsNothing(Arc<Store>);

impl Envelopes for KeepsNothing {
    fn envelope(&self, workpack_id: WorkpackId, event_id: EventId) -> PortResult<Option<Vec<u8>>> {
        self.0.envelope(workpack_id, event_id)
    }

    fn keep_envelope(&self, _: WorkpackId, _: EventId, _: &[u8]) -> PortResult<()> {
        Err(DISK_FULL)
    }

    fn note_attested(&self, _: EventId, _: bool) -> PortResult<()> {
        Err(DISK_FULL)
    }
}

/// The folder gave the bytes, and this PC could still not take the event.
#[test]
fn adr_0085_a_rotation_that_this_pc_cannot_keep_saves_the_recovery_grant() {
    let mut s = lost(Thief { forks: true, ..Thief::default() }, false);
    let mut c = misled(&mut s);
    let store = c.successor.store.clone();
    c.successor.sync.envelopes = Arc::new(KeepsNothing(store.clone()));
    let report = c.successor.pull(s.wp);
    assert!(c.successor.sync.may_lack_a_rotation(s.wp, &report).unwrap(), "{report:?}");
    assert_eq!(c.recovery_slot(&s, 2), Some(s.honest_key));

    c.successor.sync.envelopes = store;
    c.successor.pull(s.wp);
    assert!(c.successor.store.event_ids(s.wp).unwrap().contains(&s.honest_rotation), "the next sync takes it");
    assert_eq!(c.recovery_slot(&s, 2), Some(s.honest_key));
}

/// The honest rotation of the lost PC is late, so this PC sees one chain and no fork. The removal on it is the thief's.
#[test]
fn adr_0085_a_removal_that_neither_the_kit_nor_this_pc_wrote_hides_no_unread_rotation() {
    let (mut s, _) = handed_to_an_heir();
    std::fs::remove_file(s.pack().join(ObjectName::event(s.honest_rotation).as_str())).unwrap();
    let c = new_pc(&mut s.team, s.thief.device_id());
    let fold = c.successor.fold(s.wp);
    assert!(fold.state.removed_devices.contains(&s.thief.device_id()) && fold.reports.anchor_forked.is_empty());
    let lacks = || c.successor.sync.may_lack_a_rotation(s.wp, &c.successor.pull(s.wp)).unwrap();
    assert!(!lacks());
    plant_unreadable(&s, &s.thief, s.wp);
    assert!(lacks(), "the lost PC had charge of the tender, and can have rotated its key");
}

/// The directory names every PC that was ever the Authority's, and one of them can be stolen long after it was replaced.
#[test]
fn adr_0085_a_pc_that_never_had_charge_of_a_tender_holds_up_nothing_in_it() {
    let mut s = lost(Thief::default(), false);
    let c = new_pc(&mut s.team, s.thief.device_id());
    let pc = &c.successor;
    let created = s.before_the_rotation.iter().find_map(|event| match &event.payload.body {
        EventBody::TenderCreated(tender) => Some(tender.clone()),
        _ => None,
    });
    let tender = TenderCreated { sequencer: pc.device_id(), ..created.unwrap() };
    let later = pc.sync.open_work_pack(&pc.actor(), tender).unwrap();
    assert_eq!(pc.sync.push().stopped, None);
    let lacks = || pc.sync.may_lack_a_rotation(later, &pc.pull(later)).unwrap();
    plant_unreadable(&s, &s.thief, later);
    assert_eq!(pc.pull(later).unread.len(), 1, "control");
    assert!(!lacks());
    let unknown = ObjectName::event(EventId::from_bytes([8; 32]));
    let folder = s.dir.path().join(later.to_string()).join(unknown.as_str());
    std::fs::write(folder, b"{").unwrap();
    assert!(!lacks(), "a damaged file is set aside");
}

/// The hand-over to a PC and its rotation are late, and a later event of it is here. Nothing that this PC holds names it.
#[test]
fn adr_0085_an_unread_event_of_a_pc_that_can_have_been_given_charge_saves_the_recovery_grant() {
    let mut s = lost(Thief::default(), false);
    let other = s.team.new_pc(s.team.world.authority, id(403));
    s.team.listed.devices.push(DirectoryEntry {
        device: other.identity.public().unwrap(),
        key_id: s.team.world.authority,
        role: Role::Authority,
        status: DeviceStatus::Inactive,
    });
    let c = new_pc(&mut s.team, s.thief.device_id());
    assert!(!c.successor.fold(s.wp).had_charge().contains(&other.device_id()), "control");
    let lacks = || c.successor.sync.may_lack_a_rotation(s.wp, &c.successor.pull(s.wp)).unwrap();
    assert!(!lacks());
    let own = c.successor.org.current().unwrap();
    plant_unreadable_by(&s, &other, &own, s.wp);
    assert!(lacks());
    let mut settles = c.proposed(&s);
    settles.removed.remove(&other.device_id());
    c.take_over(s.wp, settles).unwrap();
    assert!(!c.successor.fold(s.wp).state.removed_devices.contains(&other.device_id()), "control");
    assert!(!lacks(), "the kit settled who has charge");

    // What this PC could read of it counts for as long, and again while this PC may have handed the charge on itself.
    let of_a_missing_one = [EventId::from_bytes([9; 32])];
    let after_the_loss = |minute| later(&s.team, minute);
    let own_key =
        rotation::rotate(&s.first_key(), 2, &own, BTreeSet::new(), &SeededEntropy::new(710)).unwrap().next_key;
    let rotated = EventBody::KeyEpochRotated(KeyEpochRotated { new_epoch: 2, removed: BTreeSet::new() });
    let by_other = (other.device_id(), other.key_id, Role::Authority);
    let rotation =
        hand_made(s.wp, by_other, &of_a_missing_one, after_the_loss(40), 60, rotated, Some(own_key.commitment()));
    s.put_sealed(&rotation, &other.identity);
    assert!(!lacks());
    assert!(c.successor.fold(s.wp).waiting.contains(&rotation.meta.event_id), "control");
    let me = (c.successor.device_id(), c.successor.key_id, Role::Authority);
    let handed = EventBody::HandOver(HandOver { to: other.device_id() });
    let hand_over = hand_made(s.wp, me, &of_a_missing_one, after_the_loss(41), 61, handed, None);
    s.put_sealed(&hand_over, &c.successor.identity);
    assert!(lacks());
}

/// The newer directory lists the PC that wrote the event, and this PC cannot read that directory yet.
#[test]
fn adr_0085_an_event_of_a_pc_that_an_unread_directory_can_list_saves_the_recovery_grant() {
    let mut s = lost(Thief::default(), false);
    let mut c = new_pc(&mut s.team, s.thief.device_id());
    let folder = Arc::new(Flaky::new(FolderTransport::clone(&s.transport)));
    c.successor.sync.transport = folder.clone();
    let other = s.team.new_pc(s.team.world.authority, id(404));
    plant_unreadable_by(&s, &other, &c.successor.org.current().unwrap(), s.wp);
    let lacks = || c.successor.sync.may_lack_a_rotation(s.wp, &c.successor.pull(s.wp)).unwrap();
    assert!(!lacks(), "nobody lists that PC, and anybody could have written this");

    let newer = ObjectName::directory(c.successor.org.current().unwrap().serial() + 1);
    s.transport.put(s.wp, &newer, b"not a directory").unwrap();
    assert!(!lacks(), "whoever can write to the folder must not hold a tender up with this");
    *folder.unreadable.lock().unwrap() = Some(newer);
    assert!(lacks());

    let current = c.successor.org.current().unwrap().serial();
    let own = s.transport.get(s.wp, &ObjectName::directory(current)).unwrap();
    s.transport.put(s.wp, &ObjectName::directory(current + 2), &own).unwrap();
    assert!(lacks(), "a copy of the directory that this PC has says nothing about the one that it could not read");
}

/// A PC whose disk is full takes no newer directory.
struct PinsNothing(Arc<Store>);

impl PinStore for PinsNothing {
    fn pinned(&self) -> PortResult<Option<Pinned>> {
        self.0.pinned()
    }

    fn pin(&self, _: &Pinned) -> PortResult<()> {
        Err(DISK_FULL)
    }

    fn first_listed(&self) -> PortResult<BTreeMap<DeviceId, UtcMillis>> {
        self.0.first_listed()
    }

    fn record_listed(&self, devices: &[DeviceId], at: UtcMillis) -> PortResult<()> {
        self.0.record_listed(devices, at)
    }
}

/// The folder gave the newer directory, which lists the PC that wrote the event, and this PC could not save it.
#[test]
fn adr_0085_an_event_of_a_pc_that_an_unsaved_directory_lists_saves_the_recovery_grant() {
    let mut s = lost(Thief::default(), false);
    let c = new_pc(&mut s.team, s.thief.device_id());
    let other = s.team.new_pc(s.team.world.authority, id(404));
    plant_unreadable_by(&s, &other, &c.successor.org.current().unwrap(), s.wp);
    let bid_manager = s.team.world.bid_manager;
    let pc = s.team.peers.get_mut(&bid_manager).unwrap();
    let saving = pc.sync.directory.clone();
    let (store, clock) = (pc.store.clone(), pc.clock.clone());
    let full = OrgDirectory::new(Arc::new(PinsNothing(store.clone())), store, clock, pc.identity.public().unwrap());
    pc.sync.directory = Arc::new(full);
    let lacks = |s: &Scene| {
        let pc = s.team.peer(bid_manager);
        pc.sync.may_lack_a_rotation(s.wp, &pc.pull(s.wp)).unwrap()
    };
    assert!(!lacks(&s), "nobody lists that PC, and anybody could have written this");

    let me = c.successor.device_id();
    let with_other = |other_is: DeviceStatus, successor_is: DeviceStatus| {
        let mut listed = s.team.listed.clone();
        listed.serial += 1;
        listed.devices.iter_mut().filter(|entry| entry.device.device_id == me).for_each(|e| e.status = successor_is);
        listed.devices.push(DirectoryEntry {
            device: other.identity.public().unwrap(),
            key_id: s.team.world.authority,
            role: Role::Authority,
            status: other_is,
        });
        listed
    };
    let forged = with_other(DeviceStatus::Active, DeviceStatus::Inactive);
    let forged = directory::sign(&forged, &other.identity, Package::Core).unwrap();
    let listed = with_other(DeviceStatus::Inactive, DeviceStatus::Active);
    let signed = directory::sign(&listed, &c.successor.identity, Package::Core).unwrap();
    let newer = ObjectName::directory(listed.serial);
    s.transport.put(s.wp, &newer, &forged).unwrap();
    assert!(!lacks(&s), "whoever can write to the folder must not hold a tender up with this");
    s.transport.set_aside(s.wp, &newer, &forged).unwrap();
    s.transport.put(s.wp, &newer, &signed).unwrap();
    assert!(lacks(&s));

    s.team.peers.get_mut(&bid_manager).unwrap().sync.directory = saving;
    s.team.peer(bid_manager).pull(s.wp);
    assert_eq!(s.team.peer(bid_manager).org.current().unwrap().serial(), listed.serial, "the next sync takes it");
}
