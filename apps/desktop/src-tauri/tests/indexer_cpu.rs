#![cfg(target_os = "linux")]
//! UC-03 background indexing CPU. This binary holds only this test, because the measurement
//! reads `/proc/self/stat` for the whole process. A sibling test in the library binary, such as
//! Mode A starting llama-server, would otherwise count toward the 20% gate.
#![allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

use std::fs;
use std::sync::{Arc, Mutex};

use kotev_desktop::indexer::{FilesWithoutText, RunLimits, index_selected_folders};
use kotev_domain::time::UtcMillis;
use kotev_store::{FolderRuleKind, Store};
use kotev_testkit::fakes::{FakeDigest, SeqIds};

#[test]
fn uc_03_background_indexing_stays_under_twenty_percent_cpu() {
    let root = tempfile::tempdir().unwrap();
    let allowed = root.path().join("Projects");
    fs::create_dir_all(&allowed).unwrap();
    for n in 0..160 {
        let body =
            format!("Heritage note {n} about ISO 9001 quality management and environmental compliance.\n").repeat(64);
        fs::write(allowed.join(format!("note-{n}.md")), body).unwrap();
    }
    let store = Store::open_in_memory(Arc::new(FakeDigest)).unwrap();
    let now = UtcMillis::new(1_800_000_000_000).unwrap();
    let ids = SeqIds::from(1);
    let folder = fs::canonicalize(&allowed).unwrap();
    store.save_heritage_folder(folder.to_str().unwrap(), FolderRuleKind::Allow, now).unwrap();
    let ticks_before = process_cpu_ticks();
    let started = std::time::Instant::now();
    let limits = RunLimits {
        stop: &|| false,
        without_text: &FilesWithoutText::default(),
        folder_list: &Mutex::default(),
        max_cpu_percent: Some(15),
    };
    let summary = index_selected_folders(&store, None, None, &ids, now, &limits).unwrap();
    let wall = started.elapsed();
    let ticks_after = process_cpu_ticks();
    assert_eq!(summary.files_indexed, 160);
    let delta = u32::try_from(ticks_after.saturating_sub(ticks_before)).unwrap();
    let cpu_secs = f64::from(delta) / 100.0;
    let wall_secs = wall.as_secs_f64().max(0.001);
    let percent = 100.0 * cpu_secs / wall_secs;
    eprintln!("indexing used {percent:.1}% of one core over {wall_secs:.3}s ({cpu_secs:.3}s CPU)");
    assert!(percent < 20.0, "indexing used {percent:.1}% of one core over {wall_secs:.3}s ({cpu_secs:.3}s CPU)");
}

fn process_cpu_ticks() -> u64 {
    let stat = fs::read_to_string("/proc/self/stat").unwrap();
    let after_comm = stat.rsplit_once(')').unwrap().1;
    let fields: Vec<&str> = after_comm.split_whitespace().collect();
    let utime: u64 = fields[11].parse().unwrap();
    let stime: u64 = fields[12].parse().unwrap();
    utime + stime
}
