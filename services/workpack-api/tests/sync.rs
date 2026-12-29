//! kotev-sync's scripted team syncs through this server over a real socket. The registry must
//! name the Work Pack, which is named by its creation event, so the PCs learn the address
//! before the server starts.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

#[path = "../../../crates/kotev-sync/tests/common/mod.rs"]
mod pcs;

use std::collections::BTreeSet;
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use kotev_app::ports::{ObjectKind, ObjectName, WorkPackStore as _};
use kotev_crypto::entropy::SeededEntropy;
use kotev_crypto::grant::{self, GrantTo};
use kotev_crypto::recovery::RecoveryKey;
use kotev_crypto::vault::KeyVault as _;
use kotev_crypto::{ContentKey, ContentKeyId, names, rotation};
use kotev_domain::event::{DocumentAdded, EventBody};
use kotev_domain::ids::{DeviceId, WorkpackId};
use kotev_domain::tender::{DocKind, ReadabilityReport};
use kotev_sync::hosted::HostedTransport;
use kotev_sync::hosted::client::{NOT_AUTHORISED, REFUSED, SERVER_CONFLICT};
use kotev_sync::round::KEY_NOT_COMMITTED;
use kotev_testkit::fakes::ManualClock;
use kotev_testkit::fixtures::{id, sha, text};
use kotev_workpack_api::{App, FsStore, MemoryStore, Registry, Store, router};
use pcs::{Team, scripted};
use tokio::runtime::Runtime;

fn team_on_server(listener: &TcpListener) -> Team {
    let world = scripted();
    let (base_url, now) = (format!("http://{}", listener.local_addr().unwrap()), world.now);
    Team::new(world, move |identity| {
        let clock = Arc::new(ManualClock::at(now));
        Arc::new(HostedTransport::new(&base_url, identity.clone(), clock, Duration::from_secs(10)).unwrap())
    })
}

#[must_use = "the server stops when its runtime is dropped"]
fn serve(listener: TcpListener, team: &Team, workpack_id: WorkpackId) -> Runtime {
    serve_from(listener, team, workpack_id, Arc::new(MemoryStore::new()), &[])
}

/// The PCs in `former` have left the Work Pack.
fn serve_from(
    listener: TcpListener,
    team: &Team,
    workpack_id: WorkpackId,
    store: Arc<dyn Store>,
    former: &[DeviceId],
) -> Runtime {
    let authority = team.peer(team.world.authority).device_id();
    let devices: Vec<_> = team.peers.values().map(|pc| pc.identity.public().unwrap()).collect();
    let mut others: Vec<_> = devices.iter().map(|d| d.device_id).filter(|id| *id != authority).collect();
    others.retain(|id| !former.contains(id));
    let registry = serde_json::json!({
        "devices": devices,
        "workpacks": [{
            "workpack_id": workpack_id,
            "authority_device_id": authority,
            "team_device_ids": others,
            "former_device_ids": former,
        }],
    });
    let registry = Registry::from_json(&serde_json::to_vec(&registry).unwrap()).unwrap();
    let now = u64::try_from(team.world.now.get()).unwrap();
    let app = App::new(registry, store, Arc::new(move || now));
    let runtime = Runtime::new().unwrap();
    listener.set_nonblocking(true).unwrap();
    let listener = runtime.block_on(async { tokio::net::TcpListener::from_std(listener) }).unwrap();
    runtime.spawn(axum::serve(listener, router(app)).into_future());
    runtime
}

