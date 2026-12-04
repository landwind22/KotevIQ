#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! The independent review of ADR-0042's clock rule (N-19) at the service (ADR-0048).

use std::sync::Arc;

use kotev_domain::event::{DocumentAdded, EventBody};
use kotev_domain::tender::{DocKind, ReadabilityReport};
use kotev_domain::time::UtcMillis;
use kotev_readiness::Rail;
use kotev_testkit::fixtures::{sha, text};
use kotev_testkit::{Pc, World};

fn document(w: &mut World, fingerprint: u8) -> EventBody {
    EventBody::DocumentAdded(DocumentAdded {
        doc_id: w.fresh(),
        file_name: text("Addendum 1.pdf"),
        sha256: sha(fingerprint),
        pages: Some(4),
        kind: DocKind::Annex,
        readability: ReadabilityReport::default(),
    })
}

fn minutes_after(at: UtcMillis, minutes: i64) -> UtcMillis {
    UtcMillis::new(at.get() + minutes * 60_000).unwrap()
}

/// N1. Every clock is right and this PC syncs all day. The HSE lead writes one document while
/// offline at hour 30 and uploads it at hour 36. The Bid Manager writes at hour 35 and 57 minutes
/// and this PC takes that three minutes later. The HSE lead's lateness is its own absence, not
/// this PC's clock, and with two writers in the day the alert needs both to look wrong.
#[test]
fn r44_n1_a_colleague_who_wrote_offline_and_uploaded_hours_later_does_not_raise_n_19_here() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let pc = Pc::new(w.device(w.finance_lead), w.now, 7_000_000, Arc::new(Rail));
    pc.service.receive(w.workpack_id, w.events.clone()).unwrap();
    let (workpack_id, opened) = (w.workpack_id, w.now);

    w.now = minutes_after(opened, 30 * 60);
    let body = document(&mut w, 61);
    w.write(w.hse_lead, body);
    let offline = w.events.pop().unwrap();

    w.now = minutes_after(opened, 35 * 60 + 57);
    let body = document(&mut w, 62);
    w.write(w.bid_manager, body);
    pc.clock.set(minutes_after(opened, 36 * 60));
    pc.service.receive(workpack_id, w.events.clone()).unwrap();
    let before = pc.service.clock_offset(&[workpack_id], pc.device_id).unwrap();
    println!("before the HSE lead's upload: {before:?} ms");
    assert!(before.is_some_and(|offset| !kotev_app::clock_looks_wrong(offset)), "control: {before:?}");

    pc.clock.set(minutes_after(opened, 36 * 60 + 5));
    pc.service.receive(workpack_id, vec![offline]).unwrap();
    let after = pc.service.clock_offset(&[workpack_id], pc.device_id).unwrap();
    println!("after the HSE lead's upload: {after:?} ms, {:?} minutes", after.map(|ms| ms / 60_000));
    assert!(after.is_some_and(|offset| !kotev_app::clock_looks_wrong(offset)), "N-19 raised with every clock right");
}

/// N2, admitted (ADR-0048). This PC's clock is three hours ahead. Two colleagues write five hours
/// apart and this PC takes each event five minutes after it was written. Each event was written
/// after this PC's previous arrival, so the allowance for this PC's absence counts both as on
/// time. From arrival times alone this is the same as F5's right clock on a PC that was away:
/// there the events were written three hours before a PC took them that had taken nothing since.
/// F5 must not raise N-19, so this does not either. It is raised once the others write closer
/// together than the clock is off.
#[test]
fn n2_admitted_a_clock_hours_ahead_on_a_tender_whose_writers_write_further_apart_raises_no_n_19() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let ahead = 3 * 60;
    let opened = w.now;
    let pc = Pc::new(w.device(w.finance_lead), minutes_after(opened, ahead), 7_000_000, Arc::new(Rail));
    pc.service.receive(w.workpack_id, w.events.clone()).unwrap();
    let workpack_id = w.workpack_id;
    for (wrote, key, fingerprint) in [(30 * 60, w.bid_manager, 63), (35 * 60, w.hse_lead, 64)] {
        w.now = minutes_after(opened, wrote);
        let body = document(&mut w, fingerprint);
        w.write(key, body);
        pc.clock.set(minutes_after(opened, wrote + 5 + ahead));
        pc.service.receive(workpack_id, w.events.clone()).unwrap();
    }
    let offset = pc.service.clock_offset(&[workpack_id], pc.device_id).unwrap();
    println!("this PC's clock is 180 minutes ahead; clock_offset says {offset:?} ms");
    assert_eq!(offset, Some(0), "admitted: read as on time, as F5's late arrivals are");
}
