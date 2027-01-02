//! The executable model's hand-built event sets (`.audit/evidence/fold-redesign/model-v3`), and
//! the independent review's proving tests, each asserting what the final design gives: gone,
//! reported, or admitted by the design's "what it still cannot do".
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
#![allow(clippy::many_single_char_names, reason = "events are named as the model's scenarios name them")]

mod common;

use std::collections::BTreeSet;

use common::{Mini, RETENTION, checkpoint, confirm, hand_over, is_final, outcome, rotate, shred, take_over, verdict};
use kotev_domain::DomainError;
use kotev_domain::event::{
    CriticalFlagSet, DeadlineConfirmed, DocumentAdded, EventBody, GateRuled, ManifestPublished, OutcomeRecorded,
    RecordedEvent, SectionVersionPublished, ShredReason,
};
use kotev_domain::fold::Fold;
use kotev_domain::ids::{EventId, KeyCommitment, VersionId};
use kotev_domain::org::Actor;
use kotev_domain::org::Role::{Authority, BidManager, DepartmentLead};
use kotev_domain::tender::{DocKind, LeadDraft, Outcome, ReadabilityReport, RequirementStatus};
use kotev_testkit::World;
use kotev_testkit::fixtures::{id, sha, text, ts};

fn set(events: &[EventId]) -> Vec<EventId> {
    events.to_vec()
}

fn with(base: &[EventId], more: &[EventId]) -> Vec<EventId> {
    base.iter().chain(more).copied().collect()
}

#[test]
fn a_another_authority_pcs_concurrent_checkpoint_is_an_ordinary_refused_event() {
    let mut w = Mini::new();
    let (a1, a2, m1, m2) = (w.dev(Authority), w.dev(Authority), w.dev(DepartmentLead), w.dev(DepartmentLead));
    let c = w.create(&a1, &a1, (&m1, &m2));
    let d = w.doc(1);
    let e1 = w.ev(&m1, &[c], None, d, 2);
    let d = w.doc(1);
    let e2 = w.write(&m2, &[c], None, d, 3, false, false, |n| n < e1);
    let k1 = w.seq(&a1, &[e1], Some(c), checkpoint(), 4);
    let k2 = w.ev(&a2, &[e1, e2], None, checkpoint(), 5);
    let s = set(&[c, e1, e2, k1]);
    let (fs, ft) = (w.fold(s.clone()), w.fold(with(&s, &[k2])));
    assert_eq!((verdict(&fs, e1).as_str(), is_final(&fs, e1)), ("A", true));
    assert_eq!(verdict(&ft, e1), "A", "the other Authority PC changes no batch");
    assert_eq!(verdict(&ft, k2), "R:NotSequencer");
}

#[test]
fn a2_a_removal_keeps_the_verdicts_of_the_rotations_past_whatever_arrives_concurrently() {
    let mut w = Mini::new();
    let (a1, a2, m) = (w.dev(Authority), w.dev(Authority), w.dev(DepartmentLead));
    let c = w.create(&a1, &a1, (&m, &m));
    let d = w.doc(1);
    let e = w.ev(&m, &[c], None, d, 1);
    let r = w.seq(&a1, &[e], Some(c), rotate(2, &[&m]), 2);
    let d = w.doc(1);
    let x = w.ev(&a2, &[c], None, d, 3);
    let past = w.fold(w.closure([r]));
    let all = w.fold(w.all());
    assert_eq!(verdict(&past, e), "A");
    assert_eq!(verdict(&all, e), "A", "invariant 5");
    assert_eq!(verdict(&all, x), "R:DuplicateDocument");
    assert!(all.state.removed_devices.contains(&m.device_id));
}

#[test]
fn b_an_insider_that_shows_two_copies_picks_which_stands_and_is_reported_forked_and_contested() {
    let mut w = Mini::new();
    let (a, m1, m2, m3, x) =
        (w.dev(Authority), w.dev(DepartmentLead), w.dev(DepartmentLead), w.dev(DepartmentLead), w.dev(DepartmentLead));
    let c = w.create(&a, &a, (&m1, &m2));
    let k0 = w.seq(&a, &[c], Some(c), checkpoint(), 1);
    let first = w.doc(1);
    let ea = w.ev(&x, &[k0], None, first.clone(), 2);
    let d = w.doc(1);
    let eb = w.ev(&x, &[k0], None, d, 2);
    let h1 = w.ev(&m1, &[ea], None, Mini::read(&first), 3);
    let d = w.doc(2);
    let h2 = w.ev(&m2, &[eb], None, d, 4);
    let d = w.doc(3);
    let h3 = w.ev(&m3, &[eb], None, d, 4);
    let k1 = w.seq(&a, &[h1, h2, h3], Some(k0), checkpoint(), 6);
    let ft = w.fold(w.all());
    assert_eq!(verdict(&ft, ea), "R:DuplicateDocument", "the copy more devices relied on stands");
    assert_eq!(verdict(&ft, h1), "R:UnknownReference", "admitted: honest work on the losing copy is refused");
    assert!(is_final(&ft, ea) && is_final(&ft, h1));
    assert!(ft.reports.forked.contains_key(&x.device_id));
    assert!(ft.reports.contested.contains_key(&x.device_id));
    assert_eq!(ft.spine.last(), Some(&k1));
}

#[test]
fn c1_a_lost_authority_pcs_early_shred_after_the_take_over_is_removed_and_shreds_nothing() {
    let mut w = Mini::new();
    let (a1, a2, m1) = (w.dev(Authority), w.dev(Authority), w.dev(DepartmentLead));
    let c = w.create(&a1, &a1, (&m1, &m1));
    w.write(&a2, &[c], None, take_over(&a1, Some(c)), 5, true, true, |_| true);
    let q = w.seq(&a1, &[c], Some(c), shred(ShredReason::ClientRequested), 6);
    w.ev(&m1, &[q], None, confirm(q), 7);
    let f = w.fold(w.all());
    assert_eq!(f.shredded, None);
    assert_eq!(verdict(&f, q), "X");
}

#[test]
fn c2_a_retention_shred_is_not_final_while_the_confirmation_is_written_before_retention() {
    let mut w = Mini::new();
    let (a1, m1) = (w.dev(Authority), w.dev(DepartmentLead));
    let c = w.create(&a1, &a1, (&m1, &m1));
    let o = w.seq(&a1, &[c], Some(c), outcome(), 10);
    let q = w.seq(&a1, &[o], Some(o), shred(ShredReason::RetentionReached), 10 + i64::from(RETENTION));
    w.ev(&m1, &[q], None, confirm(q), 12);
    let f = w.fold(w.all());
    assert_eq!(verdict(&f, q), "A", "the request is valid in its own past");
    assert_eq!(f.shredded, None, "the confirmer's own clock is before retention");
}

#[test]
fn c15_a_retention_shred_needs_a_confirmation_from_another_person_not_only_another_device() {
    let mut w = Mini::new();
    let (a1, m1) = (w.dev(Authority), w.dev(DepartmentLead));
    let a1_on_creators_pc = Actor { device_id: m1.device_id, ..a1 };
    let c = w.create(&m1, &a1, (&m1, &m1));
    let o = w.seq(&a1, &[c], None, outcome(), 10);
    let q = w.seq(&a1, &[o], Some(o), shred(ShredReason::RetentionReached), 10 + i64::from(RETENTION));
    w.ev(&a1_on_creators_pc, &[q], Some(c), confirm(q), 20 + i64::from(RETENTION));
    assert_eq!(w.fold(w.all()).shredded, None, "one person cannot request and confirm a shred");
    w.ev(&m1, &[q], Some(c), confirm(q), 20 + i64::from(RETENTION));
    assert!(w.fold(w.all()).shredded.is_some(), "a second person's confirmation makes it final");
}

#[test]
fn c3_a_take_over_whose_keep_is_before_the_thiefs_back_dated_close_stops_the_shred() {
    let mut w = Mini::new();
    let (a1, a2, m1) = (w.dev(Authority), w.dev(Authority), w.dev(DepartmentLead));
    let c = w.create(&m1, &a1, (&m1, &m1));
    let d = w.doc(1);
    let m = w.ev(&m1, &[c], Some(c), d, 20);
    let o = w.seq(&a1, &[m], None, outcome(), 20 - 1000);
    let q = w.seq(&a1, &[o], Some(o), shred(ShredReason::RetentionReached), 21);
    let s = set(&[c, m, o, q]);
    let early = w.write(&a2, &[m], None, take_over(&a1, Some(c)), 23, true, true, |_| true);
    let f1 = w.fold(with(&s, &[early]));
    assert_eq!((verdict(&f1, o).as_str(), verdict(&f1, q).as_str(), f1.shredded), ("X", "X", None));

    let k_late = w.ev(&m1, &[q], Some(m), confirm(q), 71);
    let late = w.write(&a2, &[q], None, take_over(&a1, Some(q)), 23, true, true, |_| true);
    let f2 = w.fold(with(&s, &[late, k_late]));
    assert_eq!((verdict(&f2, o).as_str(), verdict(&f2, q).as_str()), ("A", "A"));
    assert!(f2.shredded.is_some(), "admitted: a keep after the thief's acts keeps them (the keep window)");
}

#[test]
fn d_a_sequencer_that_forks_its_chain_is_reported_and_the_branch_with_the_smaller_name_wins_a_tie() {
    let mut w = Mini::new();
    let (a, m1, m2, m4) = (w.dev(Authority), w.dev(DepartmentLead), w.dev(DepartmentLead), w.dev(DepartmentLead));
    let c = w.create(&a, &a, (&m1, &m2));
    let d = w.doc(1);
    let e1 = w.ev(&m1, &[c], None, d, 1);
    let c1 = w.seq(&a, &[e1], Some(c), checkpoint(), 2);
    let d = w.doc(2);
    let e2 = w.ev(&m2, &[c1], None, d, 3);
    let d = w.doc(2);
    let e4 = w.write(&m4, &[c1], None, d, 3, false, false, |n| n < e2);
    let c2 = w.seq(&a, &[e2, e4], Some(c1), checkpoint(), 4);
    let r1 = w.write(&a, &[e2], Some(c1), checkpoint(), 9, true, false, |n| n < c2);
    let ft = w.fold(w.all());
    assert_eq!(ft.reports.anchor_forked.get(&c1), Some(&[c2, r1].into()));
    assert!(ft.spine.contains(&r1) && !ft.spine.contains(&c2));
    assert_eq!(verdict(&ft, c2), "R:NotSequencer", "the losing branch's Authority act is refused");
}

#[test]
fn d2_an_honest_restore_plus_a_deleter_forks_the_spine_and_the_branch_more_devices_hold_wins() {
    let mut w = Mini::new();
    let (a, m1, m2, m3) = (w.dev(Authority), w.dev(DepartmentLead), w.dev(DepartmentLead), w.dev(DepartmentLead));
    let c = w.create(&a, &a, (&m1, &m2));
    let d = w.doc(1);
    let e1 = w.ev(&m1, &[c], None, d, 1);
    let c1 = w.seq(&a, &[e1], Some(c), checkpoint(), 2);
    let d = w.doc(2);
    let e3 = w.ev(&m3, &[c1], None, d, 3);
    let d = w.doc(2);
    let e2 = w.write(&m2, &[c1], None, d, 3, false, false, |n| n < e3);
    let c2 = w.seq(&a, &[e3], Some(c1), checkpoint(), 4);
    let d = w.doc(4);
    w.ev(&m3, &[c2], Some(e3), d, 5);
    // A larger name than c2, so only the count of devices holding it can pick it.
    let r1 = w.write(&a, &[e2, e3], Some(c1), checkpoint(), 9, true, false, |n| n > c2);
    let d = w.doc(5);
    w.ev(&m2, &[r1], Some(e2), d, 10);
    let d = w.doc(6);
    w.ev(&m1, &[r1], Some(e1), d, 10);
    let ft = w.fold(w.all());
    assert!(ft.reports.anchor_forked.contains_key(&c1));
    assert!(ft.spine.contains(&r1), "two devices hold r1 without c2, one holds c2");
}

#[test]
fn e_withholding_an_event_the_sequencer_closed_makes_the_closing_spine_events_wait_until_it_is_held() {
    let mut w = Mini::new();
    let (a, m1, x) = (w.dev(Authority), w.dev(DepartmentLead), w.dev(DepartmentLead));
    let c = w.create(&a, &a, (&m1, &m1));
    let d = w.doc(1);
    let xe = w.ev(&x, &[c], None, d, 1);
    let k1 = w.seq(&a, &[xe], Some(c), checkpoint(), 2);
    let d = w.doc(2);
    let e = w.ev(&m1, &[c], None, d, 3);
    let k2 = w.seq(&a, &[e], Some(k1), checkpoint(), 4);
    let s = set(&[c, k1, e, k2]);
    let fs = w.fold(s.clone());
    assert_eq!((verdict(&fs, k1).as_str(), verdict(&fs, k2).as_str()), ("W", "W"));
    assert!(w.fold(with(&s, &[xe])).waiting.is_empty());
}

#[test]
fn f_and_g_grinding_a_relier_name_does_not_pick_between_two_other_pcs_relied_adds() {
    let mut w = Mini::new();
    let a = w.dev(Authority);
    let (m1, m2, m3, m4, x) = (
        w.dev(DepartmentLead),
        w.dev(DepartmentLead),
        w.dev(DepartmentLead),
        w.dev(DepartmentLead),
        w.dev(DepartmentLead),
    );
    let c = w.create(&a, &a, (&m1, &m2));
    let d = w.doc(1);
    let e1 = w.ev(&m1, &[c], None, d, 1);
    let d = w.doc(1);
    let e2 = w.ev(&m2, &[c], None, d, 1);
    let d = w.doc(3);
    let r1 = w.ev(&m3, &[e1], None, d, 2);
    let d = w.doc(4);
    let r2 = w.write(&m4, &[e2], None, d, 2, false, false, |n| n > r1);
    let d = w.doc(5);
    let x0 = w.write(&x, &[e1, e2], None, d, 3, false, false, |n| n > r1.max(r2));
    let s = set(&[c, e1, e2, r1, r2, x0]);
    let d = w.doc(6);
    let x1 = w.write(&x, &[e2], Some(x0), d, 4, false, false, |n| n < r1.min(r2));
    let k = w.seq(&a, &[r1, r2, x1], Some(c), checkpoint(), 5);
    let (fs, ft) = (w.fold(s.clone()), w.fold(with(&s, &[x1, k])));
    assert_eq!(verdict(&fs, e1), "A");
    assert_eq!((verdict(&ft, e1).as_str(), is_final(&ft, e1)), ("A", true));
}