#[test]
fn adr_0046_a_member_cannot_lock_a_pc_out_by_filling_its_key_grant_or_an_event_name_first() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let team = team_on_server(&listener);
    let created = team.world.events[0].clone();
    team.set_clocks(created.payload.written_at);
    let creation = team.write(created.payload.author_key_id, created.payload.body.clone());
    let wp = team.workpack_id();
    let _server = serve(listener, &team, wp);

    let (authority, hse, finance) =
        (team.peer(team.world.authority), team.peer(team.world.hse_lead), team.peer(team.world.finance_lead));
    let own_key = ContentKey::first(wp, team.entropy.as_ref()).unwrap();
    let to_hse = GrantTo::Device(&hse.identity.public().unwrap());
    let planted = grant::issue(&own_key, to_hse, &finance.identity, None, team.entropy.as_ref()).unwrap();
    let planted_grant = finance.sync.transport.put(wp, &planted.name, &planted.bytes);
    let planted_event = finance.sync.transport.put(wp, &ObjectName::event(creation), b"{}");

    team.round(created.payload.author_key_id);
    authority.pull(wp);
    let report = hse.pull(wp);

    assert!(hse.holds_key(wp, 1), "the HSE lead's PC holds the tender's first key: {report:?}");
    assert!(hse.store.event_ids(wp).unwrap().contains(&creation), "and the creation event: {report:?}");
    assert!(report.refused.is_empty(), "{report:?}");
    assert_eq!(planted_grant, Err(NOT_AUTHORISED), "the member may not grant the first key");
    assert_eq!(planted_event, Err(REFUSED), "bytes the author did not sign are no envelope");
}

fn doc() -> EventBody {
    EventBody::DocumentAdded(DocumentAdded {
        doc_id: id(7_200_005),
        file_name: text("Annex.pdf"),
        sha256: sha(95),
        pages: Some(4),
        kind: DocKind::Annex,
        readability: ReadabilityReport::default(),
    })
}

fn tender_on_server() -> (Team, Runtime) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let team = team_on_server(&listener);
    let created = team.world.events[0].clone();
    team.set_clocks(created.payload.written_at);
    team.write(created.payload.author_key_id, created.payload.body.clone());
    let server = serve(listener, &team, team.workpack_id());
    team.round(created.payload.author_key_id);
    team.replay(&team.world.events[1..]);
    (team, server)
}

#[test]
fn adr_0050_a_first_key_the_creating_pc_sealed_wrong_is_set_aside_by_its_recipient_and_granted_again() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let team = team_on_server(&listener);
    let created = team.world.events[0].clone();
    team.set_clocks(created.payload.written_at);
    team.write(created.payload.author_key_id, created.payload.body.clone());
    let wp = team.workpack_id();
    let _server = serve(listener, &team, wp);

    let (creator, authority, hse) =
        (team.peer(created.payload.author_key_id), team.peer(team.world.authority), team.peer(team.world.hse_lead));
    let creation = creator.store.events(wp).unwrap().remove(0);
    let own_making = ContentKey::first(wp, &SeededEntropy::new(5)).unwrap();
    let to_hse = hse.identity.public().unwrap();
    let proof = names::payload_hash(&creation.payload);
    let forged =
        grant::issue(&own_making, GrantTo::Device(&to_hse), &creator.identity, proof, team.entropy.as_ref()).unwrap();
    assert_eq!(creator.sync.transport.put(wp, &forged.name, &forged.bytes), Ok(()), "before its creation is stored");
    assert_eq!(creator.sync.push().stopped, None);

    let refused = hse.pull(wp);
    assert!(refused.refused.contains(&(forged.name.clone(), KEY_NOT_COMMITTED)), "{refused:?}");
    assert!(!hse.holds_key(wp, 1), "the HSE lead's PC kept a key the creation does not commit to");
    authority.pull(wp);
    let report = hse.pull(wp);

    assert!(hse.holds_key(wp, 1), "the HSE lead's PC holds the tender's first key: {report:?}");
    assert!(hse.fold(wp).state.tender.is_some(), "and opens the tender: {report:?}");
    assert!(report.refused.is_empty(), "{report:?}");
}

