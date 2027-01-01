//! Encryption at rest, the audit chain, the hybrid index, the job queue and the local policy.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use common::{KEY, raw, scripted_tender, service, temp_store};
use kotev_app::ports::{
    AuditLog, ChunkIndex, LocalPolicy, PortError, PortErrorKind, ReadinessCalculator, WorkPackStore,
};
use kotev_domain::audit::{AuditEntry, ChainBreak, verify_chain};
use kotev_domain::ids::{Uuid7, WorkpackId};
use kotev_domain::names::{ClientNames, OrganisationNames};
use kotev_domain::policy::OrgPolicy;
use kotev_domain::tender::PageNo;
use kotev_domain::time::UtcMillis;
use kotev_store::{
    EMBEDDING_DIM, InstalledLibrary, LibrarySource, NewChunk, NewLibrarySource, OLDER_LIBRARY, OfferList,
    ProvenSetHandover, ProvenSetItem, SignedNames, SourceFile, StatusSwitch, Store,
};
use kotev_testkit::fakes::FakeDigest;
use kotev_testkit::fixtures::{id, sha, text, ts, uuid7};

const MARKER: &str = "Quillfeather-Zanzibar-7731";

fn entry(n: u32) -> AuditEntry {
    AuditEntry {
        ts: ts("2027-01-10T09:00:00Z"),
        actor_key_id: id(1),
        event_type: text("search"),
        object_id: Some(format!("object-{n}")),
        payload_hash: sha(u8::try_from(n % 250).unwrap()),
    }
}

/// A unit vector along `axis`, the simplest embedding whose nearest neighbour is obvious.
fn axis(axis: usize) -> Vec<f32> {
    let mut v = vec![0.0; EMBEDDING_DIM];
    v[axis] = 1.0;
    v
}

fn index(store: &Store, file_id: Uuid7, path: &str, texts: &[&str]) -> Vec<i64> {
    let embeddings: Vec<Vec<f32>> = (0..texts.len()).map(axis).collect();
    let headings = vec!["Section 4".to_owned(), "Certificates".to_owned()];
    let chunks: Vec<NewChunk<'_>> = texts
        .iter()
        .zip(&embeddings)
        .map(|(text, embedding)| NewChunk {
            page: Some(PageNo::MIN),
            heading_path: &headings,
            text,
            goes_on: false,
            ocr_used: false,
            ocr_confidence: None,
            embedding: Some(embedding),
        })
        .collect();
    let file = SourceFile {
        file_id,
        folder_id: uuid7(900),
        path: Path::new(path),
        sha256: &sha(1),
        size: 2_048,
        modified_at: ts("2026-11-01T09:00:00Z"),
        margins: "",
    };
    store.index_file(&file, &chunks).unwrap()
}

fn rowids(hits: &[kotev_app::ports::IndexHit]) -> Vec<i64> {
    hits.iter().map(|hit| hit.chunk_rowid).collect()
}

#[test]
fn the_file_on_disk_is_unreadable_without_the_key() {
    let world = scripted_tender();
    let t = temp_store();
    service(t.store.clone(), ts("2027-02-01T12:00:00Z")).receive(world.workpack_id, world.events.clone()).unwrap();
    index(&t.store, uuid7(800), "C:/Records/iso.pdf", &[MARKER]);
    let common::TempStore { dir, path, store } = t;
    drop(store);

    let mut files = 0;
    for file in std::fs::read_dir(dir.path()).unwrap() {
        let bytes = std::fs::read(file.unwrap().path()).unwrap();
        for plaintext in [MARKER, "Gas Pipeline EPC", "The bidder shall provide", "SQLite format 3"] {
            assert!(!bytes.windows(plaintext.len()).any(|w| w == plaintext.as_bytes()), "{plaintext} is on disk");
        }
        files += 1;
    }
    assert!(files >= 1);

    let err = Store::open(&path, &[0x11; 32], Arc::new(FakeDigest)).unwrap_err();
    assert_eq!(err, PortError::new(PortErrorKind::Denied, "the store key does not open the file"));
    let reopened = Store::open(&path, &KEY, Arc::new(FakeDigest)).unwrap();
    assert_eq!(reopened.events(world.workpack_id).unwrap(), world.events);
}

#[test]
fn c_14_the_audit_chain_verifies_after_many_appends_and_commits() {
    let world = scripted_tender();
    let t = temp_store();
    for n in 0..300 {
        let record = t.store.append(entry(n)).unwrap();
        assert_eq!(record.seq, u64::from(n) + 1);
    }
    let fold = world.fold();
    let readiness = common::Rail.compute(&fold.state, ts("2027-02-01T12:00:00Z"));
    t.store
        .commit(kotev_app::ports::Commit {
            workpack_id: world.workpack_id,
            new_events: &world.events,
            upload: true,
            fold: &fold,
            readiness: &readiness,
            change: None,
            audit: &[entry(300), entry(301)],
            held_at: ts("2027-02-01T12:00:00Z"),
            pages: None,
        })
        .unwrap();
    let records = t.store.records().unwrap();
    assert_eq!(records.len(), 302);
    assert_eq!(verify_chain(&records, FakeDigest::hash), Ok(()));
}

#[test]
fn c_14_a_direct_edit_is_refused_and_a_forced_one_is_caught() {
    let t = temp_store();
    for n in 0..10 {
        t.store.append(entry(n)).unwrap();
    }
    let conn = raw(&t.path);
    for sql in ["UPDATE audit_event SET event_type = 'export' WHERE seq = 4", "DELETE FROM audit_event WHERE seq = 10"]
    {
        let message = conn.execute_batch(sql).unwrap_err().to_string();
        assert!(message.contains("C-07: audit_event is append-only"), "{sql}: {message}");
    }
    conn.execute_batch("DROP TRIGGER c07_audit_no_update; UPDATE audit_event SET event_type = 'export' WHERE seq = 4")
        .unwrap();
    assert_eq!(verify_chain(&t.store.records().unwrap(), FakeDigest::hash), Err(ChainBreak { seq: 4 }));
}

#[test]
fn hybrid_index_finds_chunks_by_keyword_and_by_vector() {
    let t = temp_store();
    let ids = index(
        &t.store,
        uuid7(800),
        "C:/Records/certificates.pdf",
        &["ISO 14001 environmental certificate", "Audited financial statements 2025", "HSE plan for pipeline works"],
    );

    let hits = t.store.keyword_search("certificate", 10).unwrap();
    assert_eq!(hits, [kotev_app::ports::IndexHit { chunk_rowid: ids[0], rank: 1 }]);
    assert_eq!(rowids(&t.store.keyword_search("audited statements", 10).unwrap()), [ids[1]]);
    assert_eq!(rowids(&t.store.keyword_search("Certificates", 10).unwrap()).len(), 3, "headings are searched too");

    let nearest = t.store.vector_search(&axis(1), 10).unwrap();
    assert_eq!(nearest[0], kotev_app::ports::IndexHit { chunk_rowid: ids[1], rank: 1 });
    assert_eq!(nearest.len(), 3);
    let mut near_two = axis(2);
    near_two[0] = 0.2;
    assert_eq!(rowids(&t.store.vector_search(&near_two, 2).unwrap()), [ids[2], ids[0]]);
    assert_eq!(t.store.vector_search(&axis(0), 0).unwrap().len(), 0);
}

/// The rows of the word index as SQLite stores them. Words stand here in small letters, without the text around them.
fn word_index_holds(store: &common::TempStore, word: &str) -> bool {
    let conn = raw(&store.path);
    let mut stmt = conn.prepare("SELECT block FROM chunk_fts_data").unwrap();
    let blocks: Vec<Vec<u8>> = stmt.query_map([], |row| row.get(0)).unwrap().map(Result::unwrap).collect();
    blocks.iter().any(|block| block.windows(word.len()).any(|w| w == word.as_bytes()))
}

