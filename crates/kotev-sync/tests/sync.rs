#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! Sync rounds between simulated PCs through a real shared folder in a temporary directory.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use common::{CRASHED, Flaky, Team, content, scripted, shared_folder, team_on};
use kotev_app::ports::{ObjectName, PortErrorKind, Transport};
use kotev_crypto::{envelope, object};
use kotev_domain::event::RecordedEvent;
use kotev_domain::ids::{EventId, VersionId};
use kotev_domain::tender::DocKind;
use kotev_sync::folder::FolderTransport;
use kotev_sync::round::{SECTION_FILE_MISSING, SECTION_FILE_NOT_LISTED};
use kotev_sync::{PullReport, PushReport};
use kotev_testkit::World;
use kotev_testkit::fixtures::event;
use tempfile::TempDir;

/// Every file under `dir`, by path, with its bytes.
fn files_under(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(next) = stack.pop() {
        for entry in fs::read_dir(next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                files.insert(path.clone(), fs::read(&path).unwrap());
            }
        }
    }
    files
}

fn event_file(dir: &TempDir, team: &Team, event_id: EventId) -> PathBuf {
    dir.path().join(team.workpack_id().to_string()).join(ObjectName::event(event_id).as_str())
}

/// Runs one scripted event on its author's PC without syncing.
fn write(team: &Team, event: &RecordedEvent) -> EventId {
    team.set_clocks(event.payload.written_at);
    team.write(event.payload.author_key_id, event.payload.body.clone())
}

fn sorted<T: Ord + Clone>(items: &[T]) -> Vec<T> {
    items.iter().cloned().collect::<BTreeSet<_>>().into_iter().collect()
}

#[test]
fn uc_06_pcs_exchange_a_scripted_tender_through_a_shared_folder_and_reach_the_same_state() {
    let (dir, transport) = shared_folder();
    let world = scripted();
    let team = team_on(world.clone(), &transport);

    team.replay(&world.events);

    let folds: Vec<_> = team.peers.keys().map(|key| team.fold(*key)).collect();
    for fold in &folds {
        assert_eq!(fold.state, folds[0].state);
        assert_eq!(fold.applied().count(), world.events.len());
        assert!(fold.rejected().next().is_none() && fold.waiting.is_empty());
    }
    let version_id: VersionId = folds[0].state.sections[&world.hse_section].versions.last().unwrap().version_id;
    let draft = team.peer(world.hse_lead).files.draft(team.workpack_id(), version_id).unwrap();
    for peer in team.peers.values() {
        assert_eq!(
            peer.files.draft(team.workpack_id(), version_id).as_ref(),
            Some(&draft),
            "every PC holds the decrypted section"
        );
        assert_eq!(peer.queued(), Vec::new());
    }
    for (path, bytes) in files_under(dir.path()) {
        let text = String::from_utf8_lossy(&bytes);
        for readable in ["HSE plan", "Gas Pipeline", "ITT Volume 1", "valid certificate", "TenderCreated"] {
            assert!(!text.contains(readable), "{readable} readable in {}", path.display());
        }
    }
}

#[test]
fn uc_06_events_written_offline_upload_later_in_order() {
    let (_dir, folder) = shared_folder();
    let transport = Arc::new(Flaky::new(FolderTransport::clone(&folder)));
    let mut script = World::new();
    script.create_tender();
    for pages in [10, 20, 30] {
        script.add_document(DocKind::Main, pages);
    }
    let shared: Arc<dyn Transport> = transport.clone();
    let team = Team::new(script.clone(), move |_| shared.clone());
    let (bid_manager, hse) = (script.bid_manager, script.hse_lead);
    write(&team, &script.events[0]);
    team.round(bid_manager);

    transport.allow_puts(0);
    let written: Vec<EventId> = script.events[1..].iter().map(|event| write(&team, event)).collect();
    let offline = team.peer(bid_manager).sync.push();
    assert_eq!(offline.uploaded, Vec::<EventId>::new());
    assert_eq!(offline.stopped.map(|e| e.kind), Some(PortErrorKind::Unavailable));

    transport.allow_puts(1);
    let partial = team.peer(bid_manager).sync.push();
    assert_eq!(partial.uploaded, written[..1], "the oldest leaves first");
    assert!(partial.stopped.is_some());
    assert_eq!(team.peer(bid_manager).queued(), written[1..], "the rest stays queued in order");

    transport.allow_puts(usize::MAX);
    let resumed = team.peer(bid_manager).sync.push();
    assert_eq!(resumed.uploaded, written[1..]);
    assert_eq!(resumed.stopped, None);

    let pulled = team.peer(hse).sync.pull(team.workpack_id()).unwrap();
    assert_eq!(sorted(&pulled.stored), sorted(&written));
    assert_eq!(team.fold(hse).state, team.fold(bid_manager).state);
}