#[test]
fn adr_0050_a_later_key_the_counted_rotation_does_not_commit_to_does_not_block_the_honest_grant() {
    let (team, _server) = tender_on_server();
    let wp = team.workpack_id();
    let (authority, bm) = (team.world.authority, team.world.bid_manager);
    let pc = team.peer(authority);
    pc.sync.rotate_key(wp, &pc.actor(), BTreeSet::new()).unwrap();
    let epoch = pc.fold(wp).state.tender.unwrap().key_epoch;
    let current = pc.store.load(ContentKeyId { workpack_id: wp, epoch: 1 }).unwrap().unwrap();
    let directory = pc.org.current().unwrap();
    let own_making =
        rotation::rotate(&current, epoch, &directory, BTreeSet::new(), &SeededEntropy::new(8)).unwrap().next_key;
    let to = team.peer(bm).identity.public().unwrap();
    let forged = grant::issue(&own_making, GrantTo::Device(&to), &pc.identity, None, team.entropy.as_ref()).unwrap();
    assert_eq!(pc.sync.transport.put(wp, &forged.name, &forged.bytes), Ok(()), "the Authority's device grants it");
    assert_eq!(pc.sync.push().stopped, None);

    let first = team.peer(bm).pull(wp);
    assert!(first.refused.contains(&(forged.name.clone(), KEY_NOT_COMMITTED)), "{first:?}");
    assert!(!team.peer(bm).holds_key(wp, epoch));
    pc.pull(wp);
    let report = team.peer(bm).pull(wp);
    assert!(team.peer(bm).holds_key(wp, epoch), "the Authority's PC grants the slot again: {report:?}");
    let after = team.write(authority, doc());
    let read = team.round(authority);
    assert!(read[&bm].stored.contains(&after), "the bid manager reads what is written under the new key");
}

#[test]
fn adr_0085_the_authoritys_pc_replaces_a_recovery_grant_and_nobody_else_does() {
    let (team, _server) = tender_on_server();
    let wp = team.workpack_id();
    let (authority, hse) = (team.peer(team.world.authority), team.peer(team.world.hse_lead));
    let slot = ObjectName::recovery_grant(1);
    let old = authority.sync.transport.get(wp, &slot).unwrap();
    assert_eq!(hse.sync.transport.destroy(wp, &slot, &old), Err(NOT_AUTHORISED));

    let key = authority.store.load(ContentKeyId { workpack_id: wp, epoch: 1 }).unwrap().unwrap();
    let next_kit = RecoveryKey::generate(&SeededEntropy::new(77)).unwrap().public().unwrap();
    let to_the_kit = GrantTo::Recovery(&next_kit);
    let new = grant::issue(&key, to_the_kit, &authority.identity, None, team.entropy.as_ref()).unwrap();
    assert_eq!(authority.sync.transport.put(wp, &slot, &new.bytes), Err(SERVER_CONFLICT));
    assert_eq!(authority.sync.transport.destroy(wp, &slot, &old), Ok(()));
    assert_eq!(authority.sync.transport.put(wp, &slot, &new.bytes), Ok(()));
    assert_eq!(hse.sync.transport.get(wp, &slot), Ok(new.bytes));
}

#[test]
fn adr_0050_only_the_pc_a_grant_is_sealed_to_sets_it_aside_and_only_the_bytes_it_saw() {
    let (team, _server) = tender_on_server();
    let wp = team.workpack_id();
    let (authority, hse) = (team.peer(team.world.authority), team.peer(team.world.hse_lead));
    let listed = hse.sync.transport.list(wp).unwrap();
    let stored: Vec<_> = listed.iter().map(|name| (name, hse.sync.transport.get(wp, name).unwrap())).collect();
    assert!(stored.iter().any(|(name, _)| matches!(name.kind(), Some(ObjectKind::Event(_)))));
    assert!(stored.iter().any(|(name, _)| matches!(name.kind(), Some(ObjectKind::RecoveryGrant { .. }))));
    assert!(stored.iter().any(|(name, _)| matches!(name.kind(), Some(ObjectKind::Directory { .. }))));
    for pc in team.peers.values() {
        for (name, bytes) in &stored {
            let own_slot = name.kind() == Some(ObjectKind::KeyGrant { epoch: 1, device_id: pc.device_id() });
            let the_kits = matches!(name.kind(), Some(ObjectKind::RecoveryGrant { .. }));
            let may = own_slot || the_kits && pc.device_id() == authority.device_id();
            if !may {
                let refused = pc.sync.transport.set_aside(wp, name, bytes);
                assert_eq!(refused, Err(NOT_AUTHORISED), "{} sets aside {}", pc.key_id, name.as_str());
            }
        }
    }
    let to_hse = ObjectName::key_grant(1, hse.device_id());
    let held = hse.sync.transport.get(wp, &to_hse).unwrap();
    let key = authority.store.load(ContentKeyId { workpack_id: wp, epoch: 1 }).unwrap().unwrap();
    let hse_public = hse.identity.public().unwrap();
    let other = grant::issue(&key, GrantTo::Device(&hse_public), &authority.identity, None, team.entropy.as_ref());
    assert_eq!(authority.sync.transport.put(wp, &to_hse, &other.unwrap().bytes), Err(SERVER_CONFLICT));
    assert_eq!(hse.sync.transport.list(wp).unwrap(), listed, "nothing was taken out or replaced");
    assert_eq!(hse.sync.transport.get(wp, &to_hse), Ok(held.clone()));

    assert_eq!(hse.sync.transport.set_aside(wp, &to_hse, b"bytes the server does not hold"), Ok(()));
    assert_eq!(hse.sync.transport.get(wp, &to_hse), Ok(held.clone()), "other bytes than it saw stay");
    assert_eq!(hse.sync.transport.set_aside(wp, &to_hse, &held), Ok(()));
    assert!(!hse.sync.transport.list(wp).unwrap().contains(&to_hse), "the bytes it saw are set aside");
    authority.pull(wp);
    let granted_again = hse.sync.transport.get(wp, &to_hse).unwrap();
    assert_eq!(hse.sync.transport.set_aside(wp, &to_hse, &held), Ok(()), "the old bytes again");
    assert_eq!(hse.sync.transport.get(wp, &to_hse), Ok(granted_again), "leave the grant granted since");
}

