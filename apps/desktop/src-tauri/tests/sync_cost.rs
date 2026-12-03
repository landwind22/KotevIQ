//! What a sync that brings nothing new costs on a large Work Pack (ADR-0045).
#![cfg(not(debug_assertions))]
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::time::Instant;

use common::{Team, open_tender};
use kotev_domain::event::{CriticalFlagSet, EventBody};
use kotev_sync::PullReport;
use kotev_testkit::fixtures::ts;

const EVENTS: u32 = 3_000;
const MORE_THAN_A_WEEK_AFTER_THE_EVENTS: &str = "2027-02-10T10:00:00Z";

fn seconds<T>(run: impl FnOnce() -> T) -> (f64, T) {
    let start = Instant::now();
    let out = run();
    (start.elapsed().as_secs_f64(), out)
}

#[test]
#[ignore = "timing, release builds only; run with cargo test --release -- --ignored --nocapture"]
fn a_sync_that_brings_nothing_new_costs_less_than_reading_the_work_pack_once() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let authority = team.authority.app();
    let (written, ()) = seconds(|| {
        for n in 0..EVENTS {
            let body = EventBody::CriticalFlagSet(CriticalFlagSet { critical: n % 2 == 0 });
            authority.execute(workpack_id, body).unwrap();
        }
    });
    while !authority.sync().unwrap().pushed.uploaded.is_empty() {}
    let now = ts(MORE_THAN_A_WEEK_AFTER_THE_EVENTS);
    team.set_clocks(MORE_THAN_A_WEEK_AFTER_THE_EVENTS);
    eprintln!("{EVENTS} events written in {written:.1} s");
    let mut ratios = Vec::new();
    for _ in 0..5 {
        let (sync, report) = seconds(|| authority.sync().unwrap());
        assert!(
            report.pulled[&workpack_id] == PullReport::default() && report.pushed.uploaded.is_empty(),
            "{report:?}"
        );
        let (read, keep) = seconds(|| authority.proposed_keep(workpack_id, authority.device_id(), now).unwrap());
        assert!(keep.is_some(), "the read found the authority's last event");
        eprintln!("sync {sync:.4} s, proposed_keep, which reads the Work Pack twice and folds it once, {read:.4} s");
        ratios.push(sync / read);
    }
    ratios.sort_by(f64::total_cmp);
    let median = ratios[ratios.len() / 2];
    assert!(median < 0.5, "a sync that brought nothing took {median:.2} times as long as proposed_keep");
}