#[test]
fn a_file_that_leaves_the_index_leaves_no_word_and_no_vector_of_it_behind() {
    let t = temp_store();
    index(&t.store, uuid7(800), "/bids/kept.pdf", &["Quality certificate of the organisation"]);
    index(&t.store, uuid7(801), "/bids/salaries.pdf", &["quillfeather salary of each director"]);
    assert!(word_index_holds(&t, "quillfeather"), "the test looks in the right place");

    t.store.remove_file(uuid7(801)).unwrap();
    assert!(!t.store.tidy_word_index(&|| true).unwrap(), "a person came back after the first step");
    assert!(t.store.tidy_word_index(&|| false).unwrap());
    assert!(!word_index_holds(&t, "quillfeather"), "a word of a removed file is still in the store");
    assert!(word_index_holds(&t, "certificate"));
    assert_eq!(t.store.keyword_search("certificate", 10).unwrap().len(), 1);

    index(&t.store, uuid7(802), "/bids/zanzibar.pdf", &["zanzibar rates"]);
    t.store.wipe_heritage_index().unwrap();
    assert!(!word_index_holds(&t, "zanzibar") && !word_index_holds(&t, "certificate"));
    assert_eq!(common::wal_len(&t.path), 0, "the log still holds the pages as they were");
    let vectors = "SELECT (SELECT count(*) FROM chunk_vector) + (SELECT count(*) FROM chunk_code)";
    let left: i64 = raw(&t.path).query_row(vectors, [], |row| row.get(0)).unwrap();
    assert_eq!(left, 0, "a vector of a removed file is still in the store");
}

#[test]
fn a_file_replaced_by_a_locked_one_loses_the_text_that_it_no_longer_shows() {
    let t = temp_store();
    index(&t.store, uuid7(800), "/bids/rates.docx", &["zanzibar rates"]);
    let now = ts("2027-01-10T09:00:00Z");
    t.store.record_locked_file(uuid7(801), &uuid7(900).to_string(), "/bids/rates.docx", 4_096, now, now).unwrap();
    assert_eq!(t.store.keyword_search("zanzibar", 10).unwrap(), []);
    assert_eq!(t.store.locked_file_names().unwrap(), ["rates.docx"]);
    assert_eq!(t.store.indexed_file_stamp("/bids/rates.docx").unwrap(), Some((now.get(), 4_096)));
}

#[test]
fn only_the_files_that_a_rule_names_leave_the_index() {
    let t = temp_store();
    index(&t.store, uuid7(800), "/bids/2025/iso.pdf", &["iso certificate"]);
    index(&t.store, uuid7(801), "/bids/2026/iso.pdf", &["iso certificate"]);
    let gone = t.store.remove_files_where(|path| path.starts_with("/bids/2025")).unwrap();
    assert_eq!(gone, 1);
    assert_eq!(t.store.indexed_file_stamp("/bids/2025/iso.pdf").unwrap(), None);
    assert_eq!(t.store.keyword_search("iso", 10).unwrap().len(), 1);
    assert_eq!(t.store.remove_files_where(|_| false).unwrap(), 0);
}

#[test]
fn keyword_search_reads_fts5_syntax_in_user_text_as_plain_words() {
    let t = temp_store();
    let ids = index(&t.store, uuid7(800), "C:/Records/iso.pdf", &["ISO 14001 environmental certificate"]);
    for query in [
        "certificate\"",
        "\"certificate",
        "NEAR(certificate",
        "text:certificate",
        "certificate*",
        "-certificate",
        "certificate AND",
        "^certificate",
        "{text heading_path}: certificate",
    ] {
        assert_eq!(rowids(&t.store.keyword_search(query, 10).unwrap()), [ids[0]], "{query}");
    }
    for query in ["", "   ", "\"", "*", "AND OR NOT", "()"] {
        assert!(t.store.keyword_search(query, 10).is_ok(), "{query}");
    }
}

#[test]
fn t_05_the_keyword_and_vector_tables_follow_every_chunk_change() {
    let t = temp_store();
    let first = index(&t.store, uuid7(800), "C:/Records/iso.pdf", &["ISO certificate", "bank guarantee"]);
    let other = index(&t.store, uuid7(801), "C:/Records/hse.pdf", &["pipeline method statement"]);

    let conn = raw(&t.path);
    conn.execute("UPDATE chunk SET text = 'performance bond' WHERE chunk_rowid = ?1", [first[0]]).unwrap();
    assert_eq!(t.store.keyword_search("certificate", 10).unwrap().len(), 0, "the old words are gone");
    assert_eq!(rowids(&t.store.keyword_search("bond", 10).unwrap()), [first[0]]);

    t.store.remove_file(uuid7(800)).unwrap();
    assert_eq!(t.store.keyword_search("bond guarantee", 10).unwrap().len(), 0);
    assert_eq!(rowids(&t.store.vector_search(&axis(0), 10).unwrap()), other, "only the other file's vector is left");

    let again = index(&t.store, uuid7(801), "C:/Records/hse.pdf", &["revised method statement"]);
    assert_eq!(rowids(&t.store.keyword_search("method", 10).unwrap()), again, "re-indexing replaces the chunks");
}

#[test]
fn an_embedding_of_the_wrong_width_or_not_finite_is_refused() {
    assert_eq!(EMBEDDING_DIM, 1024);
    let t = temp_store();
    let legacy_256 = vec![0.5; 256];
    let short = vec![0.5; EMBEDDING_DIM - 1];
    let zero = vec![0.0; EMBEDDING_DIM];
    let mut nan = axis(0);
    nan[3] = f32::NAN;
    for embedding in [&legacy_256, &short, &zero, &nan] {
        let err = t.store.vector_search(embedding, 5).unwrap_err();
        assert_eq!(err.kind, PortErrorKind::Invalid);
    }
    let file = SourceFile {
        file_id: uuid7(800),
        folder_id: uuid7(900),
        path: Path::new("C:/Records/a.pdf"),
        sha256: &sha(1),
        size: 1,
        modified_at: ts("2026-11-01T09:00:00Z"),
        margins: "",
    };
    let chunk = NewChunk {
        page: None,
        heading_path: &[],
        text: "a",
        goes_on: false,
        ocr_used: false,
        ocr_confidence: None,
        embedding: Some(&short),
    };
    assert_eq!(
        t.store.index_file(&file, &[chunk]).unwrap_err(),
        PortError::new(PortErrorKind::Invalid, "an embedding has the wrong width")
    );
    let zero_chunk = NewChunk {
        page: None,
        heading_path: &[],
        text: "a",
        goes_on: false,
        ocr_used: false,
        ocr_confidence: None,
        embedding: Some(&zero),
    };
    assert_eq!(
        t.store.index_file(&file, &[zero_chunk]).unwrap_err(),
        PortError::new(PortErrorKind::Invalid, "an embedding cannot be the zero vector")
    );
}

#[test]
fn vector_search_uses_cosine_distance_invariant_to_vector_magnitude() {
    let t = temp_store();
    // Unequal-norm stored vectors distinguish cosine from L2:
    // for query q = axis(0), L2 gives ||q - 10*axis(0)||^2 = 81 > 1.25 = ||q - 0.5*axis(1)||^2
    // (ranking chunk 1 first), whereas cosine gives d(q, 10*axis(0)) = 0 < 1 = d(q, 0.5*axis(1))
    // (ranking chunk 0 first).
    let mut long_axis_0 = vec![0.0; EMBEDDING_DIM];
    long_axis_0[0] = 10.0;
    let mut short_axis_1 = vec![0.0; EMBEDDING_DIM];
    short_axis_1[1] = 0.5;
    let headings = vec!["Section 4".to_owned()];
    let chunks = [
        NewChunk {
            page: Some(PageNo::MIN),
            heading_path: &headings,
            text: "chunk zero",
            goes_on: false,
            ocr_used: false,
            ocr_confidence: None,
            embedding: Some(&long_axis_0),
        },
        NewChunk {
            page: Some(PageNo::MIN),
            heading_path: &headings,
            text: "chunk one",
            goes_on: false,
            ocr_used: false,
            ocr_confidence: None,
            embedding: Some(&short_axis_1),
        },
    ];
    let file = SourceFile {
        file_id: uuid7(802),
        folder_id: uuid7(900),
        path: Path::new("C:/Records/bge.pdf"),
        sha256: &sha(2),
        size: 1_024,
        modified_at: ts("2026-12-19T09:00:00Z"),
        margins: "",
    };
    let ids = t.store.index_file(&file, &chunks).unwrap();
    assert_eq!(rowids(&t.store.vector_search(&axis(0), 2).unwrap()), [ids[0], ids[1]]);
}

