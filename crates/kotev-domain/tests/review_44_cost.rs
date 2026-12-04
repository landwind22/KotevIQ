#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::many_single_char_names,
    reason = "review harness"
)]
//! Review of ADR-0044: what a thief-built history costs every fold after entry 64. One shape per
//! process, so the peak memory read from /proc is this shape's.
//!
//! `SHAPE=forkflood H=1000 FORK=1 SCAN=1 REPS=1 cargo test --release --offline -p kotev-domain --test review_44_cost -- --ignored --nocapture`
//!
//! forkflood     no share and no take-over. The stolen sequencer A1 and a puppet Authority P hand
//!               the role back and forth H times, then the one that does not hold the role writes
//!               H hand-overs off the spine (the review-41 `offspine` shape). FORK=1 adds one
//!               sibling of A1's first hand-over, so the spine has one fork.
//! postrecovery  the honest ceremony is done: A2 took over from A1 keeping A1's last event before
//!               the loss. Later the removed A1 and P, which never pulled the take-over, hand the
//!               role back and forth H times from that event.
//! SCAN=1 gives A1 and P a second root event each, so neither is one own chain.

mod common;

use std::time::Instant;

use common::{Mini, checkpoint, hand_over, take_over};
use kotev_domain::org::Role;

fn env(name: &str, default: usize) -> usize {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

fn peak() -> String {
    std::fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find(|l| l.starts_with("VmHWM"))
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .to_string()
}

#[test]
#[ignore = "review cost harness"]
fn r44_cost() {
    let shape = std::env::var("SHAPE").unwrap_or_else(|_| "forkflood".into());
    let h = env("H", 500);
    let fork = env("FORK", 1) == 1;
    let scan = env("SCAN", 0) == 1;
    let reps = env("REPS", 1);
    let mut w = Mini::new();
    let a1 = w.dev(Role::Authority);
    let p = w.dev(Role::Authority);
    let a2 = w.dev(Role::Authority);
    let bm = w.dev(Role::BidManager);
    let l1 = w.dev(Role::DepartmentLead);
    let l2 = w.dev(Role::DepartmentLead);
    let c = w.create(&bm, &a1, (&l1, &l2));
    let keep = w.ev(&a1, &[c], None, checkpoint(), 1);
    if shape == "postrecovery" {
        let t = w.write(&a2, &[keep], None, take_over(&a1, Some(keep)), 3, false, true, |_| true);
        w.ev(&a2, &[t], Some(t), checkpoint(), 4);
    }
    if scan {
        w.ev(&a1, &[c], None, checkpoint(), 1);
        w.ev(&p, &[c], None, checkpoint(), 1);
    }
    let devs = [a1, p];
    let mut own = [Some(keep), None];
    let mut last = keep;
    for k in 0..h {
        let who = k % 2;
        let e = w.ev(&devs[who], &[last], own[who], hand_over(&devs[1 - who]), 5);
        if k == 0 && fork && shape == "forkflood" {
            w.ev(&devs[0], &[keep], Some(keep), checkpoint(), 5);
        }
        own[who] = Some(e);
        last = e;
    }
    if shape == "forkflood" {
        let other = 1 - (h % 2);
        for _ in 0..h {
            let e = w.ev(&devs[other], &[last], own[other], hand_over(&devs[h % 2]), 5);
            own[other] = Some(e);
        }
    }
    let all = w.all();
    for rep in 0..reps {
        let t0 = Instant::now();
        let fold = w.fold(all.iter().copied());
        let secs = t0.elapsed().as_secs_f64();
        println!(
            "shape={shape} H={h} fork={fork} scan={scan} events={} rep={rep} fold_s={secs:.3} spine={} removed={} succession_conflict={} anchor_forked={} sequencer_is_a2={} link_visits={} bound_4x64n={} peak_kb={}",
            all.len(),
            fold.spine.len(),
            fold.removed.len(),
            fold.reports.succession_conflict.len(),
            fold.reports.anchor_forked.len(),
            fold.sequencer == Some(a2.device_id),
            fold.link_visits,
            4 * 64 * all.len(),
            peak()
        );
    }
}