#[test]
fn adr_0046_a_team_pc_puts_back_the_directory_it_holds_before_the_authoritys_pc_syncs() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let team = team_on_server(&listener);
    let created = team.world.events[0].clone();
    team.set_clocks(created.payload.written_at);
    team.write(created.payload.author_key_id, created.payload.body.clone());
    let wp = team.workpack_id();
    let _server = serve(listener, &team, wp);

    assert_eq!(team.peer(created.payload.author_key_id).sync.push().stopped, None);
    let report = team.peer(team.world.hse_lead).pull(wp);

    assert!(report.refused.is_empty(), "{report:?}");
    assert_eq!(report.put_back, [ObjectName::directory(1)]);
}

/// A copy as a backup tool takes it that keeps whole seconds only.
fn back_up(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            back_up(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
            let time = entry.metadata().unwrap().modified().unwrap();
            let seconds = time.duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs();
            let file = std::fs::File::options().write(true).open(&target).unwrap();
            file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)).unwrap();
        }
    }
}

/// The restore of docs/runbooks/operate-the-hosted-work-pack.md. The disk of the server is lost after the last backup,
/// and so is a PC that wrote since then. One sync of one other PC brings everything back.
#[test]
fn adr_0090_after_a_restore_one_sync_brings_back_what_the_backup_lacks_also_from_a_pc_that_is_gone() {
    let disk = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let team = team_on_server(&listener);
    let history = team.world.events.clone();
    team.set_clocks(history[0].payload.written_at);
    team.write(history[0].payload.author_key_id, history[0].payload.body.clone());
    let wp = team.workpack_id();
    let open = |name: &str| Arc::new(FsStore::open(&disk.path().join(name)).unwrap());
    let names = |store: &FsStore| -> BTreeSet<String> {
        store.index(wp, None, 10_000).unwrap().iter().map(|entry| entry.name.to_string()).collect()
    };

    let lost = open("lost");
    let server = serve_from(listener, &team, wp, lost.clone(), &[]);
    team.round(history[0].payload.author_key_id);
    team.replay(&history[1..history.len() / 2]);
    back_up(&disk.path().join("lost"), &disk.path().join("restored"));
    team.replay(&history[history.len() / 2..]);
    let gone = team.peer(team.world.finance_lead);
    let written = team.write_on(gone, team.next_version(gone, team.world.finance_section, 1));
    team.round(gone.key_id);
    let before = names(&lost);
    assert!(before.contains(&format!("events/{written}.json")), "{before:?}");
    drop(server);

    let restored = open("restored");
    assert!(names(&restored).len() + 3 < before.len(), "the backup is older");
    let _server = serve_from(TcpListener::bind(address).unwrap(), &team, wp, restored.clone(), &[gone.device_id()]);
    let report = team.peer(team.world.hse_lead).pull(wp);
    assert_eq!((report.refused, report.failed), (vec![], vec![]));
    assert_eq!(names(&restored), before);
}