#[test]
fn a_job_runs_once_and_resumes_after_a_restart() {
    let t = temp_store();
    let first = t.store.enqueue_job("index", r#"{"folder":1}"#).unwrap();
    let second = t.store.enqueue_job("index", r#"{"folder":2}"#).unwrap();
    let parse = t.store.enqueue_job("parse", r#"{"doc":3}"#).unwrap();

    let job = t.store.claim_job("index").unwrap().unwrap();
    assert_eq!((job.id, job.attempts, job.progress), (first, 1, (0, 0)));
    t.store.report_job_progress(first, 40, 100).unwrap();

    let common::TempStore { dir: _dir, path, store } = t;
    drop(store);
    let store = Store::open(&path, &KEY, Arc::new(FakeDigest)).unwrap();
    let resumed = store.claim_job("index").unwrap().unwrap();
    assert_eq!((resumed.id, resumed.attempts, resumed.progress), (first, 2, (40, 100)));
    assert_eq!(resumed.payload, r#"{"folder":1}"#);

    store.complete_job(first).unwrap();
    assert_eq!(
        store.complete_job(first).unwrap_err(),
        PortError::new(PortErrorKind::NotFound, "no running job with this ID")
    );
    assert_eq!(store.claim_job("index").unwrap().map(|j| j.id), Some(second));
    store.fail_job(second, "the parser stopped").unwrap();
    assert_eq!(store.claim_job("index").unwrap(), None);
    assert_eq!(store.claim_job("parse").unwrap().map(|j| j.id), Some(parse));
}

#[test]
fn fr_86_a_section_is_private_until_its_owner_marks_it_publishable() {
    let t = temp_store();
    let section = id(60);
    assert!(!t.store.section_publishable(section).unwrap());
    t.store.set_section_publishable(section, true).unwrap();
    assert!(t.store.section_publishable(section).unwrap());
    t.store.set_section_publishable(section, false).unwrap();
    assert!(!t.store.section_publishable(section).unwrap());
    assert!(!t.store.section_publishable(id(61)).unwrap());
}

/// The computer of a user searches one index. A search is timed only while no other test here builds or searches one,
/// or the number of processors decides the result: with four, three of these tests run at once.
static INDEXES: RwLock<()> = RwLock::new(());

fn building() -> RwLockReadGuard<'static, ()> {
    INDEXES.read().unwrap_or_else(PoisonError::into_inner)
}

fn alone() -> RwLockWriteGuard<'static, ()> {
    INDEXES.write().unwrap_or_else(PoisonError::into_inner)
}

/// Of 100 searches, 95 take less than a second. The app records each search, and SQLite then empties the page cache of
/// the reader, so a search is timed after such a write.
#[allow(clippy::print_stderr, reason = "a measurement, shown with --nocapture")]
fn assert_p95_under_one_second(name: &str, store: &Store, search: impl Fn() -> usize) {
    let _alone = alone();
    let mut samples: Vec<_> = (0..100)
        .map(|n| {
            store.append(entry(n)).unwrap();
            let started = std::time::Instant::now();
            assert_ne!(search(), 0);
            started.elapsed()
        })
        .collect();
    samples.sort();
    let (p95, slowest) = (samples[94], &samples[95..]);
    eprintln!("{name} search p95 over 200000 chunks: {p95:?}, median {:?}, slowest {slowest:?}", samples[49]);
    assert!(p95 < std::time::Duration::from_secs(1), "p95 {p95:?}, median {:?}, slowest {slowest:?}", samples[49]);
}

#[test]
fn search_p95_over_200_000_keyword_chunks_stays_under_one_second() {
    let t = temp_store();
    let headings = vec!["Section 4".to_owned()];
    let folder_id = uuid7(900);
    let modified_at = ts("2026-11-01T09:00:00Z");
    let digest = sha(1);
    let building = building();
    for batch in 0..200 {
        let mut owned: Vec<(Uuid7, String, String)> = Vec::with_capacity(1_000);
        for n in 0..1_000 {
            let i = batch * 1_000 + n;
            owned.push((
                uuid7(10_000 + i),
                format!("/records/note-{i}.md"),
                format!("Heritage chunk {i} about ISO 9001 yard plan."),
            ));
        }
        let chunks: Vec<Vec<NewChunk<'_>>> = owned
            .iter()
            .map(|(_, _, text)| {
                vec![NewChunk {
                    page: Some(PageNo::MIN),
                    heading_path: &headings,
                    text,
                    goes_on: false,
                    ocr_used: false,
                    ocr_confidence: None,
                    embedding: None,
                }]
            })
            .collect();
        let files: Vec<(SourceFile<'_>, &[NewChunk<'_>])> = owned
            .iter()
            .zip(&chunks)
            .map(|((file_id, path, _), chunk)| {
                (
                    SourceFile {
                        file_id: *file_id,
                        folder_id,
                        path: Path::new(path),
                        sha256: &digest,
                        size: 64,
                        modified_at,
                        margins: "",
                    },
                    chunk.as_slice(),
                )
            })
            .collect();
        t.store.index_files_batch(&files).unwrap();
    }
    drop(building);
    assert_p95_under_one_second("keyword", &t.store, || t.store.keyword_search("ISO 9001 yard", 20).unwrap().len());
}

fn index_200_000_vector_chunks(store: &Store) {
    let _building = building();
    let headings = vec!["Section 4".to_owned()];
    let folder_id = uuid7(901);
    let modified_at = ts("2026-11-01T09:00:00Z");
    let digest = sha(1);
    for batch in 0..200 {
        let mut owned: Vec<(Uuid7, String, String, Vec<f32>)> = Vec::with_capacity(1_000);
        for n in 0..1_000 {
            let i = batch * 1_000 + n;
            owned.push((
                uuid7(300_000 + i),
                format!("/records/vec-{i}.md"),
                format!("Heritage vector chunk {i}."),
                axis(usize::try_from(i % u64::try_from(EMBEDDING_DIM).unwrap()).unwrap()),
            ));
        }
        let chunks: Vec<Vec<NewChunk<'_>>> = owned
            .iter()
            .map(|(_, _, text, embedding)| {
                vec![NewChunk {
                    page: Some(PageNo::MIN),
                    heading_path: &headings,
                    text,
                    goes_on: false,
                    ocr_used: false,
                    ocr_confidence: None,
                    embedding: Some(embedding),
                }]
            })
            .collect();
        let files: Vec<(SourceFile<'_>, &[NewChunk<'_>])> = owned
            .iter()
            .zip(&chunks)
            .map(|((file_id, path, _, _), chunk)| {
                (
                    SourceFile {
                        file_id: *file_id,
                        folder_id,
                        path: Path::new(path),
                        sha256: &digest,
                        size: 64,
                        modified_at,
                        margins: "",
                    },
                    chunk.as_slice(),
                )
            })
            .collect();
        store.index_files_batch(&files).unwrap();
    }
}

