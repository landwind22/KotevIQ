//! Integration tests for `SiaStore`: decentralized Work Pack blob storage behind `workpack-api`
//! (ADR-0056). Exercises the `Store` contract, durable index restarts, fault injection, tampered
//! blob detection, concurrent writers, plaintext isolation, and a full multi-PC `HostedTransport`
//! tender sync over a real loopback socket.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

#[path = "../../../crates/kotev-sync/tests/common/mod.rs"]
mod pcs;

use std::io::ErrorKind;
use std::net::TcpListener;
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Barrier};
use std::time::Duration;

use kotev_app::ports::WorkPackStore as _;
use kotev_domain::ids::WorkpackId;
use kotev_sync::hosted::HostedTransport;
use kotev_testkit::fakes::ManualClock;
use kotev_testkit::fixtures::{event, id, version};
use kotev_workpack_api::sia_store::{InMemorySiaClient, SiaBlobClient, SiaConfig, SiaObjectRef, SiaStore};
use kotev_workpack_api::{App, IndexEntry, ObjectName, Put, Registry, Store, StoreError, router};
use pcs::{Team, scripted};
use tokio::runtime::Runtime;

const NOW: u64 = 1_795_262_190_981;

fn wp(n: u64) -> WorkpackId {
    kotev_testkit::fixtures::workpack(n)
}

fn stored_at(entries: &[IndexEntry]) -> Vec<u64> {
    entries.iter().map(|entry| entry.stored_at).collect()
}

#[test]
fn adr_0056_sia_store_keeps_the_store_contract_and_unpins_deleted_objects() {
    let client = Arc::new(InMemorySiaClient::new(SiaConfig::default()));
    let store = SiaStore::in_memory(Arc::clone(&client)).unwrap();
    let (a, b, c) =
        (ObjectName::Event(event(1)), ObjectName::SectionVersion(version(2)), ObjectName::RecoveryGrant { epoch: 1 });

    assert_eq!(store.get(wp(50), a).unwrap(), None);
    assert_eq!(store.put(wp(50), a, b"first", NOW).unwrap(), Put::Created);
    assert_eq!(store.put(wp(50), a, b"first", NOW + 9).unwrap(), Put::AlreadyStored);
    assert_eq!(store.put(wp(50), a, b"other", NOW + 9).unwrap(), Put::Conflict);
    assert_eq!(store.get(wp(50), a).unwrap().as_deref(), Some(&b"first"[..]));
    assert_eq!(client.stats().pinned_objects, 1, "idempotent and conflicting puts pin nothing extra");

    // Monotonic stored_at even when server clock stands still or moves backwards.
    assert_eq!(store.put(wp(50), b, b"22", NOW).unwrap(), Put::Created);
    assert_eq!(store.put(wp(50), c, b"333", NOW - 60_000).unwrap(), Put::Created);
    let all = store.index(wp(50), None, 10).unwrap();
    assert_eq!(all.iter().map(|e| (e.name, e.size)).collect::<Vec<_>>(), [(a, 5), (b, 2), (c, 3)]);
    assert_eq!(stored_at(&all), [NOW, NOW + 1, NOW + 2]);
    assert_eq!(store.index(wp(50), Some(NOW), 10).unwrap(), all[1..]);
    assert_eq!(store.index(wp(50), None, 2).unwrap(), all[..2]);
    assert_eq!(store.index(wp(50), Some(NOW + 2), 10).unwrap(), []);

    // Separate Work Pack namespaces and compare-and-swap set_aside.
    assert_eq!(store.get(wp(51), a).unwrap(), None);
    assert_eq!(store.put(wp(51), a, b"theirs", NOW).unwrap(), Put::Created);
    let grant = ObjectName::KeyGrant { epoch: 1, device_id: id(103) };
    assert_eq!(store.put(wp(51), grant, b"wrong key", NOW).unwrap(), Put::Created);
    store.set_aside(wp(51), grant, b"other key").unwrap();
    assert_eq!(store.get(wp(51), grant).unwrap().as_deref(), Some(&b"wrong key"[..]));
    store.set_aside(wp(51), grant, b"wrong key").unwrap();
    store.set_aside(wp(51), grant, b"wrong key").unwrap();
    assert_eq!(store.get(wp(51), grant).unwrap(), None);
    assert_eq!(store.index(wp(51), None, 10).unwrap().iter().map(|e| e.name).collect::<Vec<_>>(), [a]);
    assert_eq!(store.put(wp(51), grant, b"right key", NOW).unwrap(), Put::Created);
    assert_eq!(store.get(wp(51), grant).unwrap().as_deref(), Some(&b"right key"[..]));

    // Deletion tombstones the Work Pack and unpins its Sia objects without touching other packs.
    let before_delete = client.stats();
    assert_eq!(before_delete.pinned_objects, 5);
    store.delete(wp(50)).unwrap();
    assert_eq!(store.get(wp(50), a).unwrap(), None);
    assert_eq!(store.index(wp(50), None, 10).unwrap(), []);
    assert_eq!(store.put(wp(50), a, b"first", NOW).unwrap(), Put::WorkpackDeleted);
    assert_eq!(store.get(wp(50), a).unwrap(), None);
    store.delete(wp(50)).unwrap();
    assert_eq!(store.get(wp(51), a).unwrap().as_deref(), Some(&b"theirs"[..]));
    assert_eq!(client.stats().pinned_objects, 2, "three objects from wp(50) were unpinned");
    assert!(client.stats().unpins >= 4, "set_aside + three deleted objects unpinned");
}

