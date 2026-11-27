#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! The key vault and the pinned directory in the encrypted store file.

mod common;

use std::fs;
use std::path::Path;
use std::sync::Arc;

use common::{KEY, raw, temp_store};
use kotev_app::ports::PortErrorKind;
use kotev_crypto::content_key::ContentKeyId;
use kotev_crypto::enrolment::{PinStore, Pinned};
use kotev_crypto::entropy::SeededEntropy;
use kotev_crypto::vault::KEY_CONFLICT;
use kotev_crypto::{ContentKey, DeviceIdentity, KeyVault, VerifyingKey};
use kotev_domain::ids::WorkpackId;
use kotev_store::Store;
use kotev_testkit::fakes::FakeDigest;
use kotev_testkit::fixtures::id;

fn reopen(path: &Path) -> Store {
    Store::open(path, &KEY, Arc::new(FakeDigest)).unwrap()
}

fn key(workpack: u64, epoch: u32, entropy: &SeededEntropy) -> ContentKey {
    let first = ContentKey::first(id(workpack), entropy).unwrap();
    ContentKey::from_keystore_bytes(ContentKeyId { workpack_id: id(workpack), epoch }, &first.to_keystore_bytes())
}

fn holds(haystack: &[u8], key: &ContentKey) -> bool {
    haystack.windows(32).any(|window| window == &key.to_keystore_bytes()[..])
}

/// Every page of the database as someone who holds the store key reads it, free pages and
/// the free space inside used pages included.
fn decrypted_pages(path: &Path) -> Vec<u8> {
    let image = raw(path).serialize(rusqlite::MAIN_DB).unwrap().to_vec();
    assert!(image.starts_with(b"SQLite format 3\0") && image.len() > 40 * 1024, "the whole file, decrypted");
    image
}

fn wal_len(path: &Path) -> u64 {
    let wal = path.with_file_name(format!("{}-wal", path.file_name().unwrap().to_str().unwrap()));
    fs::metadata(wal).map_or(0, |meta| meta.len())
}

#[test]
fn a_content_key_is_still_held_after_the_app_restarts() {
    let entropy = SeededEntropy::new(40);
    let temp = temp_store();
    let (first, second) = (key(50, 1, &entropy), key(50, 2, &entropy));
    temp.store.store(&first).unwrap();
    temp.store.store(&second).unwrap();
    let path = temp.path.clone();
    drop(temp.store);

    let reopened = reopen(&path);
    for held in [&first, &second] {
        let loaded = reopened.load(held.id()).unwrap().expect("the key survives a restart");
        assert_eq!(*loaded.to_keystore_bytes(), *held.to_keystore_bytes());
        assert_eq!(loaded.id(), held.id());
    }
    assert!(reopened.load(ContentKeyId { workpack_id: id(50), epoch: 3 }).unwrap().is_none());
    assert!(reopened.load(ContentKeyId { workpack_id: id(51), epoch: 1 }).unwrap().is_none());
}

#[test]
fn storing_the_same_key_twice_succeeds_and_a_different_key_for_that_epoch_is_refused() {
    let entropy = SeededEntropy::new(41);
    let temp = temp_store();
    let (held, other) = (key(50, 1, &entropy), key(50, 1, &SeededEntropy::new(42)));
    temp.store.store(&held).unwrap();

    assert_eq!(temp.store.store(&held), Ok(()));
    assert_eq!(temp.store.store(&other), Err(KEY_CONFLICT));
    let loaded = temp.store.load(held.id()).unwrap().unwrap();
    assert_eq!(*loaded.to_keystore_bytes(), *held.to_keystore_bytes(), "the first key is untouched");
}

#[test]
fn a_content_key_is_never_in_the_store_file_in_the_clear() {
    let entropy = SeededEntropy::new(43);
    let temp = temp_store();
    let held = key(50, 1, &entropy);
    temp.store.store(&held).unwrap();
    let path = temp.path.clone();
    drop(temp.store);

    for file in fs::read_dir(temp.dir.path()).unwrap() {
        assert!(!holds(&fs::read(file.unwrap().path()).unwrap(), &held));
    }
    assert!(holds(&decrypted_pages(&path), &held), "and it is there for whoever holds the store key");
}