/// The short codes choose which passages are compared in full, so a bad choice would hide the right one (ADR-0095).
#[test]
fn fr_13_a_search_by_meaning_finds_what_a_comparison_with_every_passage_finds() {
    // Forty subjects with 75 passages each. A passage stands near its subject, and so does a question.
    let mut seed = 7_u64;
    let mut noise = |size: f32| -> Vec<f32> {
        let mut next = || {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            f32::from(i16::from_ne_bytes([seed.to_be_bytes()[0], seed.to_be_bytes()[1]])) / 32_768.0 * size
        };
        (0..EMBEDDING_DIM).map(|_| next()).collect()
    };
    let near =
        |subject: &[f32], noise: Vec<f32>| -> Vec<f32> { subject.iter().zip(noise).map(|(a, b)| a + b).collect() };
    let subjects: Vec<Vec<f32>> = (0..40).map(|_| noise(1.0)).collect();
    let vectors: Vec<Vec<f32>> = (0..3_000).map(|n| near(&subjects[n % 40], noise(1.5))).collect();
    let chunks: Vec<NewChunk<'_>> = vectors
        .iter()
        .map(|vector| NewChunk {
            page: None,
            heading_path: &[],
            text: "A passage.",
            goes_on: false,
            ocr_used: false,
            ocr_confidence: None,
            embedding: Some(vector),
        })
        .collect();
    let t = temp_store();
    let file = SourceFile {
        file_id: uuid7(7),
        folder_id: uuid7(900),
        path: Path::new("/records/all.md"),
        sha256: &sha(1),
        size: 64,
        modified_at: ts("2026-11-01T09:00:00Z"),
        margins: "",
    };
    let stored = t.store.index_file(&file, &chunks).unwrap();
    let cosine = |a: &[f32], b: &[f32]| {
        let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| f64::from(*a) * f64::from(*b)).sum::<f64>();
        dot(a, b) / (dot(a, a) * dot(b, b)).sqrt()
    };
    for (subject, limit) in subjects.iter().step_by(8).zip([1, 20, 20, 70, 70]) {
        let question = near(subject, noise(1.5));
        let mut all: Vec<(f64, i64)> =
            vectors.iter().zip(&stored).map(|(vector, rowid)| (cosine(&question, vector), *rowid)).collect();
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        let closest: Vec<i64> = all.iter().take(limit).map(|(_, rowid)| *rowid).collect();
        let found = t.store.vector_search(&question, u32::try_from(limit).unwrap()).unwrap();
        assert_eq!(rowids(&found), closest);
    }
}

#[test]
fn search_p95_over_200_000_vector_chunks_stays_under_one_second() {
    let t = temp_store();
    index_200_000_vector_chunks(&t.store);
    let query = axis(0);
    assert_p95_under_one_second("vector", &t.store, || t.store.vector_search(&query, 20).unwrap().len());
}

#[test]
fn search_reopened_vector_index_answers_the_first_query_under_one_second() {
    let t = temp_store();
    index_200_000_vector_chunks(&t.store);
    let path = t.path.clone();
    let dir = t.dir;
    drop(t.store);
    let _alone = alone();
    let opened = std::time::Instant::now();
    let store = Store::open(&path, &KEY, Arc::new(FakeDigest)).unwrap();
    let open_elapsed = opened.elapsed();
    let started = std::time::Instant::now();
    let hits = store.vector_search(&axis(0), 20).unwrap();
    let elapsed = started.elapsed();
    eprintln!("reopen: {open_elapsed:?}; first vector query after it: {elapsed:?}");
    assert_ne!(hits.len(), 0);
    assert!(elapsed < std::time::Duration::from_secs(1), "first query {elapsed:?}");
    drop(dir);
}

#[test]
#[ignore = "builds a durable 200k-vector fixture and prints each query"]
fn diagnose_vector_search_latency_over_200_000_chunks() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/p95-fixture");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("kotev.db");
    let store = Store::open(&path, &KEY, Arc::new(FakeDigest)).unwrap();
    let indexed: i64 = raw(&path).query_row("SELECT count(*) FROM chunk", [], |row| row.get(0)).unwrap();
    if indexed < 200_000 {
        index_200_000_vector_chunks(&store);
    }
    let query = axis(0);
    for n in 0..20 {
        let started = std::time::Instant::now();
        let hits = store.vector_search(&query, 20).unwrap();
        eprintln!("vector query {n}: {:?} hits {}", started.elapsed(), hits.len());
        assert_ne!(hits.len(), 0);
    }
    let conn = raw(&path);
    let cache_size: i64 = conn.query_row("PRAGMA cache_size", [], |row| row.get(0)).unwrap();
    let page_count: i64 = conn.query_row("PRAGMA page_count", [], |row| row.get(0)).unwrap();
    let mmap_size: i64 = conn.query_row("PRAGMA mmap_size", [], |row| row.get(0)).unwrap();
    eprintln!("raw connection pages: cache_size={cache_size} page_count={page_count} mmap_size={mmap_size}");
}

fn anisotropic_vector(mut next_unit: impl FnMut() -> f32, scale: f32) -> Vec<f32> {
    (0..EMBEDDING_DIM)
        .map(|dim| {
            let outlier = if dim % 32 == 0 { 3.5 } else { 0.0 };
            0.8 + outlier + next_unit() * scale
        })
        .collect()
}

fn anisotropic_corpus(count: usize, topics: usize, seed_init: u64) -> (Vec<Vec<f32>>, Vec<Vec<f32>>) {
    let mut seed = seed_init;
    let mut next_unit = || -> f32 {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        f32::from(i16::from_ne_bytes([seed.to_be_bytes()[0], seed.to_be_bytes()[1]])) / 32_768.0
    };
    let centers: Vec<Vec<f32>> = (0..topics).map(|_| anisotropic_vector(&mut next_unit, 0.9)).collect();
    let vectors: Vec<Vec<f32>> = (0..count)
        .map(|i| {
            let center = &centers[i % topics];
            center.iter().map(|v| v + next_unit() * 0.45).collect()
        })
        .collect();
    (centers, vectors)
}

fn cosine_sim(a: &[f32], b: &[f32]) -> f64 {
    let dot = |x: &[f32], y: &[f32]| x.iter().zip(y).map(|(u, v)| f64::from(*u) * f64::from(*v)).sum::<f64>();
    dot(a, b) / (dot(a, a) * dot(b, b)).sqrt()
}

#[test]
fn fr_13_rotated_codes_preserve_recall_on_anisotropic_dense_vectors() {
    let (centers, vectors) = anisotropic_corpus(3_000, 60, 0xA11CE);
    let headings = vec!["Section 1".to_owned()];
    let chunks: Vec<NewChunk<'_>> = vectors
        .iter()
        .map(|v| NewChunk {
            page: Some(PageNo::MIN),
            heading_path: &headings,
            text: "Anisotropic dense passage.",
            goes_on: false,
            ocr_used: false,
            ocr_confidence: None,
            embedding: Some(v),
        })
        .collect();
    let t = temp_store();
    let file = SourceFile {
        file_id: uuid7(99),
        folder_id: uuid7(900),
        path: Path::new("/records/anisotropic.md"),
        sha256: &sha(9),
        size: 128,
        modified_at: ts("2026-12-31T09:00:00Z"),
        margins: "",
    };
    let stored = t.store.index_file(&file, &chunks).unwrap();
    let mut hits_total = 0usize;
    let queries = 20usize;
    for center in centers.iter().take(queries) {
        let mut exact: Vec<(f64, i64)> =
            vectors.iter().zip(&stored).map(|(v, rowid)| (cosine_sim(center, v), *rowid)).collect();
        exact.sort_by(|a, b| b.0.total_cmp(&a.0));
        let truth: std::collections::BTreeSet<i64> = exact.iter().take(20).map(|(_, id)| *id).collect();
        let found: std::collections::BTreeSet<i64> =
            rowids(&t.store.vector_search(center, 20).unwrap()).into_iter().collect();
        hits_total += found.intersection(&truth).count();
    }
    let recall = f64::from(u32::try_from(hits_total).unwrap()) / f64::from(u32::try_from(queries * 20).unwrap());
    eprintln!("rotated BQ Recall@20 on 3,000 anisotropic dense vectors: {:.2}%", recall * 100.0);
    assert!(recall >= 0.95, "Recall@20 {recall:.4} < 0.95");
}