#[test]
fn n1_two_attested_take_overs_at_once_the_smaller_name_wins_and_the_loser_is_reported() {
    let mut w = Mini::new();
    let (a1, a2, a3) = (w.dev(Authority), w.dev(Authority), w.dev(Authority));
    let (m1, m2) = (w.dev(DepartmentLead), w.dev(DepartmentLead));
    let c = w.create(&a1, &a1, (&m1, &m2));
    let d = w.doc(1);
    let e1 = w.ev(&m1, &[c], None, d, 2);
    let d = w.doc(1);
    let e2 = w.write(&m2, &[c], None, d, 2, false, false, |n| n < e1);
    let t2 = w.write(&a2, &[e1], None, take_over(&a1, Some(c)), 3, true, true, |_| true);
    let t3 = w.write(&a3, &[e2], None, take_over(&a1, Some(c)), 3, true, true, |n| n < t2);
    let s = set(&[c, e1, e2, t2]);
    let (fs, ft) = (w.fold(s.clone()), w.fold(with(&s, &[t3])));
    assert_eq!((verdict(&fs, e1).as_str(), is_final(&fs, e1)), ("A", true));
    assert_eq!(ft.sequencer, Some(a3.device_id));
    assert_eq!(verdict(&ft, e1), "R:DuplicateDocument", "admitted: two concurrent changes can flip Final");
    assert_eq!(ft.reports.succession_conflict.get(&t2), Some(&[t3].into()), "and it is flagged");
}

#[test]
fn n2_a_hand_over_concurrent_with_an_attested_take_over_loses_and_is_reported() {
    let mut w = Mini::new();
    let (a1, a2, a3) = (w.dev(Authority), w.dev(Authority), w.dev(Authority));
    let (m1, m2) = (w.dev(DepartmentLead), w.dev(DepartmentLead));
    let c = w.create(&a1, &a1, (&m1, &m2));
    let d = w.doc(1);
    let e1 = w.ev(&m1, &[c], None, d, 2);
    let h = w.seq(&a1, &[e1], Some(c), hand_over(&a2), 3);
    let d = w.doc(1);
    let e2 = w.write(&m2, &[c], None, d, 3, false, false, |n| n < e1);
    w.seq(&a2, &[h, e2], None, checkpoint(), 4);
    let t3 = w.write(&a3, &[c], None, take_over(&a1, Some(c)), 4, true, true, |_| true);
    let ft = w.fold(w.all());
    assert_eq!(ft.sequencer, Some(a3.device_id), "a take-over beats a hand-over");
    assert_eq!(verdict(&ft, h), "X");
    assert_eq!(ft.reports.succession_conflict.get(&h), Some(&[t3].into()));
}

#[test]
fn n3_a_sequencer_fork_with_a_ground_name_is_reported() {
    let mut w = Mini::new();
    let (s_, m1, m2, m3) = (w.dev(Authority), w.dev(DepartmentLead), w.dev(DepartmentLead), w.dev(DepartmentLead));
    let c = w.create(&s_, &s_, (&m1, &m2));
    let d = w.doc(1);
    let e1 = w.ev(&m1, &[c], None, d, 1);
    let d = w.doc(1);
    let e2 = w.ev(&m2, &[c], None, d, 1);
    let k1 = w.seq(&s_, &[e1], Some(c), checkpoint(), 2);
    let d = w.doc(3);
    let h1 = w.ev(&m3, &[k1], None, d, 3);
    let k1b = w.write(&s_, &[e2], Some(c), checkpoint(), 3, true, false, |n| n < k1);
    for (by, own, n) in [(&m1, e1, 4), (&m2, e2, 5)] {
        let d = w.doc(n);
        w.ev(by, &[h1, k1b], Some(own), d, 4);
    }
    let d = w.doc(6);
    w.ev(&m3, &[k1b], Some(h1), d, 4);
    let ft = w.fold(w.all());
    assert_eq!(ft.reports.anchor_forked.get(&c), Some(&[k1, k1b].into()), "admitted, and always flagged");
}

#[test]
fn n4_a_sequencer_clock_a_month_ahead_bounds_later_events_below_and_the_creation_bounds_none() {
    let mut w = Mini::new();
    let (s_, m1) = (w.dev(Authority), w.dev(DepartmentLead));
    let c = w.create(&s_, &s_, (&m1, &m1));
    let k1 = w.seq(&s_, &[c], Some(c), checkpoint(), 1100);
    let d = w.doc(1);
    let p = w.ev(&m1, &[k1], None, d, 50);
    let fs = w.fold(set(&[c, k1, p]));
    assert_eq!(fs.verdict(p).map(|j| j.at), Some(Mini::at(1100)), "admitted until the clock alert is acted on");
    w.seq(&s_, &[p], Some(k1), checkpoint(), 1101);
    assert_eq!(w.fold(w.all()).verdict(p).map(|j| j.at), Some(Mini::at(1100)));

    let mut w = Mini::new();
    let (s_, m1) = (w.dev(Authority), w.dev(DepartmentLead));
    let c = w.create_at(&s_, &s_, (&m1, &m1), 1000);
    let d = w.doc(1);
    let p = w.ev(&m1, &[c], None, d, 30);
    assert_eq!(w.fold(w.all()).verdict(p).map(|j| j.at), Some(Mini::at(30)), "N4b: the creation bounds no time");
    w.seq(&s_, &[p], Some(c), checkpoint(), 130);
    assert_eq!(w.fold(w.all()).verdict(p).map(|j| j.at), Some(Mini::at(30)));
}

#[test]
fn n5_a_sequencer_clock_behind_at_the_close_lets_an_honest_confirmation_shred_early_in_the_fold() {
    let mut w = Mini::new();
    let (s_, m1) = (w.dev(Authority), w.dev(DepartmentLead));
    let c = w.create(&m1, &s_, (&m1, &m1));
    let o = w.seq(&s_, &[c], None, outcome(), 10 - 1000);
    let q = w.seq(&s_, &[o], Some(o), shred(ShredReason::RetentionReached), 12);
    w.ev(&m1, &[q], Some(c), confirm(q), 13);
    // Admitted in the fold. The confirmation software rule (unit 2b) counts retention from the
    // moment this PC first held the close, so an honest PC does not write this confirmation.
    assert!(w.fold(w.all()).shredded.is_some());
}

/// N6 and finding F3 of the unit 2b review: the thief, still the sequencer, rotates the
/// successor's device out after the loss. The rotation is after `keep`, so the take-over cuts
/// it, and a removal the take-over cuts does not count against its writer.
#[test]
fn n6_a_take_over_counts_though_a_rotation_after_keep_removed_its_writer_and_cuts_that_rotation() {
    let mut w = Mini::new();
    let (a1, a2) = (w.dev(Authority), w.dev(Authority));
    let (m1, m2) = (w.dev(DepartmentLead), w.dev(DepartmentLead));
    let c = w.create(&a1, &a1, (&m1, &m2));
    let d = w.doc(1);
    let e1 = w.ev(&m1, &[c], None, d, 1);
    let k0 = w.seq(&a1, &[e1], Some(c), checkpoint(), 2);
    let r = w.seq(&a1, &[k0], Some(k0), rotate(2, &[&a2, &m1]), 5);
    let d = w.doc(7);
    let e1b = w.ev(&m1, &[e1], Some(e1), d, 6);
    let t = w.write(&a2, &[r, e1b], None, take_over(&a1, Some(k0)), 7, true, true, |_| true);
    let ft = w.fold(w.all());
    assert_eq!(ft.sequencer, Some(a2.device_id), "the take-over counts");
    assert_eq!(verdict(&ft, t), "A");
    assert_eq!(verdict(&ft, r), "X", "the thief's rotation is cut");
    assert!(!ft.state.removed_devices.contains(&m1.device_id) && !ft.state.removed_devices.contains(&a2.device_id));
    assert_eq!(verdict(&ft, e1b), "A");
}

/// Finding F2 of the unit 2b review: the thief, still the sequencer, acts after the loss and
/// hands the sequencer to a puppet Authority device it listed. The successor's take-over names
/// the puppet, the sequencer of its own past, and keeps the stolen PC's last event before the
/// loss, a spine event of an earlier tenure: everything on the spine after it is cut, and every
/// device that held the role after it is removed.
#[test]
fn f2_a_take_over_that_keeps_an_earlier_tenures_spine_event_removes_every_later_sequencer() {
    let mut w = Mini::new();
    let (a1, puppet, a2) = (w.dev(Authority), w.dev(Authority), w.dev(Authority));
    let (bm, m1) = (w.dev(BidManager), w.dev(DepartmentLead));
    let c = w.create(&bm, &a1, (&m1, &m1));
    let d = w.doc(1);
    let e = w.ev(&m1, &[c], None, d, 1);
    let k = w.seq(&a1, &[e], Some(c), checkpoint(), 2);
    let theft = w.seq(&a1, &[k], Some(k), EventBody::CriticalFlagSet(CriticalFlagSet { critical: false }), 3);
    let h = w.seq(&a1, &[theft], Some(theft), hand_over(&puppet), 4);
    let p = w.seq(&puppet, &[h], None, checkpoint(), 5);
    let d = w.doc(2);
    let e2 = w.ev(&m1, &[p], Some(e), d, 6);
    let view: BTreeSet<EventId> = w.all().into_iter().collect();
    assert_eq!(w.fold(view.iter().copied()).sequencer, Some(puppet.device_id));
    let t = w.draft(&a2, &view, take_over(&puppet, Some(k)), 7).unwrap();
    w.set_attested(t);
    let fold = w.fold(w.all());
    assert_eq!(fold.sequencer, Some(a2.device_id));
    assert_eq!(fold.spine, vec![c, k, t]);
    for gone in [theft, h, p] {
        assert_eq!(verdict(&fold, gone), "X", "everything on the spine after `keep` is cut");
    }
    assert_eq!(verdict(&fold, e2), "A", "a member's work after the loss stays");
    assert!(fold.state.removed_devices.is_superset(&[a1.device_id, puppet.device_id].into()));
    assert!(fold.state.tender.as_ref().unwrap().critical, "the tender as it was at `keep`");
    assert_eq!(fold.reports.spine_cut.get(&t), Some(&[theft, h, p].into()));
    assert!(fold.reports.order_invalid.is_empty(), "the successor's honest order is its batch");
}

/// The root of trust acting: a take-over may cut back across an earlier take-over it saw, and
/// the earlier successor is removed with every other later sequencer.
#[test]
fn f2_a_take_over_may_cut_back_across_an_earlier_take_over_it_saw() {
    let mut w = Mini::new();
    let (a1, s1, s2, m1) = (w.dev(Authority), w.dev(Authority), w.dev(Authority), w.dev(DepartmentLead));
    let c = w.create(&a1, &a1, (&m1, &m1));
    let k = w.seq(&a1, &[c], Some(c), checkpoint(), 1);
    let x = w.seq(&a1, &[k], Some(k), checkpoint(), 2);
    let t1 = w.write(&s1, &[x], None, take_over(&a1, Some(x)), 3, true, true, |_| true);
    let y = w.seq(&s1, &[t1], Some(t1), checkpoint(), 4);
    let t2 = w.write(&s2, &[y], None, take_over(&s1, Some(k)), 5, true, true, |_| true);
    let fold = w.fold(w.all());
    assert_eq!((fold.sequencer, fold.spine.clone()), (Some(s2.device_id), vec![c, k, t2]));
    for gone in [x, t1, y] {
        assert_eq!(verdict(&fold, gone), "X");
    }
    assert!(fold.state.removed_devices.is_superset(&[a1.device_id, s1.device_id].into()));
}

/// The thief hands the role to the successor's own device after the theft. The successor's
/// take-over is from itself and cuts back to `keep`: the thief is removed, and the writer, which
/// held the role after `keep`, re-anchors instead of being removed.
#[test]
fn f2_a_thief_that_hands_the_role_to_the_successor_still_loses_what_it_wrote_after_keep() {
    let mut w = Mini::new();
    let (a1, a2, bm, m1) = (w.dev(Authority), w.dev(Authority), w.dev(BidManager), w.dev(DepartmentLead));
    let c = w.create(&bm, &a1, (&m1, &m1));
    let k = w.seq(&a1, &[c], None, checkpoint(), 1);
    let d = w.doc(1);
    let theft = w.seq(&a1, &[k], Some(k), d, 2);
    let h = w.seq(&a1, &[theft], Some(theft), hand_over(&a2), 3);
    let y = w.seq(&a2, &[h], None, checkpoint(), 4);
    let t = w.write(&a2, &[y], Some(y), take_over(&a2, Some(k)), 5, true, true, |_| true);
    let next = w.seq(&a2, &[t], Some(t), checkpoint(), 6);
    let fold = w.fold(w.all());
    assert_eq!((fold.sequencer, fold.spine.clone()), (Some(a2.device_id), vec![c, k, t, next]));
    assert!([theft, h, y].iter().all(|n| verdict(&fold, *n) == "X"));
    assert!(fold.state.removed_devices.contains(&a1.device_id) && !fold.state.removed_devices.contains(&a2.device_id));
}

/// A take-over belongs to `from`'s tenure in its own past. When the puppet hands the role back
/// to the stolen PC, the successor's take-over from the stolen PC cuts back from its second
/// tenure, so the puppet is removed too.
#[test]
fn f2_a_take_over_belongs_to_the_tenure_of_from_in_its_own_past() {
    let mut w = Mini::new();
    let (a1, puppet, a2, bm) = (w.dev(Authority), w.dev(Authority), w.dev(Authority), w.dev(BidManager));
    let c = w.create(&bm, &a1, (&bm, &bm));
    let k = w.seq(&a1, &[c], None, checkpoint(), 1);
    let theft = w.seq(&a1, &[k], Some(k), checkpoint(), 2);
    let h = w.seq(&a1, &[theft], Some(theft), hand_over(&puppet), 3);
    let d = w.doc(1);
    let p = w.seq(&puppet, &[h], None, d, 4);
    let back = w.seq(&puppet, &[p], Some(p), hand_over(&a1), 5);
    let d = w.doc(2);
    let z = w.seq(&a1, &[back], Some(h), d, 6);
    let t = w.write(&a2, &[z], None, take_over(&a1, Some(k)), 7, true, true, |_| true);
    let fold = w.fold(w.all());
    assert_eq!((fold.sequencer, fold.spine.clone()), (Some(a2.device_id), vec![c, k, t]));
    assert!([theft, h, p, back, z].iter().all(|n| verdict(&fold, *n) == "X"), "the puppet's document is gone too");
    assert!(fold.state.removed_devices.is_superset(&[a1.device_id, puppet.device_id].into()));
}

/// Each device a cut back removes keeps every batch up to `keep`, not only `keep`'s past: here a
/// take-over beat a hand-over and the next take-over rests on that hand-over, so a document in
/// the first take-over's batch is not in the past of `keep`.
#[test]
fn f2_a_cut_back_keeps_every_batch_up_to_keep() {
    let mut w = Mini::new();
    let (a1, a2, a3, a4, a5) =
        (w.dev(Authority), w.dev(Authority), w.dev(Authority), w.dev(Authority), w.dev(Authority));
    let bm = w.dev(BidManager);
    let c = w.create(&bm, &a1, (&bm, &bm));
    let d = w.doc(1);
    let d4 = w.ev(&a4, &[c], None, d, 1);
    let h = w.seq(&a1, &[c], None, hand_over(&a2), 2);
    let t2 = w.write(&a2, &[d4], None, take_over(&a1, None), 3, false, true, |_| true);
    let t3 = w.write(&a3, &[h], None, take_over(&a2, None), 4, false, true, |_| true);
    let h3 = w.seq(&a3, &[t3], Some(t3), hand_over(&a4), 5);
    let y = w.seq(&a4, &[h3], Some(d4), checkpoint(), 6);
    let t5 = w.write(&a5, &[y], None, take_over(&a4, Some(t3)), 7, true, true, |_| true);
    let fold = w.fold(w.all());
    assert_eq!((fold.sequencer, fold.spine.clone()), (Some(a5.device_id), vec![c, t2, t3, t5]));
    assert!(!w.closure([t3]).contains(&d4), "the document is not in `keep`'s past");
    assert_eq!((verdict(&fold, d4).as_str(), verdict(&fold, y).as_str()), ("A", "X"));
    assert!(fold.state.removed_devices.is_superset(&[a3.device_id, a4.device_id].into()));
}

