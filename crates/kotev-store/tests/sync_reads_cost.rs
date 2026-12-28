//! Finding F11 of the unit 2b review: what one sync reads of a 50,000-event Work Pack in the
//! encrypted store.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::time::Instant;

use common::{Rail, temp_store};
use kotev_app::ports::{Commit, ReadinessCalculator as _, WorkPackStore as _};
use kotev_domain::event::RecordedEvent;
use kotev_domain::fold::Fold;
use kotev_domain::ids::EventId;
use kotev_domain::readiness::BandThresholds;
use kotev_domain::state::TenderState;
use kotev_domain::time::UtcMillis;
use kotev_testkit::World;

fn seconds<T>(read: impl FnOnce() -> T) -> (f64, T) {
    let start = Instant::now();
    let out = read();
    (start.elapsed().as_secs_f64(), out)
}

#[test]
#[ignore = "timing; run in release with --ignored --nocapture"]
fn f11_a_sync_of_a_fifty_thousand_event_work_pack_reads_names_not_events() {
    let (world, _) = World::open_tender(|_| Vec::new());
    let template: RecordedEvent = world.events[1].clone();
    let (wp, me, other) = (template.meta.workpack_id, world.device(world.bid_manager), world.device(world.hse_lead));
    let temp = temp_store();
    let readiness = Rail.compute(&TenderState::default(), BandThresholds::default(), world.now);
    let n: u32 = 50_000;
    for chunk in (0..n).collect::<Vec<_>>().chunks(5_000) {
        let events: Vec<RecordedEvent> = chunk
            .iter()
            .map(|i| {
                let mut e = template.clone();
                let mut bytes = [7u8; 32];
                bytes[..4].copy_from_slice(&i.to_be_bytes());
                e.meta.event_id = EventId::from_bytes(bytes);
                // One event in five is this PC's own, as on a team of five.
                e.meta.device_id = if i % 5 == 0 { me } else { other };
                e
            })
            .collect();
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
        temp.store.commit(commit).unwrap();
    }
    let later = UtcMillis::new(world.now.get() + 1).unwrap();
    let store = &temp.store;
    for _ in 0..3 {
        let (all, events) = seconds(|| store.events(wp).unwrap());
        let (first_held, held) = seconds(|| store.first_held(wp).unwrap());
        let (fold, _) = seconds(|| Fold::of(&events));
        let (names, ids) = seconds(|| store.event_ids(wp).unwrap());
        let (of_type, _) = seconds(|| store.events_of_type(wp, "TenderShredRequested").unwrap());
        let (mine, own) = seconds(|| store.events_of_device(wp, me).unwrap());
        let (lately, recent) = seconds(|| store.held_since(wp, later).unwrap());
        let tip = own.last().unwrap().meta.event_id;
        let (next, after_tip) = seconds(|| store.next_own_events(wp, tip).unwrap());
        assert_eq!(after_tip.len(), 0, "nothing after the tip");
        assert_eq!((events.len(), held.len(), ids.len(), own.len(), recent.len()), (50_000, 50_000, 50_000, 10_000, 0));
        eprintln!(
            "before, each of about 9 per sync: events() {all:.3} s; once: first_held() {first_held:.3} s; \
             each of 3: Fold::of {fold:.3} s"
        );
        eprintln!(
            "after: event_ids() {names:.3} s, events_of_type() {of_type:.4} s (twice), \
             next_own_events() {next:.4} s; \
             only without an own-history record, events_of_device() {mine:.3} s for 10,000 own; held_since() {lately:.4} s"
        );
    }
}