#[test]
#[ignore = "benchmarks dense 200k-vector recall and p95 latency"]
fn benchmark_dense_200_000_anisotropic_vectors_recall_and_p95() {
    let t = temp_store();
    let headings = vec!["Section 4".to_owned()];
    let folder_id = uuid7(902);
    let modified_at = ts("2026-12-31T09:00:00Z");
    let digest = sha(2);
    let mut seed = 0x5EED_2026_u64;
    let mut next_unit = || -> f32 {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        f32::from(i16::from_ne_bytes([seed.to_be_bytes()[0], seed.to_be_bytes()[1]])) / 32_768.0
    };
    let centers: Vec<Vec<f32>> = (0..200).map(|_| anisotropic_vector(&mut next_unit, 0.9)).collect();
    let queries = 20usize;
    let mut exact_top: Vec<Vec<(f64, i64)>> = (0..queries).map(|_| Vec::with_capacity(21)).collect();
    let building = building();
    for batch in 0..200usize {
        let mut owned: Vec<(Uuid7, String, String, Vec<f32>)> = Vec::with_capacity(1_000);
        for n in 0..1_000usize {
            let i = batch * 1_000 + n;
            let center = &centers[i % centers.len()];
            let v: Vec<f32> = center.iter().map(|c| c + next_unit() * 0.45).collect();
            owned.push((
                uuid7(500_000 + u64::try_from(i).unwrap()),
                format!("/records/dense-{i}.md"),
                format!("Dense anisotropic chunk {i}."),
                v,
            ));
        }
        let chunks: Vec<Vec<NewChunk<'_>>> = owned
            .iter()
            .map(|(_, _, text, emb)| {
                vec![NewChunk {
                    page: Some(PageNo::MIN),
                    heading_path: &headings,
                    text,
                    goes_on: false,
                    ocr_used: false,
                    ocr_confidence: None,
                    embedding: Some(emb),
                }]
            })
            .collect();
        let files: Vec<(SourceFile<'_>, &[NewChunk<'_>])> = owned
            .iter()
            .zip(&chunks)
            .map(|((file_id, path, _, _), chunk)| {
                (
                    SourceFile {
                        file_id: *file_id,
                        folder_id,
                        path: Path::new(path),
                        sha256: &digest,
                        size: 64,
                        modified_at,
                        margins: "",
                    },
                    chunk.as_slice(),
                )
            })
            .collect();
        let written = t.store.index_files_batch(&files).unwrap();
        for (rowids_file, (_, _, _, emb)) in written.into_iter().zip(&owned) {
            let rowid = rowids_file[0];
            for (center, top) in centers.iter().take(queries).zip(&mut exact_top) {
                let sim = cosine_sim(center, emb);
                if top.len() < 20 || sim > top[19].0 {
                    top.push((sim, rowid));
                    top.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
                    top.truncate(20);
                }
            }
        }
    }
    drop(building);
    let mut hits = 0usize;
    for (center, exact) in centers.iter().take(queries).zip(&exact_top) {
        let top_found = rowids(&t.store.vector_search(center, 20).unwrap());
        let top_found_set: std::collections::BTreeSet<i64> = top_found.into_iter().collect();
        let matched = exact.iter().filter(|(_, id)| top_found_set.contains(id)).count();
        hits += matched;
    }
    let total = queries * 20;
    let recall = f64::from(u32::try_from(hits).unwrap()) / f64::from(u32::try_from(total).unwrap());
    eprintln!("200k dense anisotropic rotated-BQ full-corpus Recall@20: {hits}/{total} ({:.2}%)", recall * 100.0);
    assert!(recall >= 0.60, "full-corpus Recall@20 {recall:.4} < 0.60");
    let query = centers[0].clone();
    assert_p95_under_one_second("dense-anisotropic-vector", &t.store, || {
        t.store.vector_search(&query, 20).unwrap().len()
    });
}

#[test]
fn fr_96_one_holder_cannot_keep_out_the_handover_of_another_by_taking_its_id_first() {
    let t = temp_store();
    let handover = |from: u64, note: &str| ProvenSetHandover {
        handover_id: uuid7(7).to_string(),
        from_key_id: id(from),
        items: vec![ProvenSetItem { file_name: "plan.pdf".to_owned(), note: note.to_owned() }],
        handed_at: ts("2027-01-10T09:00:00Z"),
    };
    let (taken, genuine) = (handover(2, "not theirs"), handover(1, "genuine"));
    for saved in [&taken, &genuine, &handover(1, "a changed copy")] {
        t.store.save_proven_set_handover(saved).unwrap();
    }
    let kept = t.store.proven_set_handovers().unwrap();
    assert_eq!(kept.len(), 2);
    assert!(kept.contains(&taken) && kept.contains(&genuine), "{kept:?}");
}

#[test]
fn fr_87_an_older_switch_from_the_same_signer_is_not_accepted_again() {
    let t = temp_store();
    let switch = |signer: u64, serial, visible| StatusSwitch { signer: id(signer), serial, visible };
    for offered in [switch(1, 2, false), switch(1, 1, true), switch(1, 2, true)] {
        t.store.accept_status_switch(&offered).unwrap();
    }
    assert_eq!(t.store.status_switch(id(1)).unwrap(), Some(switch(1, 2, false)));

    // The next Authority's PC starts its own count.
    t.store.accept_status_switch(&switch(5, 1, true)).unwrap();
    assert_eq!(t.store.status_switch(id(5)).unwrap(), Some(switch(5, 1, true)));
    assert_eq!(t.store.status_switch(id(1)).unwrap(), None);
}

#[test]
fn fr_106_older_names_from_the_same_signer_are_not_accepted_again() {
    let t = temp_store();
    let signed = |signer: u64, serial, name: &str| SignedNames {
        signer: id(signer),
        serial,
        names: OrganisationNames::new([name]).unwrap(),
        clients: ClientNames::new(["Okpai Power"]).unwrap(),
    };
    assert_eq!(t.store.organisation_names().unwrap(), None);
    for offered in [signed(1, 2, "Kestrel Marine"), signed(1, 1, "Saipem"), signed(1, 2, "Saipem")] {
        t.store.accept_organisation_names(&offered).unwrap();
        assert_eq!(t.store.organisation_names().unwrap(), Some(signed(1, 2, "Kestrel Marine")));
    }
    // Names that were entered here stand until the shared folder holds them, whatever number it has.
    let entered = signed(1, 3, "Kestrel Marine Ltd");
    t.store.enter_organisation_names(&entered, entry(1)).unwrap();
    t.store.organisation_names_arrived(&signed(1, 3, "Saipem")).unwrap();
    t.store.accept_organisation_names(&signed(1, 7, "Saipem")).unwrap();
    assert_eq!(t.store.organisation_names().unwrap(), Some(entered));
    t.store.number_waiting_names_above(7).unwrap();
    t.store.number_waiting_names_above(2).unwrap();
    let numbered = signed(1, 8, "Kestrel Marine Ltd");
    assert_eq!(t.store.organisation_names().unwrap(), Some(numbered.clone()));
    t.store.organisation_names_arrived(&numbered).unwrap();
    t.store.number_waiting_names_above(20).unwrap();
    assert_eq!(t.store.organisation_names().unwrap(), Some(numbered.clone()));
    t.store.accept_organisation_names(&signed(1, 9, "Saipem")).unwrap();
    assert_eq!(t.store.organisation_names().unwrap(), Some(signed(1, 9, "Saipem")));
    // Two saves at one moment offer the same number, and no number is given twice.
    for (name, given) in [("Kestrel Marine", 30), ("Kestrel Marine Ltd", 31)] {
        t.store.enter_organisation_names(&signed(1, 30, name), entry(2)).unwrap();
        assert_eq!(t.store.organisation_names().unwrap(), Some(signed(1, given, name)));
    }
    // The next Authority's PC starts its own count, and names that still wait on the old one give way.
    t.store.accept_organisation_names(&signed(5, 1, "Kestrel Offshore")).unwrap();
    assert_eq!(t.store.organisation_names().unwrap(), Some(signed(5, 1, "Kestrel Offshore")));
    t.store.enter_organisation_names(&signed(6, 1, "Kestrel Yards"), entry(4)).unwrap();
    assert_eq!(t.store.organisation_names().unwrap(), Some(signed(6, 1, "Kestrel Yards")));
}