/// A cut back removes every device that ever held the role after `keep`, including one an
/// earlier cut back removed whose tenure is no longer on the spine.
#[test]
fn f2_a_device_one_cut_back_removed_stays_removed_after_a_later_cut_back() {
    let mut w = Mini::new();
    let (a1, s1, puppet, s2, s3) =
        (w.dev(Authority), w.dev(Authority), w.dev(Authority), w.dev(Authority), w.dev(Authority));
    let m1 = w.dev(DepartmentLead);
    let c = w.create(&a1, &a1, (&m1, &m1));
    let k0 = w.seq(&a1, &[c], Some(c), checkpoint(), 1);
    let k1 = w.seq(&a1, &[k0], Some(k0), checkpoint(), 2);
    let t1 = w.write(&s1, &[k1], None, take_over(&a1, Some(k1)), 3, true, true, |_| true);
    let y1 = w.seq(&s1, &[t1], Some(t1), checkpoint(), 4);
    let h = w.seq(&s1, &[y1], Some(y1), hand_over(&puppet), 5);
    let z = w.seq(&puppet, &[h], None, checkpoint(), 6);
    let t2 = w.write(&s2, &[z], None, take_over(&puppet, Some(y1)), 7, true, true, |_| true);
    let middle = w.fold(w.all());
    assert_eq!(middle.spine, vec![c, k0, k1, t1, y1, t2]);
    let t3 = w.write(&s3, &[t2], None, take_over(&s2, Some(k0)), 8, true, true, |_| true);
    let fold = w.fold(w.all());
    assert_eq!((fold.sequencer, fold.spine.clone()), (Some(s3.device_id), vec![c, k0, t3]));
    assert_eq!(verdict(&fold, z), "X", "the puppet the second take-over removed stays removed");
    assert!(fold.state.removed_devices.is_superset(&[a1, s1, puppet, s2].map(|a| a.device_id).into()));
}

/// The successor's own event, concurrent with the thief's rotation that removes it, is removed
/// in its view; its take-over still names that event as `own_prev`, so once the take-over cuts
/// the rotation its history is one chain, not a fork.
#[test]
fn f3_a_removed_devices_take_over_names_its_own_last_event_and_does_not_fork_its_history() {
    let mut w = Mini::new();
    let (a1, a2, bm) = (w.dev(Authority), w.dev(Authority), w.dev(BidManager));
    let c = w.create(&bm, &a1, (&bm, &bm));
    let k = w.seq(&a1, &[c], None, checkpoint(), 1);
    let d = w.doc(1);
    let own = w.ev(&a2, &[k], None, d, 2);
    let r = w.seq(&a1, &[k], Some(k), rotate(2, &[&a2]), 3);
    let view: BTreeSet<EventId> = w.all().into_iter().collect();
    assert_eq!(verdict(&w.fold(view.iter().copied()), own), "X", "removed in the successor's view");
    let t = w.draft(&a2, &view, take_over(&a1, Some(k)), 4).unwrap();
    w.set_attested(t);
    assert_eq!(w.event(t).payload.own_prev, Some(own));
    let fold = w.fold(w.all());
    assert_eq!(
        (fold.sequencer, verdict(&fold, r).as_str(), verdict(&fold, own).as_str()),
        (Some(a2.device_id), "X", "A")
    );
    assert!(fold.reports.forked.is_empty());
}

/// Finding F2 and F3 at once: the thief rotates the successor out, then hands the sequencer to
/// a puppet. Cutting back to `keep` undoes the rotation as well.
#[test]
fn f2_f3_a_thief_that_rotates_the_successor_out_and_hands_over_to_a_puppet_loses_all_of_it() {
    let mut w = Mini::new();
    let (a1, puppet, a2, m1) = (w.dev(Authority), w.dev(Authority), w.dev(Authority), w.dev(DepartmentLead));
    let c = w.create(&a1, &a1, (&m1, &m1));
    let k = w.seq(&a1, &[c], Some(c), checkpoint(), 1);
    let r = w.seq(&a1, &[k], Some(k), rotate(2, &[&a2]), 2);
    let h = w.seq(&a1, &[r], Some(r), hand_over(&puppet), 3);
    let p = w.seq(&puppet, &[h], None, checkpoint(), 4);
    let view: BTreeSet<EventId> = w.all().into_iter().collect();
    assert!(w.fold(view.iter().copied()).state.removed_devices.contains(&a2.device_id));
    let t = w.draft(&a2, &view, take_over(&puppet, Some(k)), 5).unwrap();
    w.set_attested(t);
    let fold = w.fold(w.all());
    assert_eq!((fold.sequencer, fold.spine.clone()), (Some(a2.device_id), vec![c, k, t]));
    assert!([r, h, p].iter().all(|n| verdict(&fold, *n) == "X"));
    assert!(!fold.state.removed_devices.contains(&a2.device_id));
}

/// Finding F9 of the unit 2b review: the sequencer's PC is restored from a backup, and its last
/// event was lost everywhere. With the recovery key it re-anchors: a take-over from itself that
/// keeps the spine tip it holds. It stays the sequencer and writes on; the lost event, if a copy
/// turns up, is removed and changes nothing.
#[test]
fn f9_a_sequencer_re_anchors_with_a_take_over_from_itself_and_a_lost_event_changes_nothing() {
    let mut w = Mini::new();
    let (a1, bm, m1) = (w.dev(Authority), w.dev(BidManager), w.dev(DepartmentLead));
    let c = w.create(&bm, &a1, (&m1, &m1));
    let d = w.doc(1);
    let e = w.ev(&m1, &[c], None, d, 1);
    let k = w.seq(&a1, &[e], Some(c), checkpoint(), 2);
    let restored: BTreeSet<EventId> = w.all().into_iter().collect();
    let lost = w.seq(&a1, &[k], Some(k), EventBody::CriticalFlagSet(CriticalFlagSet { critical: false }), 3);
    let t = w.draft(&a1, &restored, take_over(&a1, Some(k)), 4).unwrap();
    w.set_attested(t);
    let mut view = restored.clone();
    view.insert(t);
    let next = w.draft(&a1, &view, checkpoint(), 5).unwrap();
    view.insert(next);
    let d = w.doc(2);
    let e2 = w.ev(&m1, &[next], Some(e), d, 6);
    view.insert(e2);
    let without = w.fold(view.iter().copied());
    assert_eq!((without.sequencer, without.spine.clone()), (Some(a1.device_id), vec![c, k, t, next]));
    assert!(without.state.removed_devices.is_empty(), "re-anchoring removes no device");
    let with_lost = w.fold(view.iter().copied().chain([lost]));
    assert_eq!(verdict(&with_lost, lost), "X");
    assert_eq!(with_lost.spine, without.spine);
    assert_eq!(with_lost.judged, without.judged, "the lost event changes nothing");
    assert!(with_lost.reports.anchor_forked.is_empty());
}

/// A sequencer restored twice from one backup re-anchors twice from one spine tip. As for any two
/// concurrent take-overs the smaller name wins, and neither cuts back across the other: a
/// take-over cuts back only across take-overs it saw. Found by the property run, where the two
/// cut each other back for ever.
#[test]
fn f9_two_re_anchors_from_one_spine_tip_the_smaller_name_wins_and_the_walk_ends() {
    let mut w = Mini::new();
    let (a1, bm) = (w.dev(Authority), w.dev(BidManager));
    let c = w.create(&bm, &a1, (&bm, &bm));
    let k = w.seq(&a1, &[c], None, checkpoint(), 1);
    let t1 = w.write(&a1, &[k], Some(k), take_over(&a1, Some(k)), 2, true, true, |_| true);
    let t2 = w.write(&a1, &[k], Some(k), take_over(&a1, Some(k)), 3, true, true, |_| true);
    let fold = w.fold(w.all());
    assert_eq!((fold.sequencer, fold.spine.clone()), (Some(a1.device_id), vec![c, k, t1.min(t2)]));
    assert_eq!(verdict(&fold, t1.max(t2)), "X");
}

/// A re-anchor rests on its own tenure: one whose past reaches the role by another path, without
/// the spine event that began the sequencer's tenure, is not valid. Otherwise a later take-over
/// that removes the sequencer would keep only the re-anchor's past and leave that earlier
/// spine event removed on the spine (found by the differential run).
#[test]
fn f9_a_re_anchor_without_its_tenures_start_in_its_past_is_not_valid() {
    let mut w = Mini::new();
    let (a1, a2, bm) = (w.dev(Authority), w.dev(Authority), w.dev(BidManager));
    let c = w.create(&bm, &a1, (&bm, &bm));
    let k = w.seq(&a1, &[c], None, checkpoint(), 1);
    let t = w.write(&a2, &[k], None, take_over(&a1, Some(k)), 2, true, true, |_| true);
    // In another past a2 reaches the role by a hand-over that `t` beat.
    let h = w.seq(&a1, &[k], Some(k), hand_over(&a2), 3);
    let y = w.ev(&a2, &[h], None, checkpoint(), 4);
    let r = w.write(&a2, &[y], Some(y), take_over(&a2, Some(y)), 5, true, true, |_| true);
    let fold = w.fold(w.all());
    assert_eq!((fold.sequencer, fold.spine.clone()), (Some(a2.device_id), vec![c, k, t]));
    assert_eq!(verdict(&fold, r), "R:NotSequencer");
    assert!(fold.spine.iter().all(|n| !fold.removed.contains(n)));
}

/// A take-over from itself that keeps an earlier tenure's spine event cuts back like any other:
/// the other sequencer is removed and the writer re-anchors.
#[test]
fn f9_a_take_over_from_itself_may_cut_back_across_another_tenure() {
    let mut w = Mini::new();
    let (a1, a2, m1) = (w.dev(Authority), w.dev(Authority), w.dev(DepartmentLead));
    let c = w.create(&a1, &a1, (&m1, &m1));
    let k = w.seq(&a1, &[c], Some(c), checkpoint(), 1);
    let h = w.seq(&a1, &[k], Some(k), hand_over(&a2), 2);
    let y = w.seq(&a2, &[h], None, checkpoint(), 3);
    let h2 = w.seq(&a2, &[y], Some(y), hand_over(&a1), 4);
    let z = w.seq(&a1, &[h2], Some(h), checkpoint(), 5);
    let t = w.write(&a1, &[z], Some(z), take_over(&a1, Some(k)), 6, true, true, |_| true);
    let next = w.seq(&a1, &[t], Some(t), checkpoint(), 7);
    let fold = w.fold(w.all());
    assert_eq!((fold.sequencer, fold.spine.clone()), (Some(a1.device_id), vec![c, k, t, next]));
    assert_eq!(fold.state.removed_devices, [a2.device_id].into());
    assert!([h, y, h2, z].iter().all(|n| verdict(&fold, *n) == "X"));
    assert_eq!(fold.reports.spine_cut.get(&t), Some(&[h, y, h2, z].into()), "never the take-over or what follows it");
}

#[test]
fn n8_a_stolen_non_sequencer_authority_pc_cannot_close_the_tender() {
    let mut w = Mini::new();
    let (a1, al, m1) = (w.dev(Authority), w.dev(Authority), w.dev(DepartmentLead));
    let c = w.create(&a1, &a1, (&m1, &m1));
    let o = w.ev(&al, &[c], None, outcome(), 3);
    let d = w.doc(1);
    let p = w.ev(&m1, &[o], None, d, 4);
    w.seq(&a1, &[o, p], Some(c), checkpoint(), 5);
    let ft = w.fold(w.all());
    assert_eq!(verdict(&ft, o), "R:NotSequencer");
    assert_eq!(verdict(&ft, p), "A");
}

#[test]
fn n9_the_spine_event_that_closes_a_batch_bounds_its_events_above() {
    let mut w = Mini::new();
    let (s_, m1) = (w.dev(Authority), w.dev(DepartmentLead));
    let c = w.create(&s_, &s_, (&m1, &m1));
    let k1 = w.seq(&s_, &[c], Some(c), checkpoint(), 90);
    let d = w.doc(1);
    let p = w.ev(&m1, &[k1], None, d, 99);
    w.seq(&s_, &[p], Some(k1), checkpoint(), 95);
    let ft = w.fold(w.all());
    assert_eq!(ft.verdict(p).map(|j| j.at), Some(Mini::at(95)), "admitted: the sequencer's clock decides");
    assert!(is_final(&ft, p));
}

#[test]
fn n10_an_offline_members_event_keeps_its_own_time_when_no_later_spine_event_is_in_its_past() {
    let mut w = Mini::new();
    let (s_, m1, m2) = (w.dev(Authority), w.dev(DepartmentLead), w.dev(DepartmentLead));
    let c = w.create(&s_, &s_, (&m1, &m1));
    let d = w.doc(1);
    let p = w.ev(&m1, &[c], None, d, 90);
    let d = w.doc(2);
    let e2 = w.ev(&m2, &[c], None, d, 105);
    let k1 = w.seq(&s_, &[e2], Some(c), checkpoint(), 110);
    w.seq(&s_, &[p], Some(k1), checkpoint(), 130);
    let ft = w.fold(w.all());
    assert_eq!(ft.verdict(p).map(|j| j.at), Some(Mini::at(90)));
    assert!(is_final(&ft, p));
}

#[test]
fn v1_an_unattested_take_over_naming_only_the_creation_changes_nothing() {
    let mut w = Mini::new();
    let (a1, at, an, m1) = (w.dev(Authority), w.dev(Authority), w.dev(Authority), w.dev(DepartmentLead));
    let c = w.create(&a1, &a1, (&m1, &m1));
    let d = w.doc(1);
    let p = w.ev(&m1, &[c], None, d, 10);
    let o = w.seq(&a1, &[p], Some(c), outcome(), 20);
    let d = w.doc(2);
    let p2 = w.ev(&m1, &[o], Some(p), d, 30);
    let k = w.seq(&a1, &[p2], Some(o), checkpoint(), 31);
    let s = set(&[c, p, o, p2, k]);
    let tt = w.write(&at, &[c], None, take_over(&a1, Some(c)), 40, true, false, |_| true);
    let ta = w.write(&an, &[tt, k], None, take_over(&at, Some(tt)), 41, true, true, |_| true);
    let (fs, ft) = (w.fold(s.clone()), w.fold(with(&s, &[tt, ta])));
    for e in [o, p2] {
        assert_eq!(verdict(&fs, e), verdict(&ft, e));
    }
    assert_eq!(verdict(&ft, p2), "R:WrongTenderState", "the close stands");
    assert_eq!(ft.sequencer, Some(a1.device_id));
}

