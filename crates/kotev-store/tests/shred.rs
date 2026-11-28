//! Shredding removes the tender from the PC (FR-23, FR-88, ADR-0024 rule F). The tests read
//! every decrypted page of the store file back, as someone with the store key could.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::sync::Arc;

use common::{KEY, READ_MODELS, count, decrypted_pages, raw, scripted_tender, service, temp_store, wal_len};
use kotev_app::ports::{Commit, PortErrorKind, ReadinessCalculator, SectionFiles as _, Tombstone, WorkPackStore as _};
use kotev_app::{AppError, ReceiveReport};
use kotev_crypto::content_key::ContentKeyId;
use kotev_crypto::{ContentKey, KeyVault as _};
use kotev_domain::DomainError;
use kotev_domain::event::{CriticalFlagSet, EventBody, ShredReason, TenderShredRequested};
use kotev_domain::ids::{VersionId, WorkpackId};
use kotev_domain::readiness::BandThresholds;
use kotev_domain::time::UtcMillis;
use kotev_store::{SHREDDED, Store};
use kotev_testkit::World;
use kotev_testkit::fakes::FakeDigest;
use kotev_testkit::fixtures::{self, ts, workpack};

const TITLE: &[u8] = b"Gas Pipeline EPC, Lot 2";
const QUOTE: &[u8] = b"The bidder shall provide a valid certificate.";
const DRAFT: &[u8] = b"HSE method statement, draft 7: lift plan for the 40-tonne skid";
const SEALED: &[u8] = b"the sealed bytes of the section version, as they travel";
const OTHER_DRAFT: &[u8] = b"Finance schedule of another tender, which is not shredded";

fn now() -> UtcMillis {
    ts("2027-02-01T12:00:00Z")
}

fn holds(pages: &[u8], needle: &[u8]) -> bool {
    pages.windows(needle.len()).any(|window| window == needle)
}

fn key(workpack_id: WorkpackId, byte: u8) -> ContentKey {
    ContentKey::from_keystore_bytes(ContentKeyId { workpack_id, epoch: 1 }, &[byte; 32])
}

fn shred(world: &mut World) -> EventBody {
    world.now = now();
    EventBody::TenderShredRequested(TenderShredRequested { reason: ShredReason::ClientRequested })
}

/// A closed tender held in full: its events and read models, a content key and a section
/// version with its draft. Beside it, a key and a section file of another Work Pack.
fn a_pc_that_holds_the_tender(store: &Arc<Store>, world: &World) -> VersionId {
    let pc = service(store.clone(), world, now());
    pc.receive(world.workpack_id, world.events.clone()).unwrap();
    let version = pc.view(world.workpack_id).unwrap().state.sections[&world.hse_section].versions[0].version_id;
    store.keep(world.workpack_id, version, SEALED, DRAFT).unwrap();
    store.store(&key(world.workpack_id, 0xa7)).unwrap();
    store.keep(workpack(51), fixtures::version(900), b"sealed", OTHER_DRAFT).unwrap();
    store.store(&key(workpack(51), 0xb8)).unwrap();
    version
}

fn rows(path: &std::path::Path, table: &str) -> i64 {
    count(&raw(path), &format!("SELECT count(*) FROM {table}"))
}