#[test]
fn fr_106_entered_names_and_their_audit_entry_are_saved_together_or_not_at_all() {
    let t = temp_store();
    let signed = |serial, name: &str| SignedNames {
        signer: id(1),
        serial,
        names: OrganisationNames::new([name]).unwrap(),
        clients: ClientNames::default(),
    };
    let last = signed(u32::MAX, "Kestrel Marine");
    t.store.enter_organisation_names(&last, entry(1)).unwrap();
    assert_eq!(t.store.records().unwrap().len(), 1);
    let refused = t.store.enter_organisation_names(&signed(1, "Saipem"), entry(2)).unwrap_err();
    assert_eq!(refused.kind, PortErrorKind::Invalid, "no number is left");
    assert_eq!(t.store.number_waiting_names_above(u32::MAX), Err(refused));
    assert_eq!(t.store.organisation_names().unwrap(), Some(last));
    assert_eq!(t.store.records().unwrap().len(), 1);

    let t = temp_store();
    raw(&t.path)
        .execute_batch("CREATE TRIGGER full BEFORE INSERT ON audit_event BEGIN SELECT RAISE(ABORT, 'full'); END;")
        .unwrap();
    t.store.enter_organisation_names(&signed(1, "Kestrel Marine"), entry(1)).unwrap_err();
    assert_eq!(t.store.organisation_names().unwrap(), None);
}

#[test]
fn fr_110_a_change_of_the_offered_passages_and_its_audit_entry_are_saved_together_or_not_at_all() {
    let tender_id = WorkpackId::from_bytes([7; 32]);
    let list = |at: i64| OfferList {
        tender_id,
        device_id: id(1),
        offered_by: id(2),
        written_at: UtcMillis::new(at).unwrap(),
        sent_to: None,
        offers: Vec::new(),
        held: [id(3)].into(),
    };
    let t = temp_store();
    assert!(t.store.change_offers(&list(5), entry(1)).unwrap());
    assert!(!t.store.change_offers(&list(5), entry(2)).unwrap(), "an older list is not kept");
    assert_eq!(t.store.records().unwrap().len(), 1);

    // Only the list that was sent counts as sent.
    t.store.offers_were_sent(&list(4), id(9)).unwrap();
    assert_eq!(t.store.offers_for_tender(tender_id).unwrap(), [list(5)]);
    t.store.offers_were_sent(&list(5), id(9)).unwrap();
    assert_eq!(t.store.offers_for_tender(tender_id).unwrap()[0].sent_to, Some(id(9)));

    raw(&t.path)
        .execute_batch("CREATE TRIGGER full BEFORE INSERT ON audit_event BEGIN SELECT RAISE(ABORT, 'full'); END;")
        .unwrap();
    t.store.change_offers(&list(6), entry(3)).unwrap_err();
    assert_eq!(t.store.offers_for_tender(tender_id).unwrap()[0].written_at, list(5).written_at);
}

#[test]
fn fr_106_a_file_is_found_by_its_page_headers_passages_and_headings_and_by_no_other_file() {
    let t = temp_store();
    let index = |n: u8, margins: &str, passages: &[(&str, &str)]| {
        let digest = sha(n);
        let path = format!("/records/{n}.md");
        let file = SourceFile {
            file_id: uuid7(n.into()),
            folder_id: uuid7(99),
            path: Path::new(&path),
            sha256: &digest,
            size: 1,
            modified_at: ts("2027-02-01T10:00:00Z"),
            margins,
        };
        let headings: Vec<Vec<String>> = passages.iter().map(|(heading, _)| vec![(*heading).to_owned()]).collect();
        let chunks: Vec<NewChunk<'_>> = passages
            .iter()
            .zip(&headings)
            .map(|((_, text), heading_path)| NewChunk {
                page: Some(PageNo::MIN),
                heading_path,
                text,
                goes_on: false,
                ocr_used: false,
                ocr_confidence: None,
                embedding: None,
            })
            .collect();
        t.store.index_file(&file, &chunks).unwrap();
    };
    index(1, "", &[("Scope", "Welding of the spur line"), ("Scope", "Prepared by Kestrel Marine")]);
    index(2, "", &[("Kestrel Marine: HSE plan", "Toolbox talks take place before every shift")]);
    index(3, "Page 1", &[("Scope", "Prepared by Saipem")]);
    index(4, "", &[("Scope", "Kestrel Marine again, in a file that nobody asked about")]);
    index(5, "Kestrel Marine Ltd", &[("Scope", "Toolbox talks take place before every shift")]);
    index(6, "Page 1\n\nKestrel\nMarine", &[("Scope", "Prepared by Saipem")]);
    // A header that ends with one word, and a footer that starts with the other.
    index(7, "Kestrel\n\nMarine", &[("Scope", "Prepared by Saipem")]);
    let asked = [1, 2, 3, 5, 6, 7, 9].map(uuid7).into();
    let names = OrganisationNames::new(["Kestrel Marine"]).unwrap();
    let found = t.store.files_where(&asked, |text| names.named_in(text)).unwrap();
    let ours = [(1, true), (2, true), (3, false), (5, true), (6, true), (7, false)];
    assert_eq!(found, ours.map(|(n, held)| (uuid7(n), held)).into());
}

/// The first heading of a passage in a ZIP file is the path of its document.
#[test]
fn fr_106_a_zip_file_is_found_only_when_each_document_in_it_is() {
    let t = temp_store();
    let index = |n: u8, passages: &[(&[&str], &str)]| {
        let digest = sha(n);
        let path = format!("/records/{n}.ZIP");
        let file = SourceFile {
            file_id: uuid7(n.into()),
            folder_id: uuid7(99),
            path: Path::new(&path),
            sha256: &digest,
            size: 1,
            modified_at: ts("2027-02-01T10:00:00Z"),
            margins: "",
        };
        let headings: Vec<Vec<String>> =
            passages.iter().map(|(headings, _)| headings.iter().map(|h| (*h).to_owned()).collect()).collect();
        let chunks: Vec<NewChunk<'_>> = passages
            .iter()
            .zip(&headings)
            .map(|((_, text), heading_path)| NewChunk {
                page: Some(PageNo::MIN),
                heading_path,
                text,
                goes_on: false,
                ocr_used: false,
                ocr_confidence: None,
                embedding: None,
            })
            .collect();
        t.store.index_file(&file, &chunks).unwrap();
    };
    let (plan, iso) = ("Toolbox talks take place", "Issued to Saipem");
    index(
        1,
        &[(&["plan.md"], plan), (&["plan.md", "Kestrel Marine"], plan), (&["iso.txt"], "Kestrel Marine holds it")],
    );
    index(2, &[(&["plan.md", "Kestrel Marine"], plan), (&["iso.txt"], iso)]);
    index(3, &[(&["Kestrel Marine/iso.txt"], iso)]);
    index(4, &[]);
    let found = t.store.files_where(&(1..=4).map(uuid7).collect(), |text| text.contains("Kestrel Marine")).unwrap();
    assert_eq!(found.into_values().collect::<Vec<_>>(), [true, false, false, false]);
}