#[test]
fn v2_an_accomplice_cannot_take_the_role_back_without_the_recovery_key() {
    let mut w = Mini::new();
    let (a1, a2, ac, m1) = (w.dev(Authority), w.dev(Authority), w.dev(Authority), w.dev(DepartmentLead));
    let c = w.create(&a1, &a1, (&m1, &m1));
    let d = w.doc(1);
    let m = w.ev(&m1, &[c], None, d, 1);
    let h = w.seq(&a1, &[m], Some(c), hand_over(&ac), 2);
    let t2 = w.write(&a2, &[m], None, take_over(&a1, Some(c)), 3, true, true, |_| true);
    let k2 = w.seq(&a2, &[t2], Some(t2), checkpoint(), 4);
    let ts = w.write(&ac, &[t2], None, take_over(&a2, Some(t2)), 5, true, false, |_| true);
    let ft = w.fold(w.all());
    assert_eq!(ft.sequencer, Some(a2.device_id));
    assert_eq!(verdict(&ft, ts), "R:NotSequencer");
    assert_eq!(verdict(&ft, k2), "A");
    assert!(ft.reports.succession_conflict.contains_key(&h));
}

#[test]
fn v3_a_take_over_that_cuts_a_spine_event_it_never_saw_is_reported() {
    let mut w = Mini::new();
    let (a1, a2, m1, m2) = (w.dev(Authority), w.dev(Authority), w.dev(DepartmentLead), w.dev(DepartmentLead));
    let c = w.create(&a1, &a1, (&m1, &m2));
    let d = w.doc(1);
    let e1 = w.ev(&m1, &[c], None, d, 1);
    let d = w.doc(1);
    let e2 = w.write(&m2, &[c], None, d, 1, false, false, |n| n < e1);
    let k1 = w.seq(&a1, &[e1], Some(c), checkpoint(), 2);
    let s = set(&[c, e1, k1, e2]);
    let t = w.write(&a2, &[e2], None, take_over(&a1, Some(c)), 3, true, true, |_| true);
    let (fs, ft) = (w.fold(s.clone()), w.fold(with(&s, &[t])));
    assert_eq!((verdict(&fs, e1).as_str(), is_final(&fs, e1)), ("A", true));
    assert_eq!(verdict(&ft, e1), "R:DuplicateDocument", "admitted: a take-over can change Final verdicts");
    assert_eq!(ft.reports.spine_cut.get(&t), Some(&[k1].into()), "and it is flagged");
}

#[test]
fn v4_a_confirmation_from_a_device_removed_in_its_own_past_never_counts_so_the_shred_stays_monotone() {
    let mut w = Mini::new();
    let (a1, a2, a3) = (w.dev(Authority), w.dev(Authority), w.dev(Authority));
    let (m1, m2) = (w.dev(DepartmentLead), w.dev(DepartmentLead));
    let c = w.create(&a1, &a1, (&m1, &m2));
    let o = w.seq(&a1, &[c], Some(c), outcome(), 0);
    let r = w.seq(&a1, &[o], Some(o), rotate(2, &[&m1]), 1);
    let q = w.seq(&a1, &[r], Some(r), shred(ShredReason::RetentionReached), 60);
    let k = w.ev(&m1, &[q], None, confirm(q), 60);
    let tb = w.write(&a2, &[o], None, take_over(&a1, Some(o)), 61, true, true, |_| true);
    let s = set(&[c, o, r, q, k, tb]);
    let ta = w.write(&a3, &[q], None, take_over(&a1, Some(q)), 62, true, true, |_| true);
    assert_eq!(w.fold(s.clone()).shredded, None);
    assert_eq!(w.fold(with(&s, &[ta])).shredded, None);
}

#[test]
fn v5_an_honest_sequencer_closes_a_batch_whatever_the_other_pcs_clocks_say() {
    let mut w = Mini::new();
    let s_ = w.dev(Authority);
    let ms: Vec<_> = (0..4).map(|_| w.dev(DepartmentLead)).collect();
    let c = w.create(&s_, &s_, (&ms[0], &ms[1]));
    let mut heads = Vec::new();
    for (n, m) in (10u8..).zip(&ms) {
        let d = w.doc(n);
        heads.push(w.ev(m, &[c], None, d, 10));
    }
    let k = w.seq(&s_, &heads, Some(c), checkpoint(), 70);
    let ft = w.fold(w.all());
    assert_eq!((verdict(&ft, k).as_str(), is_final(&ft, k)), ("A", true), "no write guard reads other clocks");
}

// ---- The independent review's proving tests, on the new statement shape.

fn flag(critical: bool) -> EventBody {
    EventBody::CriticalFlagSet(CriticalFlagSet { critical })
}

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

fn reversed(w: &World) -> Fold {
    Fold::of(w.events.iter().rev())
}

/// F1. Two key holders add the same file offline, so one copy is refused on every PC. That
/// lead works on. Then the lead's PC is replaced and rotated out. Its work stays, the rotation
/// applies, nothing waits and the Authority can still write.
#[test]
fn f1_rotating_out_a_pc_that_once_had_an_event_refused_keeps_everything_it_wrote() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let first = document(&mut w, 200);
    let first = w.draft(w.bid_manager, first).unwrap();
    let second = document(&mut w, 200);
    let second = w.draft(w.hse_lead, second).unwrap();
    w.events.extend([first, second]);
    let refused: Vec<_> = w.fold().rejected().map(|r| r.reason).collect();
    assert_eq!(refused, [DomainError::DuplicateDocument], "an ordinary conflict between two offline PCs");

    let v1 = w.publish(w.hse_lead, w.hse_section);
    let v2 = w.publish(w.hse_lead, w.hse_section);
    let flagged = w.write(w.authority, flag(true));
    let old_pc = w.replace_device(w.hse_lead, id(198));
    let rotated = w.write(w.authority, EventBody::KeyEpochRotated(World::rotation(2, [old_pc.device_id])));
    let after = w.fold();
    assert_eq!(reversed(&w), after, "every PC agrees on the result");
    let versions: Vec<_> = after.state.sections[&w.hse_section].versions.iter().map(|v| v.version_id).collect();
    assert_eq!(versions, [v1, v2], "what the PC wrote before its removal stays applied");
    assert!(after.applied().any(|e| e == flagged) && after.applied().any(|e| e == rotated));
    assert_eq!(after.state.tender.as_ref().unwrap().key_epoch, 2);
    assert!(after.waiting.is_empty(), "nothing waits for ever");
    for _ in 0..3 {
        let next = w.write(w.authority, flag(false));
        assert!(w.fold().applied().any(|e| e == next), "the Authority's PC can still write");
    }
    let again = w.write(w.authority, EventBody::KeyEpochRotated(World::rotation(3, [old_pc.device_id])));
    let twice = w.fold();
    assert!(twice.applied().any(|e| e == again));
    let versions: Vec<_> = twice.state.sections[&w.hse_section].versions.iter().map(|v| v.version_id).collect();
    assert_eq!(versions, [v1, v2], "a second rotation removes nothing more");
}

/// F2. One insider signs two statements after the same previous own event, `x` and `a`, and
/// `b` after `a`. One PC sees `x` alone and builds on it; the others see all three. Once
/// everything is held, no honest event waits, nothing applied is undone and the Authority
/// writes on. The insider is reported forked.
#[test]
fn f2_a_fork_of_one_pcs_history_leaves_no_honest_event_waiting_and_never_silences_the_authority() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let insider = w.actor(w.finance_lead);
    let heads: Vec<EventId> = w.fold().heads.into_iter().collect();
    let body = document(&mut w, 201);
    let x = w.forge(insider, None, heads.clone(), body);
    let a = w.forge(insider, None, heads.clone(), flag(true));
    let body = document(&mut w, 202);
    let b = w.forge(insider, Some(a.meta.event_id), heads, body);
    w.now = ts("2027-01-10T10:00:00Z");

    let mut hse_pc = w.clone();
    hse_pc.events.push(x.clone());
    hse_pc.publish(hse_pc.hse_lead, hse_pc.hse_section);
    let c = hse_pc.events.last().unwrap().clone();
    assert!(c.payload.after.contains(&x.meta.event_id));

    w.events.extend([x, a, b]);
    let flagged = w.write(w.authority, flag(true));
    let body = document(&mut w, 203);
    let annex = w.write(w.bid_manager, body);
    w.events.push(c);
    let merged = w.fold();
    assert_eq!(reversed(&w), merged, "every PC agrees on the result");
    assert!(merged.applied().any(|e| e == flagged) && merged.applied().any(|e| e == annex));
    assert!(merged.waiting.is_empty(), "no honest event waits for ever");
    assert!(merged.reports.forked.contains_key(&insider.device_id));
    for _ in 0..3 {
        let next = w.write(w.authority, flag(true));
        assert!(w.fold().applied().any(|e| e == next), "the Authority's PC can still write");
    }
}

/// F2 with a second PC on the insider's key, or a parent link to its late fork: a week of
/// honest work stays applied.
#[test]
fn f2_a_late_fork_named_by_the_insiders_other_pc_or_its_own_next_event_withdraws_nothing() {
    for second_pc in [true, false] {
        let (mut w, _) = World::open_tender(|_| vec![]);
        let old_pc = w.replace_device(w.finance_lead, id(197));
        let insider = w.actor(w.finance_lead);
        let heads: Vec<EventId> = w.fold().heads.into_iter().collect();
        let a = w.forge(insider, None, heads.clone(), flag(true));
        let body = document(&mut w, 202);
        let b = w.forge(insider, Some(a.meta.event_id), heads.clone(), body);
        w.events.extend([a, b]);
        w.now = ts("2027-01-10T10:00:00Z");
        let mut honest = vec![w.write(w.authority, flag(true))];
        let body = document(&mut w, 203);
        honest.push(w.write(w.bid_manager, body));
        w.publish(w.hse_lead, w.hse_section);
        honest.push(w.events.last().unwrap().meta.event_id);
        let before = w.fold();
        assert!(honest.iter().all(|e| before.applied().any(|a| a == *e)) && before.waiting.is_empty());

        w.now = ts("2027-01-17T10:00:00Z");
        let body = document(&mut w, 201);
        let x = w.forge(insider, None, heads, body);
        let x_id = x.meta.event_id;
        let link = if second_pc {
            w.forge(old_pc, None, [x_id], flag(true))
        } else {
            let mut after: Vec<EventId> = w.fold().heads.into_iter().collect();
            after.push(x_id);
            let body = document(&mut w, 204);
            w.forge(insider, Some(x_id), after, body)
        };
        w.events.extend([x, link]);
        w.now = ts("2027-01-17T11:00:00Z");
        w.publish(w.hse_lead, w.hse_section);
        let after = w.fold();
        assert_eq!(reversed(&w), after);
        let lost: Vec<_> = honest.iter().filter(|e| !after.applied().any(|a| a == **e)).collect();
        assert!(lost.is_empty(), "second_pc={second_pc}: {} honest events no longer applied", lost.len());
    }
}

/// F7, the parent-link half. The creator signs a second statement after the same previous own
/// event as one the team built on, then names it from its next event, which the Authority
/// names in turn. The event the team built on keeps its place: no rule hands it to the copy.
#[test]
fn f7_a_copy_an_honest_pc_was_made_to_build_on_never_takes_the_originals_place() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let creator = w.actor(w.bid_manager);
    let target = w.events.iter().rev().find(|e| e.meta.device_id == creator.device_id).unwrap().clone();
    let honest = w.fold();
    let body = document(&mut w, 211);
    let copy = w.forge(creator, target.payload.own_prev, target.payload.after.clone(), body);
    let copy_id = copy.meta.event_id;
    w.events.push(copy);
    let mut after: Vec<EventId> = w.fold().heads.into_iter().collect();
    after.push(copy_id);
    let body = document(&mut w, 210);
    let link = w.forge(creator, Some(copy_id), after, body);
    w.events.push(link);
    w.now = ts("2027-01-10T10:00:00Z");
    w.write(w.authority, flag(true));
    let fold = w.fold();
    assert_eq!(reversed(&w), fold);
    assert!(fold.applied().any(|e| e == target.meta.event_id), "the event the team built on keeps its place");
    assert_eq!(fold.state.requirements, honest.state.requirements, "and what it extracted stands");
    assert!(fold.reports.forked.contains_key(&creator.device_id));
}

/// The tail puts first the event more other devices rely on. An insider's own later events
/// are not reliance, so naming its own copy from its next event does not move that copy ahead
/// of a team member's event another PC relied on.
#[test]
fn an_insiders_own_later_events_are_not_reliance_in_the_tail() {
    let mut w = Mini::new();
    let s_ = w.dev(Authority);
    let (m1, x, m2) = (w.dev(DepartmentLead), w.dev(DepartmentLead), w.dev(DepartmentLead));
    let c = w.create(&s_, &s_, (&m1, &m2));
    let d = w.doc(1);
    let m = w.ev(&m1, &[c], None, d, 1);
    let d = w.doc(1);
    let xe = w.ev(&x, &[c], None, d, 1);
    let d = w.doc(2);
    w.ev(&m2, &[m], None, d, 2);
    let d = w.doc(3);
    w.ev(&x, &[xe], Some(xe), d, 2);
    let fold = w.fold(w.all());
    assert_eq!(verdict(&fold, m), "A", "relied on by another PC");
    assert_eq!(verdict(&fold, xe), "R:DuplicateDocument");
}

/// The same for a removed device: what it writes outside its rotation's past is removed, and
/// a removed event relies on nothing.
#[test]
fn a_removed_devices_later_events_are_not_reliance_in_the_tail() {
    let mut w = Mini::new();
    let s_ = w.dev(Authority);
    let (m1, r, m2) = (w.dev(DepartmentLead), w.dev(DepartmentLead), w.dev(DepartmentLead));
    let c = w.create(&s_, &s_, (&m1, &m2));
    let rot = w.seq(&s_, &[c], Some(c), rotate(2, &[&r]), 1);
    let d = w.doc(1);
    let xe = w.ev(&m2, &[rot], None, d, 2);
    let d = w.doc(1);
    let m = w.write(&m1, &[rot], None, d, 2, false, false, |n| n < xe);
    let d = w.doc(2);
    w.ev(&m1, &[m], Some(m), d, 3);
    let d = w.doc(3);
    let late = w.ev(&r, &[xe], None, d, 3);
    let d = w.doc(4);
    w.ev(&r, &[xe], Some(late), d, 4);
    let fold = w.fold(w.all());
    assert_eq!(verdict(&fold, late), "X");
    assert_eq!(verdict(&fold, m), "A", "no reliance either way, so the smaller name; the removed PC's counts nothing");
    assert_eq!(verdict(&fold, xe), "R:DuplicateDocument");
}