#[test]
fn fr_23_after_a_shred_no_page_of_the_store_file_and_no_log_frame_holds_the_key() {
    let entropy = SeededEntropy::new(44);
    let temp = temp_store();
    let shredded = [key(50, 1, &entropy), key(50, 2, &entropy), key(50, 7, &entropy)];
    let kept = key(51, 1, &entropy);
    for held in shredded.iter().chain([&kept]) {
        temp.store.store(held).unwrap();
    }
    let before = decrypted_pages(&temp.path);
    assert!(shredded.iter().all(|held| holds(&before, held)), "the page reader finds a key that is stored");

    temp.store.shred(id(50), 2).unwrap();

    assert_eq!(wal_len(&temp.path), 0, "the log, which held the pages as they were, is cut to nothing");
    let after = decrypted_pages(&temp.path);
    for held in &shredded {
        assert!(!holds(&after, held), "epoch {} is still in a page", held.id().epoch);
        assert!(temp.store.load(held.id()).unwrap().is_none());
    }
    assert!(holds(&after, &kept), "another tender's key is untouched");
    assert_eq!(temp.store.shred(id(50), 2), Ok(()), "a second run after a crash is safe");

    let path = temp.path.clone();
    drop(temp.store);
    let reopened = reopen(&path);
    assert!(reopened.load(shredded[0].id()).unwrap().is_none(), "and it does not come back after a restart");
    assert!(reopened.load(kept.id()).unwrap().is_some());
}

#[test]
fn fr_88_deleting_one_key_leaves_it_in_no_page_either() {
    let entropy = SeededEntropy::new(45);
    let temp = temp_store();
    let (gone, kept) = (key(50, 1, &entropy), key(50, 2, &entropy));
    temp.store.store(&gone).unwrap();
    temp.store.store(&kept).unwrap();

    temp.store.delete(gone.id()).unwrap();
    assert_eq!(temp.store.delete(gone.id()), Ok(()), "deleting a key that is not there succeeds");

    let pages = decrypted_pages(&temp.path);
    assert!(!holds(&pages, &gone) && holds(&pages, &kept));
    assert_eq!(wal_len(&temp.path), 0);
}

fn authority(seed: u64) -> VerifyingKey {
    DeviceIdentity::generate(id(101), &SeededEntropy::new(seed)).unwrap().public().unwrap().ed25519_public
}

fn pin(seed: u64, serial: u64) -> Pinned {
    Pinned { authority: authority(seed), org_id: id(71), serial, directory: format!("directory {serial}").into_bytes() }
}

#[test]
fn adr_0015_the_pinned_authority_key_and_directory_survive_a_restart() {
    let temp = temp_store();
    assert_eq!(temp.store.pinned(), Ok(None), "a new PC trusts no Authority key");
    temp.store.pin(&pin(1, 4)).unwrap();
    temp.store.pin(&pin(1, 5)).unwrap();
    let path = temp.path.clone();
    drop(temp.store);

    assert_eq!(reopen(&path).pinned(), Ok(Some(pin(1, 5))));
    let rows: i64 = raw(&path).query_row("SELECT count(*) FROM pinned_directory", [], |row| row.get(0)).unwrap();
    assert_eq!(rows, 1, "one pin, replaced in place");
}

#[test]
fn adr_0016_under_one_authority_key_the_stored_serial_never_goes_back() {
    let temp = temp_store();
    temp.store.pin(&pin(1, 5)).unwrap();

    assert_eq!(temp.store.pin(&pin(1, 4)).map_err(|e| e.kind), Err(PortErrorKind::Conflict));
    assert_eq!(temp.store.pinned(), Ok(Some(pin(1, 5))));
    assert_eq!(temp.store.pin(&pin(1, 5)), Ok(()), "the same serial again");
    // A re-pinned Authority key starts its own count.
    assert_eq!(temp.store.pin(&pin(2, 1)), Ok(()));
    assert_eq!(temp.store.pinned(), Ok(Some(pin(2, 1))));
    assert_eq!(temp.store.pin(&pin(2, u64::MAX)).map_err(|e| e.kind), Err(PortErrorKind::Invalid));
}

#[test]
fn a_store_in_memory_keeps_keys_and_shreds_them() {
    let store = Store::open_in_memory(Arc::new(FakeDigest)).unwrap();
    let held = key(50, 1, &SeededEntropy::new(46));
    store.store(&held).unwrap();
    assert!(store.load(held.id()).unwrap().is_some());
    store.shred(id::<WorkpackId>(50), 1).unwrap();
    assert!(store.load(held.id()).unwrap().is_none());
}