/// A name of two words may stand across the cut between two passages of a paragraph.
#[test]
fn fr_106_a_name_is_found_across_two_passages_of_a_page_and_nowhere_else() {
    let t = temp_store();
    let index = |n: u8, extension: &str, passages: &[(&[&str], u32, &str)]| {
        let digest = sha(n);
        let path = format!("/records/{n}.{extension}");
        let file = SourceFile {
            file_id: uuid7(n.into()),
            folder_id: uuid7(99),
            path: Path::new(&path),
            sha256: &digest,
            size: 1,
            modified_at: ts("2027-02-01T10:00:00Z"),
            margins: "",
        };
        let headings: Vec<Vec<String>> =
            passages.iter().map(|(headings, ..)| headings.iter().map(|h| (*h).to_owned()).collect()).collect();
        let chunks: Vec<NewChunk<'_>> = passages
            .iter()
            .zip(&headings)
            .map(|((_, page, text), heading_path)| NewChunk {
                page: PageNo::new(*page),
                heading_path,
                text,
                goes_on: false,
                ocr_used: false,
                ocr_confidence: None,
                embedding: None,
            })
            .collect();
        t.store.index_file(&file, &chunks).unwrap();
    };
    let long = "é".repeat(2_000);
    let before = format!("{long} issued to Kestrel");
    index(1, "txt", &[(&[], 1, &before), (&[], 1, "Marine for 2027")]);
    let own = format!("Kestrel Marine {before}");
    index(2, "zip", &[(&["a.txt"], 1, &own), (&["b.txt"], 2, "Marine for 2027")]);
    index(3, "txt", &[(&["Kestrel", "Marine"], 1, "Toolbox talks")]);
    index(4, "docx", &[(&["Temporary\nPower"], 1, "Toolbox talks")]);
    // Exactly the text that is kept for the next passage starts within a word.
    let kept = 4 * OrganisationNames::MOST_CHARS;
    let within = format!("SaiKestrel Marine {}", "x".repeat(kept - "Kestrel Marine ".len()));
    index(5, "txt", &[(&[], 1, &within), (&[], 1, "Toolbox talks")]);
    // The page between the two may be one that could not be read.
    index(6, "txt", &[(&[], 1, &before), (&[], 3, "Marine for 2027")]);
    let names = OrganisationNames::new(["Kestrel Marine", "Npower"]).unwrap();
    let found = t.store.files_where(&(1..=6).map(uuid7).collect(), |text| names.named_in(text)).unwrap();
    assert_eq!(found.into_values().collect::<Vec<_>>(), [true, false, false, false, false, false]);
}

#[test]
fn fr_106_a_file_that_is_read_again_unchanged_keeps_its_id_and_a_changed_one_does_not() {
    let t = temp_store();
    let index = |id: u8, path: &str, content: u8| {
        let digest = sha(content);
        let file = SourceFile {
            file_id: uuid7(id.into()),
            folder_id: uuid7(99),
            path: Path::new(path),
            sha256: &digest,
            size: 1,
            modified_at: ts("2027-02-01T10:00:00Z"),
            margins: "",
        };
        let chunk = NewChunk {
            page: Some(PageNo::MIN),
            heading_path: &[],
            text: "Kestrel Marine",
            goes_on: false,
            ocr_used: false,
            ocr_confidence: None,
            embedding: None,
        };
        t.store.index_file(&file, &[chunk]).unwrap();
    };
    let ids = || {
        let found = t.store.files_where(&(1..=5).map(uuid7).collect(), |_| true).unwrap();
        found.into_keys().collect::<Vec<_>>()
    };
    index(1, "/records/iso.pdf", 1);
    index(2, "/records/iso.pdf", 1);
    assert_eq!(ids(), [uuid7(1)]);
    assert_eq!(t.store.keyword_search("Kestrel", 9).unwrap().len(), 1, "its passages are not kept twice");
    index(3, "/records/copy of iso.pdf", 1);
    assert_eq!(ids(), [uuid7(1), uuid7(3)], "a copy is a file of its own");
    index(4, "/records/iso.pdf", 2);
    assert_eq!(ids(), [uuid7(3), uuid7(4)]);
}

/// The notes on a file cost a walk over all its text, and a search needs them for each file that it finds.
#[test]
fn fr_16_the_notes_on_a_file_are_made_once_and_again_when_the_file_is_read_again() {
    let t = temp_store();
    let index = |content: u8, text: &str| {
        let digest = sha(content);
        let headings = ["Annex: passports".to_owned()];
        let file = SourceFile {
            file_id: uuid7(1),
            folder_id: uuid7(99),
            path: Path::new("/records/team.pdf"),
            sha256: &digest,
            size: 1,
            modified_at: ts("2027-02-01T10:00:00Z"),
            margins: "Strictly confidential\n\nPage 1",
        };
        let texts = [(text, true), ("of the crew", false), ("Another paragraph", false)];
        let chunks = texts.map(|(text, goes_on)| NewChunk {
            page: Some(PageNo::MIN),
            heading_path: &headings,
            text,
            goes_on,
            ocr_used: false,
            ocr_confidence: None,
            embedding: None,
        });
        t.store.index_file(&file, &chunks).unwrap();
    };
    let walked = std::cell::Cell::new(0);
    let notes = || {
        let add = |all: &mut Vec<String>, before: &str, text: &str, after: &str| {
            walked.set(walked.get() + 1);
            all.push(format!("{before}|{text}|{after}"));
        };
        let files = t.store.file_notes(&[uuid7(1), uuid7(2)].into(), add).unwrap();
        files.into_values().map(|file| (file.names, file.notes)).collect::<Vec<_>>()
    };
    let expected = |text: &str| {
        let heading = "|Annex: passports|";
        let first = format!("Annex: passports\n|{text}|of the crew");
        let second = format!("Annex: passports\n{text}|of the crew|");
        let third = "Annex: passports\nof the crew\n|Another paragraph|";
        let walk = ["|Strictly confidential|", "|Page 1|", heading, &first, heading, &second, heading, third];
        vec![(["team.pdf".to_owned()].into(), walk.map(str::to_owned).to_vec())]
    };
    index(1, "The names");
    assert_eq!(notes(), expected("The names"), "a file that is not in the index is left out");
    assert_eq!((notes(), walked.get()), (expected("The names"), 8));
    index(1, "The names and the birthdays");
    assert_eq!(notes(), expected("The names and the birthdays"), "a better reader finds more in the same file");
    index(2, "The birthdays");
    assert_eq!(notes(), expected("The birthdays"));

    index(3, "A scan without text");
    let read_again = std::cell::Cell::new(false);
    let add = |_: &mut Vec<String>, _: &str, _: &str, _: &str| {
        if !read_again.replace(true) {
            index(3, "The passports");
        }
    };
    t.store.file_notes(&[uuid7(1)].into(), add).unwrap();
    assert_eq!(notes(), expected("The passports"), "notes on the text before are not those of the text now");

    index(4, "The rates");
    let read_again = std::cell::Cell::new(false);
    let add = |all: &mut Vec<String>, _: &str, text: &str, _: &str| {
        all.push(text.to_owned());
        if !read_again.replace(true) {
            index(5, "The names");
        }
    };
    let kotev_store::NotedFile { sha256, notes, .. } =
        t.store.file_notes(&[uuid7(1)].into(), add).unwrap().remove(&uuid7(1)).unwrap();
    assert_eq!(sha256, sha(4));
    assert!(notes.contains(&"The rates".to_owned()), "the file changed during the walk: {notes:?}");
}