#[test]
fn adr_0056_sia_store_persists_index_and_tombstones_across_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let client = Arc::new(InMemorySiaClient::new(SiaConfig::default()));

    {
        let store = SiaStore::open(dir.path(), Arc::clone(&client)).unwrap();
        assert_eq!(store.put(wp(60), ObjectName::Event(event(1)), b"evt-1", NOW).unwrap(), Put::Created);
        assert_eq!(store.put(wp(61), ObjectName::Event(event(2)), b"evt-2", NOW).unwrap(), Put::Created);
        store.delete(wp(61)).unwrap();
    }

    let reopened = SiaStore::open(dir.path(), Arc::clone(&client)).unwrap();
    assert_eq!(reopened.get(wp(60), ObjectName::Event(event(1))).unwrap().as_deref(), Some(&b"evt-1"[..]));
    // Clock stepped backwards while offline: stored_at stays strictly monotonic.
    assert_eq!(reopened.put(wp(60), ObjectName::Event(event(3)), b"evt-3", NOW - 3_600_000).unwrap(), Put::Created);
    assert_eq!(stored_at(&reopened.index(wp(60), None, 10).unwrap()), [NOW, NOW + 1]);
    assert_eq!(reopened.put(wp(61), ObjectName::Event(event(4)), b"nope", NOW).unwrap(), Put::WorkpackDeleted);
    assert_eq!(reopened.get(wp(61), ObjectName::Event(event(2))).unwrap(), None);
}

#[test]
fn adr_0056_sia_store_rejects_failed_uploads_and_tampered_downloads() {
    let client = Arc::new(InMemorySiaClient::new(SiaConfig::default()));
    let store = SiaStore::in_memory(Arc::clone(&client)).unwrap();
    let name = ObjectName::Event(event(7));

    client.fail_next_upload(ErrorKind::ConnectionRefused);
    assert_eq!(store.put(wp(70), name, b"sealed", NOW), Err(StoreError(ErrorKind::ConnectionRefused)));
    assert_eq!(store.get(wp(70), name).unwrap(), None, "failed upload commits no index row");
    assert_eq!(store.index(wp(70), None, 10).unwrap(), []);

    assert_eq!(store.put(wp(70), name, b"sealed-good", NOW).unwrap(), Put::Created);
    let obj_ref = client.pinned_refs()[0].clone();
    client.corrupt_blob(&obj_ref.id, b"sealed-evil");
    assert_eq!(
        store.get(wp(70), name),
        Err(StoreError(ErrorKind::InvalidData)),
        "tampered bytes from the Sia host fail integrity verification"
    );
}