/// A spine event's `order` counts only when it lists exactly its batch in an order that keeps
/// every link. Then it decides the apply order; otherwise the fallback applies and the event is
/// reported.
#[test]
fn an_order_list_counts_only_as_exactly_the_batch_in_link_order() {
    let mut w = Mini::new();
    let (s_, m1, m2) = (w.dev(Authority), w.dev(DepartmentLead), w.dev(DepartmentLead));
    let c = w.create(&s_, &s_, (&m1, &m2));
    let d = w.doc(1);
    let e1 = w.ev(&m1, &[c], None, d, 1);
    let d = w.doc(2);
    let e2 = w.ev(&m1, &[e1], Some(e1), d, 2);
    let d = w.doc(1);
    let b = w.ev(&m2, &[c], None, d, 2);
    let batch = [e1, e2, b];
    let place = |fold: &Fold, n: EventId| fold.judged.iter().position(|j| j.event_id == n).unwrap();
    let cases: [(&str, Vec<EventId>, bool); 4] = [
        ("b first, a valid list", vec![b, e1, e2], true),
        ("e2 before the e1 it names", vec![b, e2, e1], false),
        ("e2 left out", vec![b, e1], false),
        ("an event of no batch named", vec![b, e1, e2, c], false),
    ];
    for (case, order, valid) in cases {
        let mut v = w.clone();
        let k = v.seq_with(&s_, &batch, Some(c), checkpoint(), 3, order.clone());
        let fold = v.fold(v.all());
        assert_eq!(fold.reports.order_invalid.contains(&k), !valid, "{case}");
        assert!(batch.iter().all(|n| is_final(&fold, *n)), "{case}: every member is applied in the batch");
        assert!(place(&fold, e1) < place(&fold, e2), "{case}: links hold either way");
        if valid {
            assert_eq!(verdict(&fold, b), "A", "{case}: the listed order decides which copy stands");
            assert_eq!(verdict(&fold, e1), "R:DuplicateDocument", "{case}");
        }
    }
}

/// A take-over counts only where `from` is the sequencer in the take-over's own past. One
/// written from a device that became the sequencer by a hand-over the writer never saw does
/// not take over.
#[test]
fn a_take_over_from_a_device_that_is_not_the_sequencer_in_its_own_past_does_not_count() {
    let mut w = Mini::new();
    let (a1, a2, a3, m1) = (w.dev(Authority), w.dev(Authority), w.dev(Authority), w.dev(DepartmentLead));
    let c = w.create(&a1, &a1, (&m1, &m1));
    let d = w.doc(1);
    let e = w.ev(&m1, &[c], None, d, 1);
    let h = w.seq(&a1, &[e], Some(c), hand_over(&a2), 2);
    let k2 = w.seq(&a2, &[h], None, checkpoint(), 3);
    let t = w.write(&a3, &[e], None, take_over(&a2, None), 4, true, true, |_| true);
    let fold = w.fold(w.all());
    assert_eq!(fold.sequencer, Some(a2.device_id));
    assert_eq!(verdict(&fold, t), "R:NotSequencer");
    assert_eq!(verdict(&fold, k2), "A");
}

/// `keep` must be an event of `from` or a spine event in the take-over's own past; any other
/// makes the take-over invalid.
#[test]
fn a_take_over_whose_keep_is_not_an_event_of_from_in_its_past_is_not_valid() {
    let mut w = Mini::new();
    let (a1, a2, m1) = (w.dev(Authority), w.dev(Authority), w.dev(DepartmentLead));
    let c = w.create(&a1, &a1, (&m1, &m1));
    let d = w.doc(1);
    let e = w.ev(&m1, &[c], None, d, 1);
    let k = w.seq(&a1, &[e], Some(c), checkpoint(), 2);
    for keep in [k, e] {
        let mut v = w.clone();
        let t = v.write(&a2, &[e], None, take_over(&a1, Some(keep)), 3, true, true, |_| true);
        let fold = v.fold(v.all());
        assert_eq!(fold.sequencer, Some(a1.device_id), "keep {keep} is not of `from` in the take-over's past");
        assert_eq!(verdict(&fold, t), "R:NotSequencer");
    }
}

/// A take-over that keeps nothing of `from` still keeps the creation event, which roots every
/// spine whoever wrote it.
#[test]
fn a_take_over_that_keeps_nothing_of_the_creator_keeps_the_creation() {
    let mut w = Mini::new();
    let (a1, a2, m1) = (w.dev(Authority), w.dev(Authority), w.dev(DepartmentLead));
    let c = w.create(&a1, &a1, (&m1, &m1));
    let k = w.seq(&a1, &[c], Some(c), checkpoint(), 1);
    let t = w.write(&a2, &[c], None, take_over(&a1, None), 2, true, true, |_| true);
    let fold = w.fold(w.all());
    assert_eq!(fold.sequencer, Some(a2.device_id));
    assert_eq!((verdict(&fold, c).as_str(), verdict(&fold, k).as_str(), verdict(&fold, t).as_str()), ("A", "X", "A"));
    assert!(fold.state.tender.is_some());
}

/// A confirmation counts only for a request in its own past.
#[test]
fn a_confirmation_that_never_held_the_request_does_not_count() {
    let mut w = Mini::new();
    let (s_, m1) = (w.dev(Authority), w.dev(DepartmentLead));
    let c = w.create(&m1, &s_, (&m1, &m1));
    let o = w.seq(&s_, &[c], None, outcome(), 1);
    let q = w.seq(&s_, &[o], Some(o), shred(ShredReason::RetentionReached), 1 + i64::from(RETENTION));
    let blind = w.ev(&m1, &[o], Some(c), confirm(q), 2 + i64::from(RETENTION));
    assert_eq!(w.fold(w.all()).shredded, None, "the confirmation names a request it never held");
    w.ev(&m1, &[q], Some(blind), confirm(q), 3 + i64::from(RETENTION));
    assert!(w.fold(w.all()).shredded.is_some());
}

/// A sequencer whose own history forked (a restore, say) drafts after the spine tip, not after
/// its newest own event on the branch the spine left, so its next act still counts.
#[test]
fn a_forked_sequencer_drafts_after_the_spine_tip() {
    let mut w = Mini::new();
    let (s_, m1) = (w.dev(Authority), w.dev(DepartmentLead));
    let c = w.create(&s_, &s_, (&m1, &m1));
    let k1 = w.seq(&s_, &[c], Some(c), checkpoint(), 1);
    let k2 = w.seq(&s_, &[k1], Some(k1), checkpoint(), 2);
    let d = w.doc(1);
    w.ev(&m1, &[k2], None, d, 3);
    let f = w.seq(&s_, &[k1], Some(k1), checkpoint(), 9);
    let before = w.fold(w.all());
    assert!(before.spine.contains(&k2) && !before.spine.contains(&f), "the branch another PC holds");
    let next = w.draft(&s_, &w.all().into_iter().collect(), checkpoint(), 10).unwrap();
    let after = w.fold(w.all());
    assert_eq!(w.event(next).payload.own_prev, Some(k2));
    assert_eq!(after.spine.last(), Some(&next), "its next act is on the spine");
    assert_eq!(verdict(&after, next), "A");
}

/// A removed device's later events are not heads, so honest drafts never name them.
#[test]
fn a_removed_event_is_never_a_head_for_an_honest_draft() {
    let mut w = Mini::new();
    let (s_, m1, r) = (w.dev(Authority), w.dev(DepartmentLead), w.dev(DepartmentLead));
    let c = w.create(&s_, &s_, (&m1, &m1));
    let rot = w.seq(&s_, &[c], Some(c), rotate(2, &[&r]), 1);
    let d = w.doc(1);
    let late = w.ev(&r, &[rot], None, d, 2);
    let fold = w.fold(w.all());
    assert_eq!(verdict(&fold, late), "X");
    assert!(!fold.heads.contains(&late));
    let d = w.doc(2);
    let next = w.draft(&m1, &w.all().into_iter().collect(), d, 3).unwrap();
    assert!(!w.event(next).payload.after.contains(&late));
}

/// Finding 4 of the second review: three recovery ceremonies, honest drafts only. A1 hands
/// over to A3 while A2 takes over from A1; A4 takes over from A3 (it saw the hand-over) and
/// closes; A3, which saw all of that, takes over from A2. A change of sequencer already in
/// the past of the change that began the current tenure lost there and never counts again,
/// so the last change, which saw the others, wins and every event is judged once.
#[test]
fn a_change_of_sequencer_in_the_past_of_the_last_change_never_counts_again() {
    let mut w = Mini::new();
    let (a1, a2, a3, a4) = (w.dev(Authority), w.dev(Authority), w.dev(Authority), w.dev(Authority));
    let (bm, lead) = (w.dev(BidManager), w.dev(DepartmentLead));
    let c = w.create(&bm, &a1, (&lead, &lead));
    let h = w.draft(&a1, &[c].into(), hand_over(&a3), 1).unwrap();
    let t1 = w.draft(&a2, &[c].into(), take_over(&a1, None), 2).unwrap();
    w.set_attested(t1);
    let t2 = w.draft(&a4, &[c, h].into(), take_over(&a3, None), 3).unwrap();
    w.set_attested(t2);
    let o = w.draft(&a4, &[c, h, t2].into(), outcome(), 4).unwrap();
    let t3 = w.draft(&a3, &[c, h, t1, t2, o].into(), take_over(&a2, Some(t1)), 5).unwrap();
    w.set_attested(t3);
    let fold = w.fold(w.all());
    let mut seen = std::collections::BTreeSet::new();
    let twice: Vec<EventId> = fold.judged.iter().map(|j| j.event_id).filter(|n| !seen.insert(*n)).collect();
    assert_eq!(twice, Vec::<EventId>::new(), "every event is judged once");
    assert_eq!(fold.spine, vec![c, t1, t3]);
    assert_eq!(fold.sequencer, Some(a3.device_id), "the change that saw the others wins");
    assert_eq!(verdict(&fold, o), "R:NotSequencer", "A4 was never the sequencer in A3's batch");
    assert!(fold.reports.succession_conflict.is_empty(), "A3 saw A4's take-over: it is no conflict");
    assert_eq!(verdict(&fold, t2), "R:NotSequencer", "and the loser is reported as refused");
}

/// Finding 5 of the second review (its seed 1742, by hand): the thief holding the sequencer
/// forks its chain, and in the successor's own past the branch without the rotation that
/// removes the successor's device wins. The successor's take-over keeps that rotation, so
/// walking what it keeps removes its own writer: it does not count, and no removed device is
/// ever the sequencer.
#[test]
fn a_take_over_whose_kept_chain_removes_its_writer_does_not_count() {
    let mut w = Mini::new();
    let (thief, a1) = (w.dev(Authority), w.dev(Authority));
    let m: Vec<Actor> = (0..5).map(|_| w.dev(DepartmentLead)).collect();
    let c = w.create(&m[0], &thief, (&m[0], &m[1]));
    let b1 = w.ev(&thief, &[c], None, checkpoint(), 1);
    let ra = w.ev(&thief, &[b1], Some(b1), rotate(2, &[&a1]), 2);
    let rb = w.ev(&thief, &[b1], Some(b1), checkpoint(), 2);
    let d = w.doc(1);
    let h0 = w.ev(&m[0], &[rb], None, d, 3);
    let d = w.doc(2);
    let h1 = w.ev(&m[1], &[rb], None, d, 3);
    let t = w.write(&a1, &[h0, h1, ra], None, take_over(&thief, Some(ra)), 4, false, true, |_| true);
    let before = w.fold(w.closure([t]).into_iter().filter(|n| *n != t));
    assert!(before.spine.contains(&rb), "in the take-over's own past the other branch wins");
    assert!(!before.state.removed_devices.contains(&a1.device_id), "so its writer is not removed there");
    for (k, by) in m[2..].iter().enumerate() {
        let d = w.doc(3 + u8::try_from(k).unwrap());
        w.ev(by, &[ra], None, d, 5);
    }
    let fold = w.fold(w.all());
    assert!(fold.spine.contains(&ra), "the branch with the rotation wins the whole set");
    assert!(fold.state.removed_devices.contains(&a1.device_id));
    assert_eq!(fold.sequencer, Some(thief.device_id), "the take-over does not count");
    assert!(fold.sequencer.is_some_and(|s| !fold.state.removed_devices.contains(&s)));
    assert!(fold.judged.iter().all(|j| !fold.removed.contains(&j.event_id)), "no removed event is judged");
}

/// Finding 10 of the second review: a thief holding the sequencer puts a refused take-over
/// body on its own chain. The tenure began at the last accepted change, not at that body, so
/// the successor's honest `order` is its batch.
#[test]
fn a_refused_take_over_body_on_the_thiefs_chain_does_not_start_its_tenure() {
    let mut w = Mini::new();
    let (a1, a2, bm, lead) = (w.dev(Authority), w.dev(Authority), w.dev(BidManager), w.dev(DepartmentLead));
    let c = w.create(&bm, &a1, (&lead, &lead));
    let e1 = w.draft(&a1, &[c].into(), checkpoint(), 1).unwrap();
    let d = w.doc(1);
    let m = w.draft(&lead, &[c, e1].into(), d, 2).unwrap();
    let decoy = w.draft(&a1, &[c, e1, m].into(), take_over(&a1, None), 3).unwrap();
    let e3 = w.draft(&a1, &[c, e1, m, decoy].into(), checkpoint(), 4).unwrap();
    let t = w.draft(&a2, &w.all().into_iter().collect(), take_over(&a1, Some(e1)), 5).unwrap();
    w.set_attested(t);
    let fold = w.fold(w.all());
    assert_eq!(fold.sequencer, Some(a2.device_id));
    assert_eq!((verdict(&fold, decoy).as_str(), verdict(&fold, e3).as_str()), ("X", "X"));
    assert!(!fold.reports.order_invalid.contains(&t), "the successor's honest order stands");
}

/// Finding 1 of the second review: before each of 8 honest sequencer drafts an insider writes
/// 64 refused checkpoints whose names sort below the lead's newest event. An honest draft
/// names each device's newest tip before any other head, so the lead's work is in every next
/// batch.
#[test]
fn one_insiders_flood_of_heads_never_keeps_another_pcs_work_out_of_the_next_batch() {
    let mut w = Mini::new();
    let (a1, bm, lead, x) = (w.dev(Authority), w.dev(BidManager), w.dev(DepartmentLead), w.dev(DepartmentLead));
    let c = w.create(&bm, &a1, (&lead, &lead));
    let mut leads = Vec::new();
    for round in 1..=8_i64 {
        let d = w.doc(u8::try_from(round).unwrap());
        let target = w.draft(&lead, &w.all().into_iter().collect(), d, round * 10).unwrap();
        leads.push(target);
        for _ in 0..64 {
            w.write(&x, &[c], None, checkpoint(), round * 10 + 1, false, false, |n| n < target);
        }
        let k = w.draft(&a1, &w.all().into_iter().collect(), checkpoint(), round * 10 + 2).unwrap();
        assert!(w.closure([k]).contains(&target), "round {round}: the sequencer's next batch holds the lead's event");
    }
    let fold = w.fold(w.all());
    assert!(leads.iter().all(|n| is_final(&fold, *n)), "every lead's event is Final");
}

