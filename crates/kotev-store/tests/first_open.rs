//! Its own test binary, because the race it guards lives only at the first SQLite use in a
//! process: SQLite marks itself initialised before SQLCipher's own initialisation has finished,
//! so a store keyed on another thread in that window was refused as "not initialized".

use std::sync::{Arc, Barrier};

use kotev_store::Store;
use kotev_testkit::fakes::FakeDigest;

#[test]
fn stores_opened_on_many_threads_at_the_first_sqlite_use_in_a_process_all_open() {
    const THREADS: usize = 32;
    let dir = tempfile::tempdir().unwrap();
    let start = Arc::new(Barrier::new(THREADS));
    let opened: Vec<_> = (0..THREADS)
        .map(|n| {
            let path = dir.path().join(format!("{n}.db"));
            let start = Arc::clone(&start);
            std::thread::spawn(move || {
                start.wait();
                Store::open(&path, &[7; 32], Arc::new(FakeDigest)).map(drop)
            })
        })
        .collect();
    let refused: Vec<_> = opened.into_iter().map(|t| t.join().unwrap()).filter_map(Result::err).collect();
    assert!(refused.is_empty(), "{} of {THREADS} stores refused: {refused:?}", refused.len());
}