#[test]
fn adr_0056_racing_writers_clean_up_unreferenced_sia_pins() {
    let client = Arc::new(InMemorySiaClient::new(SiaConfig::default()));
    let store = Arc::new(SiaStore::in_memory(Arc::clone(&client)).unwrap());
    let name = ObjectName::SectionVersion(version(9));
    let start = Arc::new(Barrier::new(8));
    let writers: Vec<_> = (0..8u8)
        .map(|n| {
            let (store, start) = (Arc::clone(&store), Arc::clone(&start));
            std::thread::spawn(move || {
                let body = vec![if n < 4 { 0 } else { n }; 64 * 1024];
                start.wait();
                (body.clone(), store.put(wp(80), name, &body, NOW).unwrap())
            })
        })
        .collect();
    let outcomes: Vec<_> = writers.into_iter().map(|w| w.join().unwrap()).collect();

    let created: Vec<_> = outcomes.iter().filter(|(_, out)| *out == Put::Created).collect();
    assert_eq!(created.len(), 1);
    let winner = &created[0].0;
    assert_eq!(store.get(wp(80), name).unwrap().as_ref(), Some(winner));
    for (body, out) in &outcomes {
        let expected = if body == winner { [Put::Created, Put::AlreadyStored] } else { [Put::Conflict; 2] };
        assert!(expected.contains(out), "{out:?}");
    }
    assert_eq!(client.stats().pinned_objects, 1, "losing concurrent uploads were unpinned");
}

#[test]
fn fr_103_a_scripted_team_syncs_a_whole_tender_through_workpack_api_backed_by_sia_store() {
    let index_dir = tempfile::tempdir().unwrap();
    let sia = Arc::new(InMemorySiaClient::new(SiaConfig {
        data_shards: 10,
        parity_shards: 20,
        packed_slab_bytes: 4 * 1024 * 1024,
    }));
    let store = Arc::new(SiaStore::open(index_dir.path(), Arc::clone(&sia)).unwrap());

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let world = scripted();
    let (base_url, now_ts) = (format!("http://{}", listener.local_addr().unwrap()), world.now);
    let team = Team::new(world, move |identity| {
        let clock = Arc::new(ManualClock::at(now_ts));
        Arc::new(HostedTransport::new(&base_url, identity.clone(), clock, Duration::from_secs(10)).unwrap())
    });

    let created = team.world.events[0].clone();
    team.set_clocks(created.payload.written_at);
    team.write(created.payload.author_key_id, created.payload.body.clone());
    let workpack_id = team.workpack_id();

    let authority = team.peer(team.world.authority).device_id();
    let devices: Vec<_> = team.peers.values().map(|pc| pc.identity.public().unwrap()).collect();
    let others: Vec<_> = devices.iter().map(|d| d.device_id).filter(|id| *id != authority).collect();
    let registry_json = serde_json::json!({
        "devices": devices,
        "workpacks": [{ "workpack_id": workpack_id, "authority_device_id": authority, "team_device_ids": others }],
    });
    let registry = Registry::from_json(&serde_json::to_vec(&registry_json).unwrap()).unwrap();
    let server_now = u64::try_from(team.world.now.get()).unwrap();
    let app = App::new(registry, store.clone(), Arc::new(move || server_now));

    let runtime = Runtime::new().unwrap();
    listener.set_nonblocking(true).unwrap();
    let async_listener = runtime.block_on(async { tokio::net::TcpListener::from_std(listener) }).unwrap();
    runtime.spawn(axum::serve(async_listener, router(app)).into_future());

    // Push creation + grants + directory, then replay the whole scripted tender across all PCs.
    team.round(created.payload.author_key_id);
    team.replay(&team.world.events[1..]);

    let expected_events = team.world.events.len();
    for pc in team.peers.values() {
        assert_eq!(pc.store.event_ids(workpack_id).unwrap().len(), expected_events, "every PC holds every event");
    }

    let stats = sia.stats();
    assert!(stats.pinned_objects >= expected_events, "every event and grant is pinned on Sia: {stats:?}");
    assert!(stats.estimated_slabs >= 1, "packed upload batches small events into slabs: {stats:?}");
    assert!(
        sia.pinned_refs().iter().all(|r| {
            let bytes = sia.download(r).unwrap();
            !bytes.windows(b"Pipeline".len()).any(|w| w == b"Pipeline")
        }),
        "only ciphertext reaches Sia blobs"
    );

    // Deleting the Work Pack tombstones it and unpins every Sia blob.
    store.delete(workpack_id).unwrap();
    assert_eq!(sia.stats().pinned_objects, 0);
}