#[test]
fn n_17_a_tampered_envelope_is_refused_and_reported_while_the_others_still_apply() {
    let (dir, transport) = shared_folder();
    let mut script = World::new();
    script.create_tender();
    for pages in [10, 20, 30] {
        script.add_document(DocKind::Main, pages);
    }
    let team = team_on(script.clone(), &transport);
    let (bid_manager, hse) = (script.bid_manager, script.hse_lead);
    write(&team, &script.events[0]);
    team.round(bid_manager);
    let docs: Vec<EventId> = script.events[1..].iter().map(|event| write(&team, event)).collect();
    assert_eq!(team.peer(bid_manager).sync.push().stopped, None);

    // One byte of the middle envelope's ciphertext changed in the folder.
    let tampered = event_file(&dir, &team, docs[1]);
    let mut bytes = fs::read(&tampered).unwrap();
    let at = bytes.windows(14).position(|w| w == b"\"ciphertext\":\"").unwrap() + 14;
    bytes[at] = if bytes[at] == b'A' { b'B' } else { b'A' };
    fs::write(&tampered, bytes).unwrap();
    // A valid envelope copied under another event's name.
    let renamed = event(9_999_999);
    fs::copy(event_file(&dir, &team, docs[0]), event_file(&dir, &team, renamed)).unwrap();

    let report = team.peer(hse).sync.pull(team.workpack_id()).unwrap();

    let mut refused = report.refused.clone();
    refused.sort_by(|a, b| a.0.cmp(&b.0));
    let mut expected =
        vec![(ObjectName::event(docs[1]), envelope::BAD_SIGNATURE), (ObjectName::event(renamed), envelope::WRONG_NAME)];
    expected.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(refused, expected, "names are hashes, so the listing has no time order");
    assert_eq!(sorted(&report.stored), sorted(&[docs[0], docs[2]]));
    assert_eq!(report.pending, vec![docs[2]], "the last document waits for the refused one, its parent");
    assert!(team.fold(hse).applied().any(|e| e == docs[0]));
}

/// Finding F8 of the unit 2b review, for a section file: one overwrite is caught before
/// decrypting, set aside, and put back by the PC that holds the version.
#[test]
fn ransomware_a_section_file_overwritten_in_the_folder_is_caught_before_decrypting_and_put_back() {
    let (dir, transport) = shared_folder();
    let world = scripted();
    let team = team_on(world.clone(), &transport);
    let (publish, manifest) = (&world.events[world.events.len() - 2], &world.events[world.events.len() - 1]);
    team.replay(&world.events[..world.events.len() - 2]);
    write(&team, publish);
    write(&team, manifest);
    assert_eq!(team.peer(world.hse_lead).sync.push().stopped, None);

    let state = team.fold(world.hse_lead).state;
    let version_id = state.sections[&world.hse_section].versions.last().unwrap().version_id;
    let name = ObjectName::section_version(version_id);
    let file = dir.path().join(team.workpack_id().to_string()).join(name.as_str());
    let original = fs::read(&file).unwrap();
    fs::write(&file, vec![0x5a; original.len()]).unwrap();

    let bid_manager = team.peer(world.bid_manager);
    let report = bid_manager.sync.pull(team.workpack_id()).unwrap();
    assert_eq!(report.refused, vec![(name.clone(), object::OBJECT_FINGERPRINT)]);
    assert_eq!(report.stored.len(), 2, "the events themselves still arrive");
    assert_eq!(bid_manager.files.draft(team.workpack_id(), version_id), None);
    assert!(!file.exists(), "bytes that are not the version's are set aside");

    let report = bid_manager.sync.pull(team.workpack_id()).unwrap();
    assert_eq!(report.waiting, vec![(name.clone(), SECTION_FILE_NOT_LISTED)]);
    assert_eq!(team.peer(world.hse_lead).pull(team.workpack_id()).put_back, vec![name.clone()]);
    assert_eq!(fs::read(&file).unwrap(), original);
    let report = bid_manager.sync.pull(team.workpack_id()).unwrap();
    assert_eq!(report.section_files, vec![version_id]);
    assert_eq!(
        bid_manager.files.draft(team.workpack_id(), version_id),
        team.peer(world.hse_lead).files.draft(team.workpack_id(), version_id)
    );
}