/// Finding 2 of the second review: one PC writes a long chain offline and the sequencer closes
/// it in one batch. One chain is not contested, and with a fork beside it in that batch the
/// fork is; telling them apart takes constant time per event, so the fold stays near linear.
/// The bound is generous for a debug build.
#[test]
fn a_long_chain_closed_in_one_batch_folds_in_near_linear_time_and_is_contested_only_beside_a_fork() {
    let world = |forked: bool| {
        let mut w = Mini::new();
        let (s_, m1, m2) = (w.dev(Authority), w.dev(DepartmentLead), w.dev(DepartmentLead));
        let c = w.create(&s_, &s_, (&m1, &m2));
        let mut own = None;
        let mut last = c;
        for k in 0..2_000 {
            last = w.ev(&m1, &[c], own, checkpoint(), 1 + k / 500);
            own = Some(last);
        }
        let d = w.doc(1);
        let fork = w.ev(&m1, &[c], None, d, 2);
        let d = w.doc(2);
        let relier = w.ev(&m2, &[if forked { fork } else { last }], None, d, 3);
        w.seq(&s_, &[last, relier], Some(c), checkpoint(), 4);
        if !forked {
            w.events.remove(&fork);
        }
        (w, m1.device_id)
    };
    let (w, m1) = world(false);
    assert_eq!(w.fold(w.all()).reports.contested.get(&m1), None, "one chain is not contested");
    let (w, m1) = world(true);
    let started = std::time::Instant::now();
    let fold = w.fold(w.all());
    let seconds = started.elapsed().as_secs_f64();
    assert_eq!(fold.reports.contested.get(&m1).map(std::collections::BTreeSet::len), Some(2_001), "the fork is");
    assert!(seconds < 5.0, "a 2,000-event chain in one batch folded in {seconds:.1} s");
}

/// Finding 2 of the second review, reliance: two forked statements the sequencer's PC wrote
/// off the spine, one relied on by another PC only through the sequencer's next own event.
/// Both are relied on in the batch, so both are contested.
#[test]
fn the_sequencers_own_forked_statements_relied_on_through_its_own_events_are_contested() {
    let mut w = Mini::new();
    let (s_, m1, m2) = (w.dev(Authority), w.dev(DepartmentLead), w.dev(DepartmentLead));
    let c = w.create(&s_, &s_, (&m1, &m2));
    let off_spine = Actor { role: DepartmentLead, ..s_ };
    let d = w.doc(1);
    let a = w.ev(&off_spine, &[c], Some(c), d, 1);
    let d = w.doc(2);
    let b = w.ev(&off_spine, &[c], Some(c), d, 1);
    let d = w.doc(3);
    let g = w.ev(&off_spine, &[a], Some(a), d, 2);
    let d = w.doc(4);
    let r1 = w.ev(&m1, &[g], None, d, 3);
    let d = w.doc(5);
    let r2 = w.ev(&m2, &[b], None, d, 3);
    w.seq(&s_, &[r1, r2], Some(c), checkpoint(), 4);
    let fold = w.fold(w.all());
    assert_eq!(fold.reports.contested.get(&s_.device_id), Some(&[a, b, g].into()));
}

/// Finding 7 of the second review: the fold keeps the past of an event a take-over keeps,
/// whatever office its writer used, so what that event has in its past stays.
#[test]
fn a_take_over_keeps_the_past_of_what_it_keeps_whatever_office_wrote_it() {
    let mut w = Mini::new();
    let (a1, a2, m) = (w.dev(Authority), w.dev(Authority), w.dev(DepartmentLead));
    let c = w.create(&m, &a1, (&m, &m));
    let e1 = w.seq(&a1, &[c], None, checkpoint(), 1);
    let d = w.doc(1);
    let k = w.ev(&Actor { role: DepartmentLead, ..a1 }, &[e1], Some(e1), d, 2);
    let t = w.write(&a2, &[k], None, take_over(&a1, Some(k)), 3, false, true, |_| true);
    let fold = w.fold(w.all());
    assert_eq!(fold.sequencer, Some(a2.device_id));
    assert_eq!(fold.spine, vec![c, e1, t]);
    assert_eq!(verdict(&fold, e1), "A", "the spine event in what `keep` has in its past stays");
}

/// Finding 7 of the second review: a device holds a branch of a spine fork when its event has
/// that branch, and no other, in its past, however many links lead there.
#[test]
fn a_device_holds_a_branch_it_reaches_by_two_links() {
    let mut w = Mini::new();
    let s_ = w.dev(Authority);
    let m: Vec<Actor> = (0..3).map(|_| w.dev(DepartmentLead)).collect();
    let c = w.create(&s_, &s_, (&m[0], &m[1]));
    let b1 = w.ev(&s_, &[c], Some(c), checkpoint(), 1);
    let b2 = w.write(&s_, &[c], Some(c), checkpoint(), 1, false, false, |n| n < b1);
    let d = w.doc(1);
    let y = w.ev(&m[0], &[b1], None, d, 2);
    let d = w.doc(2);
    w.ev(&m[1], &[b1, y], None, d, 3);
    let d = w.doc(3);
    w.ev(&m[2], &[b2], None, d, 2);
    let fold = w.fold(w.all());
    assert_eq!(fold.reports.anchor_forked.get(&c), Some(&[b1, b2].into()));
    assert!(fold.spine.contains(&b1), "two devices hold it and one holds the other, whose name is smaller");
}

/// Found by the deep property run: A1 hands over to A2 while A2 takes over from A1, and A2
/// writes on; A3 then takes over from A2 having seen the hand-over and not A2's take-over. The
/// spine is `[c, t1, t2]`, and `t1` is not in `t2`'s past. A2 is removed and keeps `t1`, so an
/// honest draft still names A2's newest kept event, however many heads another PC floods in.
#[test]
fn an_honest_draft_names_a_removed_devices_kept_spine_event_the_spine_tip_never_saw() {
    let mut w = Mini::new();
    let (a1, a2, a3) = (w.dev(Authority), w.dev(Authority), w.dev(Authority));
    let (bm, x) = (w.dev(BidManager), w.dev(DepartmentLead));
    let c = w.create(&bm, &a1, (&bm, &bm));
    let h = w.draft(&a1, &[c].into(), hand_over(&a2), 1).unwrap();
    let t1 = w.write(&a2, &[c], None, take_over(&a1, None), 2, true, true, |n| n.to_string().starts_with('f'));
    w.draft(&a2, &[c, t1].into(), checkpoint(), 3).unwrap();
    let t2 = w.draft(&a3, &[c, h].into(), take_over(&a2, None), 4).unwrap();
    w.set_attested(t2);
    for _ in 0..64 {
        w.write(&x, &[c], None, checkpoint(), 5, false, false, |n| n < t1);
    }
    let fold = w.fold(w.all());
    assert_eq!(fold.spine, vec![c, t1, t2]);
    assert!(!w.closure([t2]).contains(&t1), "the spine tip never saw A2's take-over");
    let k = w.draft(&a3, &w.all().into_iter().collect(), checkpoint(), 6).unwrap();
    assert!(w.closure([k]).contains(&t1), "the sequencer's next batch has it in its past");
}

/// A spine fork follows the branch more non-removed devices hold: two rotated-out PCs that
/// build on one branch after their removal outweigh nothing.
#[test]
fn a_removed_device_holds_no_branch_of_a_spine_fork() {
    let mut w = Mini::new();
    let (s_, m, r1, r2) = (w.dev(Authority), w.dev(DepartmentLead), w.dev(DepartmentLead), w.dev(DepartmentLead));
    let c = w.create(&s_, &s_, (&m, &m));
    let rot = w.ev(&s_, &[c], Some(c), rotate(2, &[&r1, &r2]), 1);
    let b2 = w.ev(&s_, &[rot], Some(rot), checkpoint(), 2);
    let b1 = w.write(&s_, &[rot], Some(rot), checkpoint(), 2, false, false, |n| n < b2);
    for (k, by) in [r1, r2].iter().enumerate() {
        let d = w.doc(1 + u8::try_from(k).unwrap());
        w.ev(by, &[b1], None, d, 3);
    }
    let d = w.doc(3);
    w.ev(&m, &[b2], None, d, 3);
    let fold = w.fold(w.all());
    assert_eq!(fold.reports.anchor_forked.get(&rot), Some(&[b1, b2].into()));
    assert!(fold.spine.contains(&b2), "the branch a non-removed PC holds wins over the smaller name");
}

/// S1 (ADR-0044): the stolen sequencer wrote the creation, so the creation names its device. It
/// hands the role to a puppet Authority, which closes with zero days and asks for the retention
/// shred, and the stolen PC confirms as the creator.
#[test]
fn s1_a_creator_that_held_the_sequencer_role_on_the_requests_spine_never_confirms() {
    let mut w = Mini::new();
    let (a1, puppet, m1) = (w.dev(Authority), w.dev(Authority), w.dev(DepartmentLead));
    let c = w.create(&a1, &a1, (&m1, &m1));
    let k = w.seq(&a1, &[c], Some(c), checkpoint(), 1);
    let h = w.seq(&a1, &[k], Some(k), hand_over(&puppet), 2);
    let close = OutcomeRecorded { because: None, outcome: Outcome::Withdrawn, retention_days: 0 };
    let o = w.seq(&puppet, &[h], None, EventBody::OutcomeRecorded(close), 3);
    let r = w.seq(&puppet, &[o], Some(o), shred(ShredReason::RetentionReached), 4);
    w.ev(&a1, &[r], Some(h), confirm(r), 5);
    let fold = w.fold(w.all());
    assert_eq!(verdict(&fold, r), "A", "the request is valid in its own past");
    assert_eq!(fold.shredded, None);
}

/// Two report defects after a re-anchor (docs/architecture/fold-contract.md, entry 65).
#[test]
fn a_re_anchor_reports_neither_itself_as_cut_nor_its_lost_event_as_a_fork() {
    let mut w = Mini::new();
    let (bm, a1, m1) = (w.dev(BidManager), w.dev(Authority), w.dev(DepartmentLead));
    let c = w.create(&bm, &a1, (&m1, &m1));
    let k = w.seq(&a1, &[c], None, checkpoint(), 1);
    let d = w.doc(1);
    let lost = w.seq(&a1, &[k], Some(k), d, 2);
    let anchor = w.draft(&a1, &[c, k].into(), take_over(&a1, Some(k)), 3).unwrap();
    w.set_attested(anchor);
    let next = w.seq(&a1, &[anchor], Some(anchor), checkpoint(), 4);
    let d = w.doc(2);
    w.ev(&m1, &[next], None, d, 5);
    let before = w.fold(w.all().into_iter().filter(|n| *n != lost));
    assert_eq!(before.spine, vec![c, k, anchor, next]);
    assert!(before.reports.spine_cut.is_empty(), "nothing is cut: {:?}", before.reports.spine_cut);
    let after = w.fold(w.all());
    assert_eq!(verdict(&after, lost), "X");
    assert!(after.reports.forked.is_empty(), "a removed event is no fork: {:?}", after.reports.forked);
    assert!(
        after.reports.spine_cut.values().all(|cut| !cut.contains(&anchor) && !cut.contains(&next)),
        "the re-anchor and what is built on it count"
    );
}

/// C1 (ADR-0044): the thief and a puppet Authority hand the role back and forth after the
/// stolen PC's last event before the loss, and the successor takes over keeping that event.
#[test]
fn c1_a_change_of_sequencer_an_accepted_change_saw_is_no_succession_conflict() {
    let mut w = Mini::new();
    let (bm, a1, puppet, a2, m1) =
        (w.dev(BidManager), w.dev(Authority), w.dev(Authority), w.dev(Authority), w.dev(DepartmentLead));
    let c = w.create(&bm, &a1, (&m1, &m1));
    let keep = w.seq(&a1, &[c], None, checkpoint(), 1);
    let pair = [a1, puppet];
    let (mut last, mut own) = (keep, [Some(keep), None]);
    for k in 0..7 {
        let who = k % 2;
        last = w.ev(&pair[who], &[last], own[who], hand_over(&pair[1 - who]), 2);
        own[who] = Some(last);
    }
    let t = w.write(&a2, &[last], None, take_over(&puppet, Some(keep)), 3, false, true, |_| true);
    let fold = w.fold(w.all());
    assert_eq!(fold.spine, vec![c, keep, t]);
    assert!(fold.reports.succession_conflict.is_empty(), "{:?}", fold.reports.succession_conflict);
    assert_eq!(fold.reports.spine_cut.get(&t).map(BTreeSet::len), Some(7), "every hand-over is cut");
}

/// ADR-0048: the key commitment of an epoch is the applied rotation's. A member's rotation naming
/// the same epoch is refused, and the key it commits to counts for nothing, so no PC refuses the
/// sequencer's key for it.
#[test]
fn an_epochs_key_commitment_is_the_applied_rotations_never_a_refused_ones() {
    let mut w = Mini::new();
    let (seq, bm) = (w.dev(Authority), w.dev(BidManager));
    let c = w.create(&bm, &seq, (&bm, &bm));
    let r = w.seq(&seq, &[c], None, rotate(2, &[]), 1);
    let m = w.ev(&bm, &[r], None, rotate(2, &[]), 2);
    let (sequencers, members) = (KeyCommitment::from_bytes([1; 32]), KeyCommitment::from_bytes([2; 32]));
    let events: Vec<RecordedEvent> = w
        .all()
        .into_iter()
        .map(|n| {
            let mut event = w.event(n).clone();
            event.payload.key_commitment = [(r, sequencers), (m, members)]
                .into_iter()
                .find_map(|(rotation, commitment)| (n == rotation).then_some(commitment));
            event
        })
        .collect();
    let fold = Fold::of(&events);
    assert!(fold.rejected().any(|rejection| rejection.event_id == m), "control: the member's rotation is refused");
    assert_eq!(fold.key_commitment(2), Some(sequencers));
}

/// ADR-0048: the successors of a forked chain are its first events after the hand-over, never an
/// event whose previous own event already follows it. The puppet takes the role and forks its own
/// chain one event later: the spine follows the hand-over to the puppet's first event, and the fork
/// is reported there, not at the hand-over.
#[test]
fn a_fork_one_event_after_a_hand_over_is_reported_where_it_is() {
    let mut w = Mini::new();
    let (seq, puppet, bm) = (w.dev(Authority), w.dev(Authority), w.dev(BidManager));
    let c = w.create(&bm, &seq, (&bm, &bm));
    let to_puppet = w.seq(&seq, &[c], None, hand_over(&puppet), 1);
    let first = w.ev(&puppet, &[to_puppet], None, checkpoint(), 2);
    let a = w.ev(&puppet, &[first], Some(first), checkpoint(), 3);
    let b = w.ev(&puppet, &[first], Some(first), checkpoint(), 3);
    let fold = w.fold(w.all());
    assert_eq!(&fold.spine[..3], &[c, to_puppet, first], "the spine goes through the puppet's first event");
    let fork = fold.reports.anchor_forked;
    assert_eq!(fork.keys().copied().collect::<Vec<_>>(), vec![first], "the fork is where the chain forks: {fork:?}");
    assert_eq!(fork[&first], [a, b].into_iter().collect::<BTreeSet<_>>());
}