#[test]
fn adr_0056_a_deletion_interrupted_by_sia_error_leaves_nothing_readable_and_retry_after_restart_unpins_all() {
    let dir = tempfile::tempdir().unwrap();
    let client = Arc::new(InMemorySiaClient::new(SiaConfig::default()));
    let (a, b) = (ObjectName::Event(event(10)), ObjectName::Event(event(11)));

    {
        let store = SiaStore::open(dir.path(), Arc::clone(&client)).unwrap();
        assert_eq!(store.put(wp(90), a, b"evt-a", NOW).unwrap(), Put::Created);
        assert_eq!(store.put(wp(90), b, b"evt-b", NOW).unwrap(), Put::Created);

        // First Sia unpin fails with a transient network error; the second still succeeds.
        client.fail_next_delete(ErrorKind::ConnectionReset);
        assert_eq!(store.delete(wp(90)), Err(StoreError(ErrorKind::ConnectionReset)));

        // The tombstone is already durable: nothing is readable or writable.
        assert_eq!(store.get(wp(90), a).unwrap(), None);
        assert_eq!(store.get(wp(90), b).unwrap(), None);
        assert_eq!(store.index(wp(90), None, 10).unwrap(), []);
        assert_eq!(store.put(wp(90), ObjectName::Event(event(12)), b"evt-c", NOW).unwrap(), Put::WorkpackDeleted);
        assert_eq!(client.stats().pinned_objects, 1, "one blob failed to unpin and stayed tracked");
    }

    // Even across a full server restart, retrying `delete` unpins the remaining blob cleanly.
    let reopened = SiaStore::open(dir.path(), Arc::clone(&client)).unwrap();
    assert_eq!(reopened.get(wp(90), a).unwrap(), None);
    reopened.delete(wp(90)).unwrap();
    assert_eq!(client.stats().pinned_objects, 0, "retry after restart unpinned the remaining blob");
}

#[test]
fn adr_0056_corrupt_sia_index_is_refused_on_open() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("sia-index.json"), b"{truncated-json").unwrap();
    let client = Arc::new(InMemorySiaClient::new(SiaConfig::default()));
    assert_eq!(SiaStore::open(dir.path(), client).unwrap_err(), StoreError(ErrorKind::InvalidData));
}

#[derive(Debug)]
struct BarrierDownloadClient {
    inner: Arc<InMemorySiaClient>,
    entered_download: Arc<Barrier>,
    allow_download: Arc<Barrier>,
}

impl SiaBlobClient for BarrierDownloadClient {
    fn upload_and_pin(&self, bytes: &[u8]) -> Result<SiaObjectRef, StoreError> {
        self.inner.upload_and_pin(bytes)
    }

    fn download(&self, object: &SiaObjectRef) -> Result<Vec<u8>, StoreError> {
        self.entered_download.wait();
        self.allow_download.wait();
        self.inner.download(object)
    }

    fn delete(&self, object: &SiaObjectRef) -> Result<(), StoreError> {
        self.inner.delete(object)
    }
}

#[test]
fn adr_0056_concurrent_get_and_set_aside_returns_none_instead_of_not_found_error() {
    let inner = Arc::new(InMemorySiaClient::new(SiaConfig::default()));
    let entered = Arc::new(Barrier::new(2));
    let allow = Arc::new(Barrier::new(2));
    let client = Arc::new(BarrierDownloadClient {
        inner: Arc::clone(&inner),
        entered_download: Arc::clone(&entered),
        allow_download: Arc::clone(&allow),
    });
    let store = Arc::new(SiaStore::in_memory(client).unwrap());
    let grant = ObjectName::KeyGrant { epoch: 1, device_id: id(103) };
    assert_eq!(store.put(wp(95), grant, b"grant-bytes", NOW).unwrap(), Put::Created);

    let reader_store = Arc::clone(&store);
    let reader = std::thread::spawn(move || reader_store.get(wp(95), grant));

    // Wait until `get` has read the index and entered `client.download`, then set the grant aside.
    entered.wait();
    store.set_aside(wp(95), grant, b"grant-bytes").unwrap();
    allow.wait();

    assert_eq!(reader.join().unwrap(), Ok(None), "concurrent removal yields 404/None, not 500/Err");
}

#[test]
fn adr_0056_missing_live_blob_in_sia_still_returns_not_found_error() {
    let client = Arc::new(InMemorySiaClient::new(SiaConfig::default()));
    let store = SiaStore::in_memory(Arc::clone(&client)).unwrap();
    let name = ObjectName::Event(event(99));
    assert_eq!(store.put(wp(96), name, b"evt-live", NOW).unwrap(), Put::Created);

    let obj_ref = client.pinned_refs()[0].clone();
    client.drop_blob(&obj_ref.id);
    assert_eq!(
        store.get(wp(96), name),
        Err(StoreError(ErrorKind::NotFound)),
        "unexpected backend blob loss is reported as an error, never masked as None"
    );
}