#[test]
fn fr_16_what_may_be_used_again_and_its_audit_entry_are_saved_together_or_not_at_all() {
    let t = temp_store();
    let allowed = || t.store.reuse_allowed(&[sha(1)].into()).unwrap();
    index(&t.store, uuid7(1), "/bids/agreement.pdf", &["Confidential"]);
    t.store.allow_reuse(&sha(1), Some("told"), entry(1)).unwrap();
    assert_eq!(allowed(), [(sha(1), "told".to_owned())].into());
    t.store.allow_reuse(&sha(1), Some("told more"), entry(2)).unwrap();
    assert_eq!(allowed(), [(sha(1), "told more".to_owned())].into());
    t.store.allow_reuse(&sha(1), None, entry(3)).unwrap();
    assert_eq!(allowed(), BTreeMap::new());
    assert_eq!(t.store.records().unwrap().len(), 3);

    t.store.allow_reuse(&sha(1), Some("told"), entry(4)).unwrap();
    t.store.wipe_heritage_index().unwrap();
    assert_eq!(allowed(), BTreeMap::new(), "a wiped index keeps nothing about its files");
    let too_late = t.store.allow_reuse(&sha(1), Some("told"), entry(5)).unwrap_err();
    assert_eq!((too_late.kind, allowed()), (PortErrorKind::NotFound, BTreeMap::new()), "the index was wiped meanwhile");
    assert_eq!(t.store.records().unwrap().len(), 4);

    index(&t.store, uuid7(1), "/bids/agreement.pdf", &["Confidential"]);
    raw(&t.path)
        .execute_batch("CREATE TRIGGER full BEFORE INSERT ON audit_event BEGIN SELECT RAISE(ABORT, 'full'); END;")
        .unwrap();
    t.store.allow_reuse(&sha(1), Some("told"), entry(5)).unwrap_err();
    assert_eq!(allowed(), BTreeMap::new());
}

fn library_source(name: &str, passages: &[&str]) -> NewLibrarySource {
    let source = LibrarySource {
        name: name.to_owned(),
        licence: "CC-BY-4.0".to_owned(),
        redistribution: "allowed with attribution".to_owned(),
        jurisdiction: (name == "Procurement Act").then(|| "Exampleland".to_owned()),
        effective_date: (name == "Procurement Act").then(|| "2025-07-01".parse().unwrap()),
    };
    NewLibrarySource {
        source,
        text: passages.join("\n"),
        passages: passages.iter().map(|&text| text.to_owned()).collect(),
    }
}

#[test]
fn fr_94_a_library_is_replaced_as_a_whole_and_never_by_an_older_one() {
    let t = temp_store();
    assert_eq!(t.store.library().unwrap(), InstalledLibrary::default());
    let act = library_source("Procurement Act", &["Bids stay sealed.", "Bids open in public."]);
    let standard = library_source("Open standard", &["Keep a record of each weld."]);
    t.store.install_library(2, &[act.clone(), standard.clone()], entry(1)).unwrap();
    let library = InstalledLibrary { version: 2, sources: vec![standard.source.clone(), act.source.clone()] };
    assert_eq!(t.store.library().unwrap(), library);
    let passages = || t.store.search_library("bids", 5).unwrap().len();
    assert_eq!(t.store.library_text("Procurement Act").unwrap(), "Bids stay sealed.\nBids open in public.");
    assert_eq!((passages(), t.store.library_text("Another").unwrap()), (2, String::new()));

    assert_eq!(t.store.install_library(1, std::slice::from_ref(&act), entry(2)).unwrap_err(), OLDER_LIBRARY);
    assert_eq!(t.store.library().unwrap(), library);
    t.store.install_library(2, &[act.clone(), standard], entry(3)).unwrap();
    assert_eq!(passages(), 2, "the same library again changes nothing");

    t.store.install_library(3, std::slice::from_ref(&act), entry(4)).unwrap();
    assert_eq!(t.store.library().unwrap(), InstalledLibrary { version: 3, sources: vec![act.source] });
    assert_eq!(t.store.search_library("weld", 5).unwrap(), [], "a source that is gone is not found");
    assert_eq!(t.store.records().unwrap().len(), 3);

    raw(&t.path)
        .execute_batch("CREATE TRIGGER full BEFORE INSERT ON audit_event BEGIN SELECT RAISE(ABORT, 'full'); END;")
        .unwrap();
    t.store.install_library(4, &[library_source("Another", &["Text."])], entry(5)).unwrap_err();
    assert_eq!(t.store.library().unwrap().version, 3, "nothing changes without its audit entry");
    assert_eq!(t.store.search_library("sealed", 5).unwrap().len(), 1);
}

#[test]
fn fr_94_the_library_is_searched_by_its_words_and_apart_from_our_own_documents() {
    let t = temp_store();
    let act = library_source("Procurement Act", &["Bids stay sealed until the opening.", "A bond backs each bid."]);
    t.store
        .install_library(1, &[act.clone(), library_source("Open standard", &["Record each weld."])], entry(1))
        .unwrap();
    let found = |query: &str| -> Vec<String> {
        t.store.search_library(query, 5).unwrap().into_iter().map(|hit| hit.excerpt).collect()
    };
    assert_eq!(found("when are SEALED bids opened?"), ["Bids stay sealed until the opening."]);
    assert_eq!(found("procurement").len(), 2, "the name of a source counts for each of its passages");
    assert_eq!(found("text: weld* NEAR(\"record\")"), ["Record each weld."], "a query holds words and no operator");
    assert_eq!((found(""), found("?!"), found("concrete")), (vec![], vec![], vec![]));
    assert_eq!(t.store.search_library("sealed", 5).unwrap()[0].source, act.source);
    assert_eq!(t.store.search_library("bids", 1).unwrap().len(), 1);
    assert_eq!(t.store.keyword_search("sealed", 5).unwrap(), []);
    t.store.wipe_heritage_index().unwrap();
    assert_eq!(found("sealed").len(), 1, "public rules are no past bids");
}

#[test]
fn the_org_policy_is_the_default_until_one_is_saved() {
    let t = temp_store();
    assert_eq!(t.store.org_policy().unwrap(), OrgPolicy::default());
    let policy = OrgPolicy { mode_a_lock: true, sms_enabled: true, ..OrgPolicy::default() };
    t.store.set_org_policy(&policy).unwrap();
    assert_eq!(t.store.org_policy().unwrap(), policy);
}

#[test]
fn index_files_batch_with_ocr_replaces_stale_ocr_run_on_reindex() {
    let t = temp_store();
    let digest = sha(12);
    let file = SourceFile {
        file_id: uuid7(501),
        folder_id: uuid7(99),
        path: Path::new("/records/scan-pack.pdf"),
        sha256: &digest,
        size: 1024,
        modified_at: ts("2027-02-01T10:00:00Z"),
        margins: "",
    };
    let chunk = NewChunk {
        page: Some(PageNo::MIN),
        heading_path: &[],
        text: "Clause 4.1",
        goes_on: false,
        ocr_used: true,
        ocr_confidence: Some(85),
        embedding: None,
    };
    let first_run = kotev_store::NewOcrRun {
        run_id: uuid7(601),
        tender_id: None,
        doc_id: None,
        source_file_id: Some(uuid7(999)),
        doc_sha256: digest.clone(),
        engine: "rapidocr-onnxruntime".into(),
        model_manifest_sha256: None,
        languages: vec!["iso:fr".into()],
        pages_total: 1,
        pages_ocr: 1,
        mean_confidence: Some(85),
        min_confidence: Some(85),
        created_at: ts("2027-02-01T10:00:00Z"),
    };
    let second_run = kotev_store::NewOcrRun { run_id: uuid7(602), mean_confidence: Some(92), ..first_run.clone() };
    let chunks = [chunk];
    t.store.index_files_batch_with_ocr(&[(file, &chunks, Some(&first_run))]).unwrap();
    t.store.index_files_batch_with_ocr(&[(file, &chunks, Some(&second_run))]).unwrap();

    let runs = t.store.ocr_runs_for_source_file(uuid7(501)).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].run_id, uuid7(602));
    assert_eq!(runs[0].mean_confidence, Some(92));
}