/// The lead has two PCs, and both say the same of a clause before either hears of the other. The state keeps the claim
/// once, from the first PC, and the Bid Manager had it from the second.
#[test]
fn c_10_a_change_by_hand_keeps_a_claim_that_its_author_had_from_either_pc_of_the_lead() {
    let mut w = Mini::new();
    let (a, bm, lead) = (w.dev(Authority), w.dev(BidManager), w.dev(DepartmentLead));
    let second_pc = Actor { key_id: lead.key_id, ..w.dev(DepartmentLead) };
    let c = w.create(&a, &a, (&lead, &lead));
    let doc = w.doc(1);
    let EventBody::DocumentAdded(DocumentAdded { doc_id, .. }) = doc else { panic!("a document") };
    let d = w.ev(&bm, &[c], None, doc, 1);
    let (req_id, clause) = w.clause(doc_id);
    let x = w.ev(&bm, &[d], Some(d), clause, 2);
    let deadline = DeadlineConfirmed { deadline: World::deadline(), submission_method: text("electronicSubmission") };
    let o = w.seq(&a, &[x], Some(c), EventBody::DeadlineConfirmed(deadline), 3);
    let version_id = VersionId::from_bytes([9; 32]);
    let draft = SectionVersionPublished { version_id, section_id: id(60), seq: 1, parent_version_id: None };
    let v = w.ev(&lead, &[o], None, EventBody::SectionVersionPublished(draft), 4);
    let entry = World::entry(req_id, RequirementStatus::PartlyMet, Vec::new());
    let claim = EventBody::ManifestPublished(ManifestPublished { version_id, entries: vec![entry] });
    let first = w.ev(&lead, &[v], Some(v), claim.clone(), 5);
    let again = w.ev(&second_pc, &[v], None, claim, 6);
    let gate = GateRuled { req_id, is_gate: true, reason: text("Clause 4 says so") };
    let g = w.ev(&bm, &[again], Some(x), EventBody::GateRuled(gate), 7);
    let k = w.seq(&a, &[first], Some(o), checkpoint(), 8);
    w.seq(&a, &[g], Some(k), checkpoint(), 9);

    let state = w.fold(w.all()).state;
    assert_eq!(state.lead_claims.len(), 1);
    let had = state.hand_changes[0].lead.draft;
    assert_eq!(had, Some(LeadDraft { version_id, status: Some(RequirementStatus::PartlyMet) }));
}

#[test]
fn every_pc_that_ever_ordered_the_tender_had_charge_of_it_and_no_other() {
    let mut w = Mini::new();
    let (a1, a2, other, m) = (w.dev(Authority), w.dev(Authority), w.dev(Authority), w.dev(DepartmentLead));
    let c = w.create(&a1, &a1, (&m, &m));
    let d = w.doc(1);
    let e = w.ev(&other, &[c], None, d, 1);
    assert_eq!(w.fold([c, e]).had_charge(), BTreeSet::from([a1.device_id]));
    let h = w.seq(&a1, &[e], Some(c), hand_over(&a2), 2);
    let after = w.fold([c, e, h]);
    assert_eq!(after.sequencer, Some(a2.device_id));
    assert_eq!(after.had_charge(), BTreeSet::from([a1.device_id, a2.device_id]), "the first one still counts");
}

#[test]
fn the_kits_word_counts_on_a_take_over_and_a_request_to_delete_by_the_authority_and_on_nothing_else() {
    let mut w = Mini::new();
    let (a, b, m) = (w.dev(Authority), w.dev(BidManager), w.dev(DepartmentLead));
    let c = w.create(&a, &a, (&m, &m));
    let mut counts = |by: &Actor, body| {
        let event = w.ev(by, &[c], None, body, 1);
        w.event(event).is_the_kits_to_attest()
    };
    assert!(counts(&a, take_over(&a, None)));
    assert!(counts(&a, shred(ShredReason::ClientRequested)));
    assert!(!counts(&a, checkpoint()), "the Authority's other events need no kit");
    assert!(!counts(&b, take_over(&a, None)), "only the Authority writes them");
    assert!(!counts(&b, checkpoint()));
}

#[test]
fn c_10_keep_what_was_held_strips_unheld_later_draft_and_claim_on_hand_change() {
    let mut w = Mini::new();
    let (a, bm, m1, m2) = (w.dev(Authority), w.dev(BidManager), w.dev(DepartmentLead), w.dev(DepartmentLead));
    let c = w.create(&a, &a, (&m1, &m2));
    let doc = w.doc(1);
    let EventBody::DocumentAdded(DocumentAdded { doc_id, .. }) = doc else { panic!("a document") };
    let d = w.ev(&bm, &[c], None, doc, 1);
    let (r1, clause1) = w.clause(doc_id);
    let x = w.ev(&bm, &[d], Some(d), clause1, 2);
    let deadline = DeadlineConfirmed { deadline: World::deadline(), submission_method: text("electronicSubmission") };
    let o = w.seq(&a, &[x], Some(c), EventBody::DeadlineConfirmed(deadline), 3);

    let v1_id = VersionId::from_bytes([1; 32]);
    let v1 = w.ev(
        &m1,
        &[o],
        None,
        EventBody::SectionVersionPublished(SectionVersionPublished {
            version_id: v1_id,
            section_id: id(60),
            seq: 1,
            parent_version_id: None,
        }),
        4,
    );
    let man1 = w.ev(
        &m1,
        &[v1],
        Some(v1),
        EventBody::ManifestPublished(ManifestPublished {
            version_id: v1_id,
            entries: vec![World::entry(r1, RequirementStatus::PartlyMet, Vec::new())],
        }),
        5,
    );

    let v2_id = VersionId::from_bytes([2; 32]);
    let v2 = w.ev(
        &m1,
        &[man1],
        Some(man1),
        EventBody::SectionVersionPublished(SectionVersionPublished {
            version_id: v2_id,
            section_id: id(60),
            seq: 2,
            parent_version_id: Some(v1_id),
        }),
        6,
    );
    let man2 = w.ev(
        &m1,
        &[v2],
        Some(v2),
        EventBody::ManifestPublished(ManifestPublished {
            version_id: v2_id,
            entries: vec![World::entry(r1, RequirementStatus::Met, Vec::new())],
        }),
        7,
    );

    let gate = GateRuled { req_id: r1, is_gate: true, reason: text("Clause requires gate") };
    let g = w.ev(&bm, &[man1], Some(x), EventBody::GateRuled(gate), 6);
    w.seq_with(&a, &[man2, g], Some(o), checkpoint(), 8, vec![v1, man1, v2, man2, g]);

    let f = w.fold(w.all());
    assert_eq!(verdict(&f, g), "A");
    assert_eq!(
        f.state.hand_changes.last().unwrap().lead.draft,
        Some(LeadDraft { version_id: v1_id, status: Some(RequirementStatus::PartlyMet) })
    );
}

#[test]
fn fold_as_released_tracks_only_accepted_releases_and_stops_at_last_release() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    assert_eq!(w.fold().as_released(&w.events), None, "no release yet");

    for (lead, section) in [(w.hse_lead, w.hse_section), (w.finance_lead, w.finance_section)] {
        w.publish(lead, section);
    }
    w.import_for_polish();

    let mut bad_release = w.approval_body(BTreeSet::new());
    bad_release.round = 99;
    let authority = w.actor(w.authority);
    let bad = w.forge(
        authority,
        w.events.iter().rev().find(|e| e.meta.device_id == authority.device_id).map(|e| e.meta.event_id),
        w.fold().heads,
        EventBody::ApprovalReleased(bad_release),
    );
    let bad_id = bad.meta.event_id;
    w.events.push(bad);
    assert!(w.fold().rejected().any(|r| r.event_id == bad_id));
    assert_eq!(w.fold().as_released(&w.events), None, "refused release does not count");

    let approval = w.approval_body(BTreeSet::new());
    let release_id = w.write(w.authority, EventBody::ApprovalReleased(approval));
    let state_at_release = w.fold().state;
    assert!(w.fold().applied().any(|e| e == release_id));
    assert_eq!(w.fold().as_released(&w.events), Some(state_at_release.clone()));

    let post_doc = document(&mut w, 240);
    w.write(w.bid_manager, post_doc);
    let after = w.fold();
    assert_ne!(after.state, state_at_release);
    assert_eq!(after.as_released(&w.events), Some(state_at_release));
}

#[test]
fn draft_checks_sequencer_guards_order_batch_bounds_and_cut_epochs() {
    let mut w = Mini::new();
    let (a1, a2, bm, m) = (w.dev(Authority), w.dev(Authority), w.dev(BidManager), w.dev(DepartmentLead));
    let c = w.create(&bm, &a1, (&m, &m));
    let view: BTreeSet<EventId> = w.all().into_iter().collect();
    let fold = w.fold(view.iter().copied());
    assert_eq!(
        fold.draft(w.workpack_id(), &a2, Mini::at(1), kotev_domain::ids::Salt::from_bytes([1; 16]), hand_over(&m)),
        Err(DomainError::NotSequencer)
    );
    assert_eq!(
        fold.draft(w.workpack_id(), &a2, Mini::at(1), kotev_domain::ids::Salt::from_bytes([2; 16]), checkpoint()),
        Err(DomainError::NotSequencer)
    );
    let e1_doc = w.doc(2);
    let e1 = w.ev(&m, &[c], None, e1_doc, 2);
    let view_e1: BTreeSet<EventId> = w.all().into_iter().collect();
    let non_seq_doc = w.doc(1);
    let non_seq_doc = w.draft(&m, &view_e1, non_seq_doc, 2).unwrap();
    assert!(w.event(non_seq_doc).payload.order.is_empty(), "non-sequencer draft carries no order");
    let seq_k = w.draft(&a1, &view_e1, checkpoint(), 3).unwrap();
    assert!(w.event(seq_k).payload.order.contains(&e1), "sequencer draft orders provisional events");

    let mut w65 = Mini::new();
    let (sa, sbm, sm) = (w65.dev(Authority), w65.dev(BidManager), w65.dev(DepartmentLead));
    let sc = w65.create(&sbm, &sa, (&sm, &sm));
    let closed_doc_body = w65.doc(1);
    let closed_doc = w65.ev(&sm, &[sc], None, closed_doc_body, 1);
    let sk = w65.seq(&sa, &[closed_doc], None, checkpoint(), 2);
    let mut provisional = Vec::new();
    for k in 2..=66u8 {
        let doc = w65.doc(k);
        provisional.push(w65.ev(&sm, &[sk], None, doc, 3));
    }
    let batch_ev = w65.draft(&sa, &w65.all().into_iter().collect(), checkpoint(), 4).unwrap();
    let batch_order = &w65.event(batch_ev).payload.order;
    assert!(!batch_order.contains(&closed_doc), "closed Final event excluded from provisional order");
    assert!(batch_order.len() < provisional.len(), "MAX_AFTER caps provisional batch to events in past");
    assert_ne!(batch_order.as_slice(), []);

    let mut wt = Mini::new();
    let (t1, t2, tbm) = (wt.dev(Authority), wt.dev(Authority), wt.dev(BidManager));
    let tc = wt.create(&tbm, &t1, (&tbm, &tbm));
    let rot2 = wt.seq(&t1, &[tc], None, rotate(2, &[]), 1);
    let to2 = wt.write(&t2, &[rot2], None, take_over(&t1, Some(rot2)), 2, true, true, |_| true);
    let rot3 = wt.seq(&t2, &[to2], Some(to2), rotate(3, &[]), 3);
    let k3 = wt.seq(&t2, &[rot3], Some(rot3), checkpoint(), 4);
    let all_view: BTreeSet<EventId> = wt.all().into_iter().collect();
    let tf = wt.fold(all_view.iter().copied());

    let draft_keep_k3 = wt.draft(&t2, &all_view, take_over(&t2, Some(k3)), 5).unwrap();
    assert_eq!(wt.event(draft_keep_k3).meta.key_epoch, 3);
    let draft_keep_none = wt.draft(&t2, &all_view, take_over(&t2, None), 6).unwrap();
    assert_eq!(wt.event(draft_keep_none).meta.key_epoch, 2);
    let draft_keep_rot2 = wt.draft(&t2, &all_view, take_over(&t2, Some(rot2)), 7).unwrap();
    assert_eq!(wt.event(draft_keep_rot2).meta.key_epoch, 2);
    let draft_keep_c = wt.draft(&t2, &all_view, take_over(&t2, Some(tc)), 8).unwrap();
    assert_eq!(wt.event(draft_keep_c).meta.key_epoch, 1);
    assert_eq!(
        tf.take_over_epoch(&kotev_domain::event::TakeOver {
            from: t2.device_id,
            keep: Some(rot2),
            removed: BTreeSet::new(),
        }),
        2
    );
    assert_eq!(
        tf.take_over_epoch(&kotev_domain::event::TakeOver {
            from: t2.device_id,
            keep: Some(k3),
            removed: BTreeSet::new(),
        }),
        3
    );
}

