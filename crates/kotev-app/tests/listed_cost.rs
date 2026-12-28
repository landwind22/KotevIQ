//! Finding F4 of the unit 2b review: `listed`, which every pull runs, costs time linear in this
//! PC's own events, not quadratic.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Instant;

use kotev_app::ports::{Commit, OwnHistory as _, ReadinessCalculator as _, WorkPackStore as _};
use kotev_domain::event::RecordedEvent;
use kotev_domain::fold::Fold;
use kotev_domain::ids::EventId;
use kotev_domain::readiness::BandThresholds;
use kotev_domain::state::TenderState;
use kotev_readiness::Rail;
use kotev_testkit::{Pc, World};

fn name(n: u32) -> EventId {
    let mut bytes = [0u8; 32];
    bytes[..4].copy_from_slice(&n.to_be_bytes());
    bytes[31] = 1;
    EventId::from_bytes(bytes)
}

/// Seconds `listed` takes on a PC with `k` own events in one chain, every one of them listed.
/// Only what `listed` reads is real: the device, the name and `own_prev`.
fn seconds_to_list(k: u32) -> f64 {
    let (world, _) = World::open_tender(|_| Vec::new());
    let template: RecordedEvent = world.events[0].clone();
    let (me, wp) = (template.meta.device_id, template.meta.workpack_id);
    let pc = Pc::new(me, world.now, 1, Arc::new(Rail));
    let events: Vec<RecordedEvent> = (0..k)
        .map(|n| {
            let mut e = template.clone();
            e.meta.event_id = name(n);
            e.payload.own_prev = n.checked_sub(1).map(name);
            e
        })
        .collect();
    let readiness = Rail.compute(&TenderState::default(), BandThresholds::default(), world.now);
    let commit = Commit {
        workpack_id: wp,
        new_events: &events,
        upload: false,
        fold: &Fold::default(),
        readiness: &readiness,
        audit: &[],
        held_at: world.now,
        pages: None,
    };
    pc.store.commit(commit).unwrap();
    let listing: BTreeSet<EventId> = events.iter().map(|e| e.meta.event_id).collect();
    let start = Instant::now();
    pc.service.listed(wp, me, &listing).unwrap();
    let seconds = start.elapsed().as_secs_f64();
    assert_eq!(pc.own_history.last_listed(wp).unwrap(), Some(name(k - 1)), "the newest listed own event");
    seconds
}

#[test]
#[ignore = "timing; run in release with --ignored --nocapture"]
fn f4_listed_costs_time_linear_in_this_pcs_own_events() {
    let times: Vec<f64> = [2_000, 4_000, 8_000, 16_000].into_iter().map(seconds_to_list).collect();
    eprintln!("own events 2000 4000 8000 16000: {times:.4?} s");
    // Eight times the events: about 8 times the time when linear, 64 times when quadratic.
    assert!(times[3] < 20.0 * times[0], "16,000 own events took {:.1} times as long as 2,000", times[3] / times[0]);
}