#[test]
fn a_foreign_file_in_the_folder_is_ignored() {
    let (dir, transport) = shared_folder();
    let mut script = World::new();
    script.create_tender();
    let team = team_on(script.clone(), &transport);
    let created = write(&team, &script.events[0]);
    team.round(script.bid_manager);

    let pack = dir.path().join(team.workpack_id().to_string());
    let real = ObjectName::event(created).as_str().trim_start_matches("events/").trim_end_matches(".json").to_owned();
    let foreign = [
        dir.path().join("desktop.ini"),
        pack.join("desktop.ini"),
        pack.join("events/Thumbs.db"),
        pack.join(format!("events/{real} (conflicted copy 2026-11-26).json")),
        pack.join(format!("events/{real}.sync-conflict-20261126-120000-ABCDEFG.json")),
        pack.join(format!("events/.syncthing.{real}.json.tmp")),
        pack.join(format!("events/{}.json", real.to_uppercase())),
        pack.join(format!("objects/{real}.json")),
        pack.join("keys/1-everyone.json"),
        pack.join("directory/latest.json"),
        pack.join("directory/01.json"),
    ];
    for path in &foreign {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"not ours").unwrap();
    }
    fs::create_dir_all(pack.join("events/archive")).unwrap();
    fs::create_dir_all(pack.join(format!("events/{}.json", event(9_999_998)))).unwrap();

    assert_eq!(content(&transport.list(team.workpack_id()).unwrap()), vec![ObjectName::event(created)]);
    for key in [script.hse_lead, script.finance_lead] {
        assert_eq!(team.peer(key).sync.pull(team.workpack_id()).unwrap(), PullReport::default());
    }
}

#[test]
fn pushing_twice_and_pulling_twice_change_nothing() {
    let (dir, transport) = shared_folder();
    let world = scripted();
    let team = team_on(world.clone(), &transport);
    team.replay(&world.events);
    let folder_before = files_under(dir.path());
    let folds_before: Vec<_> = team.peers.keys().map(|key| team.fold(*key)).collect();

    for _ in 0..2 {
        for peer in team.peers.values() {
            let pushed = peer.sync.push();
            assert!(pushed.uploaded.is_empty() && pushed.stopped.is_none());
            assert_eq!(peer.sync.pull(team.workpack_id()).unwrap(), PullReport::default());
        }
    }

    assert_eq!(files_under(dir.path()), folder_before);
    let folds_after: Vec<_> = team.peers.keys().map(|key| team.fold(*key)).collect();
    assert_eq!(folds_after, folds_before);
}

#[test]
fn a_push_retried_after_a_crash_finds_its_own_upload_although_sealing_draws_a_new_nonce() {
    let (dir, transport) = shared_folder();
    let mut script = World::new();
    script.create_tender();
    script.add_document(DocKind::Main, 10);
    let team = team_on(script.clone(), &transport);
    let bid_manager = team.peer(script.bid_manager);
    let created = write(&team, &script.events[0]);
    let crashing = &bid_manager.sync;
    bid_manager.events.lose_marks.store(1, Ordering::SeqCst);

    let crashed = crashing.push();
    assert_eq!((crashed.uploaded.len(), crashed.stopped), (0, Some(CRASHED)));
    let first_upload = fs::read(event_file(&dir, &team, created)).unwrap();

    let retried = crashing.push();
    assert_eq!((retried.uploaded, retried.stopped), (vec![created], None));
    assert_eq!(fs::read(event_file(&dir, &team, created)).unwrap(), first_upload, "the stored envelope is untouched");

    // Another envelope already sits under the next event's name. No device signed it for that
    // name, so the push sets it aside and puts its own.
    let added = write(&team, &script.events[1]);
    fs::copy(event_file(&dir, &team, created), event_file(&dir, &team, added)).unwrap();
    let repaired = bid_manager.sync.push();
    assert_eq!((repaired.uploaded, repaired.stopped), (vec![added], None));
    assert_ne!(fs::read(event_file(&dir, &team, added)).unwrap(), first_upload, "the copy is set aside");
    assert_eq!(team.peer(script.hse_lead).pull(team.workpack_id()).stored.len(), 2, "both events open");
}