#[test]
fn walk_after_removed_checks_and_rewind_preserve_marks_and_holders() {
    let mut w = Mini::new();
    let (a1, a2, a3, m) = (w.dev(Authority), w.dev(Authority), w.dev(Authority), w.dev(DepartmentLead));
    let c = w.create(&a1, &a1, (&m, &m));
    let k1 = w.seq(&a1, &[c], Some(c), checkpoint(), 1);
    let rot_a3 = w.seq(&a1, &[k1], Some(k1), rotate(2, &[&a3]), 2);
    let ho = w.seq(&a1, &[rot_a3], Some(rot_a3), hand_over(&a2), 3);
    let k3 = w.seq(&a2, &[ho], None, checkpoint(), 4);
    let t_removed = w.write(&a3, &[ho], None, take_over(&a2, Some(rot_a3)), 5, true, true, |_| true);
    let f = w.fold(w.all());
    assert_eq!(verdict(&f, t_removed), "X", "a3 was removed by rot_a3 at spine index 2");
    assert_eq!(f.sequencer, Some(a2.device_id));
    assert!(f.spine.contains(&k3));

    let mut wr = Mini::new();
    let (ra1, ra2, ra3, rm1, rm2) =
        (wr.dev(Authority), wr.dev(Authority), wr.dev(Authority), wr.dev(DepartmentLead), wr.dev(DepartmentLead));
    let rc = wr.create(&ra1, &ra1, (&rm1, &rm2));
    let ra = wr.seq(&ra1, &[rc], Some(rc), rotate(2, &[&ra3]), 1);
    let ho_ra = wr.seq(&ra1, &[ra], Some(ra), hand_over(&ra2), 2);
    let rb = wr.seq(&ra1, &[rc], Some(rc), checkpoint(), 1);
    let ho_keep = wr.seq(&ra1, &[rb], Some(rb), hand_over(&ra2), 2);
    let rdoc1 = wr.doc(1);
    wr.ev(&rm1, &[ho_keep], None, rdoc1, 3);
    let rdoc2 = wr.doc(2);
    wr.ev(&rm2, &[ho_keep], None, rdoc2, 3);
    let t_removed_in_past = wr.write(&ra3, &[ho_ra], None, take_over(&ra2, None), 4, true, true, |_| true);
    let rf = wr.fold(wr.all());
    assert_eq!(verdict(&rf, t_removed_in_past), "R:NotSequencer", "a3 is removed in t's own past");
    assert_eq!(rf.sequencer, Some(ra2.device_id));

    let mut wg = Mini::new();
    let (ga1, ga2, ga3, ga4, ga5) =
        (wg.dev(Authority), wg.dev(Authority), wg.dev(Authority), wg.dev(Authority), wg.dev(Authority));
    let (gm1, gm2, gm3, gm4, gm5) = (
        wg.dev(DepartmentLead),
        wg.dev(DepartmentLead),
        wg.dev(DepartmentLead),
        wg.dev(DepartmentLead),
        wg.dev(DepartmentLead),
    );
    let gc = wg.create(&ga1, &ga1, (&gm1, &gm2));
    let gra = wg.seq(&ga1, &[gc], Some(gc), rotate(2, &[&ga3]), 1);
    let gho_ra = wg.seq(&ga1, &[gra], Some(gra), hand_over(&ga2), 2);
    let gho_2 = wg.seq(&ga2, &[gho_ra], None, hand_over(&ga4), 3);
    let gk4 = wg.seq(&ga4, &[gho_2], None, checkpoint(), 4);
    let gho_3 = wg.seq(&ga4, &[gk4], Some(gk4), hand_over(&ga5), 5);
    let gho_4 = wg.seq(&ga5, &[gho_3], None, hand_over(&ga4), 6);
    for (idx, lead) in [gm1, gm2, gm3].iter().enumerate() {
        let gdoc = wg.doc(u8::try_from(idx + 1).unwrap());
        wg.ev(lead, &[gho_4], None, gdoc, 7);
    }
    let grb = wg.seq(&ga1, &[gc], Some(gc), checkpoint(), 1);
    let gho_keep = wg.seq(&ga1, &[grb], Some(grb), hand_over(&ga4), 2);
    let gd4 = wg.doc(4);
    let g4 = wg.ev(&gm4, &[grb], None, gd4, 3);
    let gd5 = wg.doc(5);
    let g5 = wg.ev(&gm5, &[grb], None, gd5, 3);
    let t_removed_globally =
        wg.write(&ga3, &[gho_keep, gk4, g4, g5], None, take_over(&ga4, Some(gk4)), 8, true, true, |_| true);
    let gf = wg.fold(wg.all());
    assert_eq!(gf.spine, vec![gc, gra, gho_ra, gho_2, gk4, gho_3, gho_4]);
    assert_eq!(verdict(&gf, t_removed_globally), "X", "a3 is removed before k4 on the global spine only");
    assert_eq!(gf.sequencer, Some(ga4.device_id));

    let mut wa = Mini::new();
    let (aa, abm) = (wa.dev(Authority), wa.dev(BidManager));
    let ac = wa.create(&abm, &aa, (&abm, &abm));
    let ak = wa.seq(&aa, &[ac], None, checkpoint(), 1);
    let lost = wa.seq(&aa, &[ak], Some(ak), checkpoint(), 2);
    let reanchor = wa.write(&aa, &[ak], Some(ak), take_over(&aa, Some(ak)), 3, true, true, |_| true);
    let t_lost = wa.write(&aa, &[lost], Some(lost), take_over(&aa, Some(lost)), 4, true, true, |_| true);
    let af = wa.fold(wa.all());
    assert_eq!(af.spine, vec![ac, ak, reanchor]);
    assert_eq!(verdict(&af, t_lost), "X", "take-over built on lost event stays anchored out");

    let mut wf = Mini::new();
    let (fa1, fa2, fa3, fm) = (wf.dev(Authority), wf.dev(Authority), wf.dev(Authority), wf.dev(DepartmentLead));
    let fc = wf.create(&fm, &fa1, (&fm, &fm));
    let fho = wf.seq(&fa1, &[fc], None, hand_over(&fa2), 1);
    let ft1 = wf.write(&fa3, &[fho], None, take_over(&fa2, Some(fc)), 2, true, true, |_| true);
    let ff = wf.fold(wf.all());
    assert_eq!(ff.spine, vec![fc, ft1]);
    assert!(ff.had_charge().contains(&fa1.device_id), "rewinding to spine index 0 keeps initial holder");

    let mut wm = Mini::new();
    let (ma1, mpuppet, ms1, ms2, ms3, mm) = (
        wm.dev(Authority),
        wm.dev(Authority),
        wm.dev(Authority),
        wm.dev(Authority),
        wm.dev(Authority),
        wm.dev(DepartmentLead),
    );
    let mc = wm.create(&mm, &ma1, (&mm, &mm));
    let mk1 = wm.seq(&ma1, &[mc], None, checkpoint(), 1);
    let mho1 = wm.seq(&ma1, &[mk1], Some(mk1), hand_over(&mpuppet), 2);
    let mt1 = wm.write(&ms1, &[mho1], None, take_over(&mpuppet, Some(mk1)), 3, true, true, |_| true);
    let mrot = wm.seq(&ms1, &[mt1], Some(mt1), rotate(2, &[&mm]), 4);
    let mka = wm.seq(&ms1, &[mrot], Some(mrot), checkpoint(), 5);
    let mho2 = wm.seq(&ms1, &[mka], Some(mka), hand_over(&ms2), 6);
    let mt2 = wm.write(&ms3, &[mho2], None, take_over(&ms2, Some(mt1)), 7, true, true, |_| true);
    let mf = wm.fold(wm.all());
    assert_eq!(mf.spine, vec![mc, mk1, mt1, mt2]);
    assert!(!mf.state.removed_devices.contains(&mm.device_id), "second rewind to index 2 undoes mrot");
    assert_eq!(verdict(&mf, mrot), "X");
}

#[test]
fn graph_build_tracks_own_prev_links_visits_heads_and_creation_guards() {
    let mut w = Mini::new();
    let (a1, m) = (w.dev(Authority), w.dev(DepartmentLead));
    let c = w.create(&a1, &a1, (&m, &m));
    let mut own_only_payload = w.event(c).payload.clone();
    own_only_payload.own_prev = Some(c);
    own_only_payload.after = BTreeSet::new();
    own_only_payload.salt = kotev_domain::ids::Salt::from_bytes([9; 16]);
    let own_body = w.doc(1);
    own_only_payload.body = own_body;
    let mut own_only = w.event(c).clone();
    own_only.meta.event_id = EventId::from_bytes([0xee; 32]);
    own_only.payload = own_only_payload;
    let without_c = Fold::of([&own_only]);
    assert!(without_c.waiting.contains(&own_only.meta.event_id), "own_prev alone makes event wait when missing");
    let with_c = Fold::of([w.event(c), &own_only]);
    assert!(with_c.waiting.is_empty());
    assert_eq!(with_c.heads, BTreeSet::from([own_only.meta.event_id]), "heads exclude named creation event");

    let mut wv = Mini::new();
    let (va1, vm) = (wv.dev(Authority), wv.dev(DepartmentLead));
    let vc = wv.create(&va1, &va1, (&vm, &vm));
    let missing_id = EventId::from_bytes([0xfa; 32]);
    let wait_doc = wv.doc(1);
    let wait_ev = wv.ev(&vm, &[missing_id], None, wait_doc, 1);
    let live_ev = wv.ev(&va1, &[vc], Some(vc), checkpoint(), 2);
    let vf = wv.fold([vc, wait_ev, live_ev]);
    assert_eq!(vf.heads, BTreeSet::from([live_ev]));
    assert_eq!(vf.waiting, BTreeSet::from([wait_ev]));
    assert_eq!(vf.link_visits, 4, "2 build links + 1 live parent link + 1 Authority chain visit");

    let mut w1 = Mini::new();
    let (a1c, bmc) = (w1.dev(Authority), w1.dev(BidManager));
    let cc = w1.create(&bmc, &a1c, (&bmc, &bmc));
    let k1c = w1.seq(&a1c, &[cc], None, checkpoint(), 1);
    let f1c = w1.fold([cc, k1c]);
    assert_eq!(f1c.spine, vec![cc, k1c]);
    assert_eq!(f1c.link_visits, 3, "1 build link + 1 live parent link + 1 single-event chain visit");

    let mut wc = Mini::new();
    let (ca1, cm) = (wc.dev(Authority), wc.dev(DepartmentLead));
    let real_c = wc.create(&ca1, &ca1, (&cm, &cm));
    let mk_creation = |by: &Actor, after: &[EventId], own_prev: Option<EventId>, id_cap: EventId, salt: u8| {
        let mut ev = wc.event(real_c).clone();
        ev.meta.device_id = by.device_id;
        ev.payload.author_key_id = by.key_id;
        ev.payload.own_prev = own_prev;
        ev.payload.after = after.iter().copied().collect();
        ev.payload.salt = kotev_domain::ids::Salt::from_bytes([salt; 16]);
        ev.meta.event_id = id_cap;
        ev
    };
    let lower_id = EventId::from_bytes([0; 32]);
    let higher_id = EventId::from_bytes([0xff; 32]);
    let bogus_after = mk_creation(&ca1, &[real_c], None, lower_id, 21);
    let bogus_own = mk_creation(&ca1, &[], Some(real_c), lower_id, 22);
    let second_root = mk_creation(&ca1, &[], None, higher_id, 23);

    for bogus in [&bogus_after, &bogus_own] {
        let f = Fold::of([wc.event(real_c), bogus]);
        assert_eq!(f.spine.first(), Some(&real_c), "bogus creation with links must not displace real root");
    }
    let two_roots = Fold::of([wc.event(real_c), &second_root]);
    assert_eq!(two_roots.spine.first(), Some(&real_c), "first creation by name stays the root");
}

#[test]
fn successors_after_reanchor_handback_and_fork_pick_branch_membership() {
    let mut w = Mini::new();
    let (a1, a2, bm) = (w.dev(Authority), w.dev(Authority), w.dev(BidManager));
    let c = w.create(&bm, &a1, (&bm, &bm));
    let k1 = w.seq(&a1, &[c], None, checkpoint(), 1);
    let lost = w.seq(&a1, &[k1], Some(k1), checkpoint(), 2);
    let reanchor = w.write(&a1, &[k1], Some(k1), take_over(&a1, Some(k1)), 3, true, true, |_| true);
    let h_to_a2 = w.seq(&a1, &[reanchor], Some(reanchor), hand_over(&a2), 4);
    let h_back = w.seq(&a2, &[h_to_a2], None, hand_over(&a1), 5);
    let k_back = w.seq(&a1, &[h_back], Some(h_to_a2), checkpoint(), 6);
    let f = w.fold(w.all());
    assert_eq!(f.spine, vec![c, k1, reanchor, h_to_a2, h_back, k_back]);
    assert_eq!(verdict(&f, lost), "X");
    assert_eq!(verdict(&f, k_back), "A");
    assert_eq!(f.link_visits, 47, "anchored fallback counts all events of a1 rather than binary search");

    let mut wf = Mini::new();
    let (fa, fm1, fm2) = (wf.dev(Authority), wf.dev(DepartmentLead), wf.dev(DepartmentLead));
    let fc = wf.create(&fa, &fa, (&fm1, &fm2));
    let b1 = wf.ev(&fa, &[fc], Some(fc), checkpoint(), 1);
    let b2 = wf.write(&fa, &[fc, b1], Some(fc), checkpoint(), 1, false, false, |n| n < b1);
    let doc1 = wf.doc(1);
    wf.ev(&fm1, &[b2], None, doc1, 2);
    let doc2 = wf.doc(2);
    wf.ev(&fm2, &[b2], None, doc2, 2);
    let ff = wf.fold(wf.all());
    assert_eq!(ff.reports.anchor_forked.get(&fc), Some(&[b2, b1].into()));
    assert!(ff.spine.contains(&b2), "b2 wins tie because events after b2 also hold b1");
}

#[test]
fn report_contested_excludes_sequencer_only_and_later_batch_reliance() {
    let mut w = Mini::new();
    let (a, m1, m2, m_rem) = (w.dev(Authority), w.dev(DepartmentLead), w.dev(DepartmentLead), w.dev(DepartmentLead));
    let c = w.create(&a, &a, (&m1, &m2));
    let rot = w.seq(&a, &[c], Some(c), rotate(2, &[&m_rem]), 1);
    let off = Actor { role: DepartmentLead, ..a };
    let d1 = w.doc(1);
    let f1 = w.ev(&off, &[rot], Some(rot), d1, 2);
    let d2 = w.doc(2);
    let f2 = w.ev(&off, &[rot], Some(rot), d2, 2);
    let d_m1 = w.doc(5);
    let r1 = w.ev(&m1, &[f1], None, d_m1, 3);
    let d3 = w.doc(3);
    let seq_only = w.ev(&off, &[f2], Some(f2), d3, 3);
    let d_rem = w.doc(6);
    let rem_relier = w.ev(&m_rem, &[f2], None, d_rem, 3);
    let k1 = w.seq(&a, &[r1, seq_only, rem_relier], Some(rot), checkpoint(), 4);
    assert!(
        w.fold(w.all()).reports.contested.is_empty(),
        "sequencer-only and removed-device reliance are not contested"
    );

    let later_doc = w.doc(4);
    let later = w.ev(&m2, &[f2], None, later_doc, 5);
    w.seq(&a, &[later], Some(k1), checkpoint(), 6);
    assert!(w.fold(w.all()).reports.contested.is_empty(), "later-batch reliance does not contest batch 1");

    let mut w2 = Mini::new();
    let (a2, m21, m22) = (w2.dev(Authority), w2.dev(DepartmentLead), w2.dev(DepartmentLead));
    let c2 = w2.create(&a2, &a2, (&m21, &m22));
    let off2 = Actor { role: DepartmentLead, ..a2 };
    let gd1 = w2.doc(1);
    let g1 = w2.ev(&off2, &[c2], Some(c2), gd1, 1);
    let gd2 = w2.doc(2);
    let g2 = w2.ev(&off2, &[c2], Some(c2), gd2, 1);
    let gd3 = w2.doc(3);
    let r1 = w2.ev(&m21, &[g1], None, gd3, 2);
    let gd4 = w2.doc(4);
    let r2 = w2.ev(&m22, &[g2], None, gd4, 2);
    w2.seq(&a2, &[r1, r2], Some(c2), checkpoint(), 3);
    assert!(w2.fold(w2.all()).reports.contested.contains_key(&a2.device_id));
}

#[test]
fn succession_conflicts_excludes_ancestors_and_respects_budget_threshold() {
    let mut w = Mini::new();
    let (a1, a2, a3, m) = (w.dev(Authority), w.dev(Authority), w.dev(Authority), w.dev(DepartmentLead));
    let c = w.create(&a1, &a1, (&m, &m));
    let ho1 = w.seq(&a1, &[c], Some(c), hand_over(&a2), 1);
    let ho2 = w.seq(&a2, &[ho1], None, hand_over(&a3), 2);
    let ho3 = w.write(&a2, &[ho1], None, hand_over(&a1), 2, false, false, |n| n > ho2);
    let f = w.fold(w.all());
    assert_eq!(f.spine, vec![c, ho1, ho2]);
    assert_eq!(f.reports.succession_conflict.get(&ho3), Some(&BTreeSet::from([ho2])));

    let mut wb = Mini::new();
    let (s1, s2, s3, bm) = (wb.dev(Authority), wb.dev(Authority), wb.dev(Authority), wb.dev(DepartmentLead));
    let bc = wb.create(&s1, &s1, (&bm, &bm));
    let mut prev = bc;
    for day in 1..=20 {
        prev = wb.seq(&s1, &[prev], Some(prev), checkpoint(), day);
    }
    for _ in 0..90 {
        wb.ev(&s1, &[prev], Some(prev), hand_over(&s3), 25);
    }
    wb.write(&s2, &[bc], None, take_over(&s1, Some(bc)), 26, true, true, |_| true);
    let bf = wb.fold(wb.all());
    assert!(bf.reports.succession_unchecked.is_empty(), "budget 2*64*n covers ~95*n visits");
}