/// The operator takes a 0 for the end of the last sealed key of a deleted tender.
#[test]
fn adr_0086_a_queue_that_cannot_be_counted_is_not_an_empty_one() {
    let dir = tempfile::tempdir().unwrap();
    let store = SiaStore::open(dir.path(), Arc::new(InMemorySiaClient::new(SiaConfig::default()))).unwrap();
    let pending = || store.metrics_snapshot().unwrap().pending_unpins;
    assert_eq!(pending(), Some(0));
    let index = rusqlite::Connection::open(dir.path().join("sia-index.sqlite")).unwrap();
    index.execute_batch("ALTER TABLE pending_unpins RENAME TO elsewhere").unwrap();
    assert_eq!(pending(), None);
}

#[test]
fn adr_0056_failed_set_aside_unpin_is_queued_in_sqlite_wal_and_reclaimed_after_restart() {
    let dir = tempfile::tempdir().unwrap();
    let client = Arc::new(InMemorySiaClient::new(SiaConfig::default()));
    let grant = ObjectName::KeyGrant { epoch: 1, device_id: id(103) };

    {
        let store = SiaStore::open(dir.path(), Arc::clone(&client)).unwrap();
        assert_eq!(store.put(wp(97), grant, b"stale-grant", NOW).unwrap(), Put::Created);
        assert_eq!(client.stats().pinned_objects, 1);

        client.fail_next_delete(ErrorKind::TimedOut);
        store.set_aside(wp(97), grant, b"stale-grant").unwrap();
        assert_eq!(store.get(wp(97), grant).unwrap(), None);
        assert_eq!(client.stats().pinned_objects, 1, "failed unpin stays pinned until GC drains it");
        assert_eq!(store.pending_unpins_count().unwrap(), 1);
    }

    let reopened = SiaStore::open(dir.path(), Arc::clone(&client)).unwrap();
    assert_eq!(reopened.pending_unpins_count().unwrap(), 1);
    assert_eq!(reopened.drain_pending_unpins().unwrap(), 1);
    assert_eq!(reopened.pending_unpins_count().unwrap(), 0);
    assert_eq!(client.stats().pinned_objects, 0, "durable pending_unpins queue reclaimed the orphaned Sia blob");
}

#[derive(Debug)]
struct StopsAtTheUnpin(Arc<InMemorySiaClient>);

impl SiaBlobClient for StopsAtTheUnpin {
    fn upload_and_pin(&self, bytes: &[u8]) -> Result<SiaObjectRef, StoreError> {
        self.0.upload_and_pin(bytes)
    }

    fn download(&self, object: &SiaObjectRef) -> Result<Vec<u8>, StoreError> {
        self.0.download(object)
    }

    fn delete(&self, _object: &SiaObjectRef) -> Result<(), StoreError> {
        std::panic::resume_unwind(Box::new("the process stops here"))
    }
}

/// The process stops between the deletion of the name and the unpin, here because the client panics.
#[test]
fn adr_0086_a_crash_before_the_unpin_leaves_no_sealed_key_that_nothing_names() {
    let dir = tempfile::tempdir().unwrap();
    let client = Arc::new(InMemorySiaClient::new(SiaConfig::default()));
    let grant = ObjectName::KeyGrant { epoch: 1, device_id: id(104) };
    {
        let store = SiaStore::open(dir.path(), Arc::new(StopsAtTheUnpin(Arc::clone(&client)))).unwrap();
        assert_eq!(store.put(wp(98), grant, b"sealed-key", NOW).unwrap(), Put::Created);
        let stopped = std::panic::catch_unwind(AssertUnwindSafe(|| store.set_aside(wp(98), grant, b"sealed-key")));
        assert!(stopped.is_err());
    }
    let reopened = SiaStore::open(dir.path(), Arc::clone(&client)).unwrap();
    assert_eq!(reopened.get(wp(98), grant).unwrap(), None);
    assert_eq!(reopened.drain_pending_unpins().unwrap(), 1);
    assert_eq!(client.stats().pinned_objects, 0);
}