/// A batch is stored keyed by its Work Pack and each event's name, so no other Work Pack can
/// make the store refuse one event of it. A batch that fails for another reason, a full disk,
/// is reported whole and fetched again by the next pull.
#[test]
fn delivery_a_batch_the_store_refuses_is_reported_and_taken_by_the_next_pull() {
    let (_dir, transport) = shared_folder();
    let mut script = World::new();
    script.create_tender();
    script.add_document(DocKind::Main, 10);
    script.add_document(DocKind::Main, 20);
    let team = team_on(script.clone(), &transport);
    let written: Vec<EventId> = script.events.iter().map(|event| write(&team, event)).collect();
    assert_eq!(team.peer(script.bid_manager).sync.push().stopped, None);

    let hse = team.peer(script.hse_lead);
    hse.events.fail_commits.store(1, Ordering::SeqCst);
    let report = hse.sync.pull(team.workpack_id()).unwrap();
    assert_eq!(report.stored, Vec::new());
    assert_eq!(sorted(&report.failed.iter().map(|(id, _)| *id).collect::<Vec<_>>()), sorted(&written));

    let report = hse.sync.pull(team.workpack_id()).unwrap();
    assert_eq!(sorted(&report.stored), sorted(&written));
    assert_eq!(report.failed, Vec::new());
    assert_eq!(team.fold(script.hse_lead).applied().count(), written.len());
}

#[test]
fn uc_06_a_version_whose_local_file_is_altered_or_missing_does_not_leave() {
    let (_dir, transport) = shared_folder();
    let world = scripted();
    let team = team_on(world.clone(), &transport);
    team.replay(&world.events[..world.events.len() - 2]);
    write(&team, &world.events[world.events.len() - 2]);
    let hse = team.peer(world.hse_lead);
    let version_id = team.fold(world.hse_lead).state.sections[&world.hse_section].versions.last().unwrap().version_id;

    hse.files.keep(team.workpack_id(), version_id, b"not what the event fingerprints", b"");
    assert_eq!(hse.sync.push(), PushReport { uploaded: Vec::new(), stopped: Some(object::OBJECT_FINGERPRINT) });
    hse.files.forget(team.workpack_id(), version_id);
    assert_eq!(hse.sync.push(), PushReport { uploaded: Vec::new(), stopped: Some(SECTION_FILE_MISSING) });
    let stored = content(&transport.list(team.workpack_id()).unwrap());
    assert_eq!(stored.len(), world.events.len() - 2, "nothing of it left");
    assert_eq!(hse.queued().len(), 1, "it stays queued");
}

/// Finding F11 of the unit 2b review: a sync runs on every Work Pack every few minutes, so one
/// that brings nothing new reads only names, events of a type and events first held lately,
/// never the whole Work Pack: not to pull, not to put back, not to measure the clock, not to ask
/// whether a retention shred is due.
#[test]
fn f11_a_sync_that_brings_nothing_new_reads_no_work_pack_in_full() {
    let (_dir, transport) = shared_folder();
    let world = scripted();
    let team = team_on(world.clone(), &transport);
    team.replay(&world.events);
    let wp = team.workpack_id();
    for _ in 0..2 {
        for peer in team.peers.values() {
            assert_eq!(peer.sync.push().stopped, None);
            peer.pull(wp);
        }
    }
    for (key, peer) in &team.peers {
        peer.events.full_reads.store(0, Ordering::SeqCst);
        let report = peer.pull(wp);
        assert!(report.stored.is_empty() && report.put_back.is_empty(), "{key}: nothing new: {report:?}");
        peer.service.clock_offset(&[wp], peer.device_id()).unwrap();
        assert!(peer.service.confirm_retention_shred(wp, &peer.actor()).is_err(), "no request");
        assert_eq!(peer.events.full_reads.load(Ordering::SeqCst), 0, "{key}: whole Work Pack reads");
    }
}