#[test]
fn fr_23_fr_88_after_a_shred_no_page_of_the_store_holds_the_title_a_requirement_quote_a_draft_or_a_key() {
    let mut world = scripted_tender();
    let temp = temp_store();
    let version = a_pc_that_holds_the_tender(&temp.store, &world);
    let pc = service(temp.store.clone(), &world, now());
    let tender_key = key(world.workpack_id, 0xa7);
    let secrets: [&[u8]; 5] = [TITLE, QUOTE, DRAFT, SEALED, &tender_key.to_keystore_bytes()[..]];
    let before = decrypted_pages(&temp.path);
    assert!(secrets.iter().all(|secret| holds(&before, secret)), "the page reader finds what is stored");

    let body = shred(&mut world);
    world.write(world.authority, body);
    let shredded = world.events.last().unwrap().clone();
    let report = pc.receive(world.workpack_id, vec![shredded.clone()]).unwrap();
    assert_eq!(report.stored, [shredded.meta.event_id]);

    assert_eq!(wal_len(&temp.path), 0, "the log, which held the pages as they were, is cut to nothing");
    let after = decrypted_pages(&temp.path);
    for secret in secrets {
        assert!(!holds(&after, secret), "{:?} is still in a page", String::from_utf8_lossy(secret));
    }
    assert!(holds(&after, OTHER_DRAFT), "another tender is untouched");
    for table in READ_MODELS.iter().chain(&["sync_event", "outbox", "readiness_snapshot", "notification", "suggestion"])
    {
        assert_eq!(rows(&temp.path, table), 0, "{table}");
    }
    assert_eq!((rows(&temp.path, "content_key"), rows(&temp.path, "section_file")), (1, 1), "the other Work Pack's");
    let tombstone = Tombstone { shredded_at: now() };
    assert_eq!(temp.store.shredded(world.workpack_id), Ok(Some(tombstone)), "the Work Pack's ID and a time stay");
    assert_eq!(pc.view(world.workpack_id).unwrap().state.tender, None);

    // Nothing of it is taken again: not an event, a key, a file or a new command.
    assert_eq!(pc.receive(world.workpack_id, world.events.clone()), Ok(ReceiveReport::default()));
    assert_eq!(temp.store.store(&tender_key), Err(SHREDDED));
    temp.store.keep(world.workpack_id, version, SEALED, DRAFT).unwrap();
    assert_eq!(temp.store.holds(world.workpack_id, version), Ok(false));
    let flag = EventBody::CriticalFlagSet(CriticalFlagSet { critical: true });
    let written = pc.execute(world.workpack_id, &world.actor(world.authority), flag);
    assert_eq!(written, Err(AppError::Domain(DomainError::Shredded)));
    assert!(!holds(&decrypted_pages(&temp.path), DRAFT));

    let path = temp.path.clone();
    drop((pc, temp.store));
    let reopened = Store::open(&path, &KEY, Arc::new(FakeDigest)).unwrap();
    assert_eq!(reopened.shredded(world.workpack_id), Ok(Some(tombstone)), "and it stays so after a restart");
    assert_eq!(reopened.section_draft(workpack(51), fixtures::version(900)).unwrap().as_deref(), Some(OTHER_DRAFT));
}

#[test]
fn fr_88_the_pc_that_writes_the_shred_keeps_the_tender_until_the_event_is_uploaded_and_then_holds_nothing() {
    let world = scripted_tender();
    let temp = temp_store();
    a_pc_that_holds_the_tender(&temp.store, &world);
    let pc = service(temp.store.clone(), &world, now());

    let body = EventBody::TenderShredRequested(TenderShredRequested { reason: ShredReason::ClientRequested });
    let shredded = pc.execute(world.workpack_id, &world.actor(world.authority), body).unwrap();

    // The shred event is sealed under the tender's key, so it and that key wait for the upload.
    assert_eq!(temp.store.shredded(world.workpack_id), Ok(None));
    let waiting: Vec<_> = temp.store.outbox(10).unwrap().iter().map(|e| e.meta.event_id).collect();
    assert_eq!(waiting, [shredded]);
    assert!(temp.store.load(ContentKeyId { workpack_id: world.workpack_id, epoch: 1 }).unwrap().is_some());

    temp.store.mark_uploaded(shredded).unwrap();
    pc.rebuild(world.workpack_id).unwrap();

    assert!(temp.store.shredded(world.workpack_id).unwrap().is_some());
    let after = decrypted_pages(&temp.path);
    for secret in [TITLE, QUOTE, DRAFT] {
        assert!(!holds(&after, secret), "{:?} is still in a page", String::from_utf8_lossy(secret));
    }
    assert_eq!(rows(&temp.path, "sync_event"), 0);
}

#[test]
fn a_tombstoned_work_pack_refuses_new_events_at_the_store_itself() {
    let mut world = scripted_tender();
    let temp = temp_store();
    a_pc_that_holds_the_tender(&temp.store, &world);
    let pc = service(temp.store.clone(), &world, now());
    let body = shred(&mut world);
    world.write(world.authority, body);
    pc.receive(world.workpack_id, vec![world.events.last().unwrap().clone()]).unwrap();

    let fold = world.fold();
    let readiness = ReadinessCalculator::compute(&common::Rail, &fold.state, BandThresholds::default(), now());
    let commit = Commit {
        workpack_id: world.workpack_id,
        new_events: &world.events[..1],
        upload: false,
        fold: &fold,
        readiness: &readiness,
        audit: &[],
    };
    assert_eq!(temp.store.commit(commit).map_err(|e| e.kind), Err(PortErrorKind::Denied));
    assert_eq!(rows(&temp.path, "sync_event"), 0);
}
