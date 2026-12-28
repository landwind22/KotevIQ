#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, reason = "a panic is a failed assertion")]
#![allow(clippy::many_single_char_names, reason = "events are named as the model's scenarios name them")]
//! The independent review of ADR-0041, in the fold alone (ADR-0044). Each test asserts what
//! the owner's rule needs (ADR-0031: nothing the thief writes after the loss changes anything
//! on any PC), except H1, which is admitted.

mod common;

use common::{Mini, checkpoint, confirm, hand_over, rotate, shred, take_over, take_over_removing, verdict};
use kotev_domain::event::{EventBody, OutcomeRecorded, ShredReason};
use kotev_domain::org::Role;
use kotev_domain::tender::Outcome;

fn close_now() -> EventBody {
    EventBody::OutcomeRecorded(OutcomeRecorded { because: None, outcome: Outcome::Withdrawn, retention_days: 0 })
}

/// S1: every PC holds the take-over; the thief, which never pulled it, closes with zero days of
/// retention and asks for the retention shred in a past where it is still the sequencer, and a
/// puppet member confirms. Only the device that wrote the creation confirms a retention shred.
#[test]
fn s1_a_puppets_confirmation_of_the_thiefs_zero_day_shred_purges_nothing_after_the_take_over() {
    let mut w = Mini::new();
    let (a1, a2, bm, l1, l2) = (
        w.dev(Role::Authority),
        w.dev(Role::Authority),
        w.dev(Role::BidManager),
        w.dev(Role::DepartmentLead),
        w.dev(Role::DepartmentLead),
    );
    let puppet = w.dev(Role::DepartmentLead);
    let c = w.create(&bm, &a1, (&l1, &l2));
    let keep = w.seq(&a1, &[c], None, checkpoint(), 1);
    let work = w.ev(&l1, &[keep], None, checkpoint(), 2);
    let t = w.write(&a2, &[work], None, take_over(&a1, Some(keep)), 3, false, true, |_| true);
    w.seq(&a2, &[t], Some(t), checkpoint(), 4);
    let honest = w.fold(w.all());
    assert_eq!(honest.sequencer, Some(a2.device_id));
    assert!(honest.state.removed_devices.contains(&a1.device_id));

    let o = w.seq(&a1, &[keep], Some(keep), close_now(), 5);
    let r = w.seq(&a1, &[o], Some(o), shred(ShredReason::RetentionReached), 6);
    assert!(w.fold(w.all()).shredded.is_none(), "no confirmation yet");
    w.ev(&puppet, &[r], None, confirm(r), 7);
    let fold = w.fold(w.all());
    assert_eq!(fold.sequencer, Some(a2.device_id));
    assert!(fold.shredded.is_none(), "the tender is shredded by the stolen PC's request: {:?}", fold.shredded);
}

/// S1 before any take-over: the window between the theft and the ceremony.
#[test]
fn s1_a_puppets_confirmation_of_the_thiefs_zero_day_shred_purges_nothing_before_the_take_over() {
    let mut w = Mini::new();
    let (a1, bm, l1, l2) =
        (w.dev(Role::Authority), w.dev(Role::BidManager), w.dev(Role::DepartmentLead), w.dev(Role::DepartmentLead));
    let puppet = w.dev(Role::DepartmentLead);
    let c = w.create(&bm, &a1, (&l1, &l2));
    let keep = w.seq(&a1, &[c], None, checkpoint(), 1);
    let o = w.seq(&a1, &[keep], Some(keep), close_now(), 2);
    let r = w.seq(&a1, &[o], Some(o), shred(ShredReason::RetentionReached), 3);
    w.ev(&puppet, &[r], None, confirm(r), 4);
    w.ev(&l1, &[r], None, confirm(r), 5);
    let fold = w.fold(w.all());
    assert_eq!(verdict(&fold, r), "A", "the request is valid in its own past");
    assert!(fold.shredded.is_none(), "neither a puppet nor a member other than the creator confirms");
    w.ev(&bm, &[r], Some(c), confirm(r), 6);
    assert!(w.fold(w.all()).shredded.is_some(), "the creator's device does");
}

/// P1: a puppet member's document written after the loss, and its later events, go with the
/// take-over that names it.
#[test]
fn p1_a_take_over_removes_the_puppet_member_it_names_with_everything_it_wrote_after_the_loss() {
    let mut w = Mini::new();
    let (a1, a2, bm, l1, l2) = (
        w.dev(Role::Authority),
        w.dev(Role::Authority),
        w.dev(Role::BidManager),
        w.dev(Role::DepartmentLead),
        w.dev(Role::DepartmentLead),
    );
    let puppet = w.dev(Role::DepartmentLead);
    let c = w.create(&bm, &a1, (&l1, &l2));
    let keep = w.seq(&a1, &[c], None, checkpoint(), 1);
    let body = w.doc(9);
    let planted = w.ev(&puppet, &[keep], None, body, 2);
    let thiefs = w.seq(&a1, &[planted], Some(keep), checkpoint(), 3);
    let t = w.write(&a2, &[thiefs], None, take_over_removing(&a1, Some(keep), &[&puppet]), 4, false, true, |_| true);
    let r = w.seq(&a2, &[t], Some(t), rotate(2, &[&a1, &puppet]), 5);
    let body = w.doc(10);
    let later = w.ev(&puppet, &[planted], Some(planted), body, 6);
    let fold = w.fold(w.all());
    assert!(fold.applied().any(|e| e == r), "the successor's rotation counts");
    assert!(fold.removed.contains(&thiefs), "the thief's own act is cut");
    assert_eq!(verdict(&fold, planted), "X", "the puppet's document written after the loss");
    assert_eq!(verdict(&fold, later), "X", "and what it writes without the take-over");
    assert!(fold.state.removed_devices.contains(&puppet.device_id));
}

/// P1: the successor's honest software leaves the named puppet's events out of the take-over's
/// `order`, so the batch it closes is ordered as written, not by the fallback.
#[test]
fn p1_an_honest_take_over_orders_its_batch_without_the_devices_it_names() {
    let mut w = Mini::new();
    let (a1, a2, bm, l1, l2) = (
        w.dev(Role::Authority),
        w.dev(Role::Authority),
        w.dev(Role::BidManager),
        w.dev(Role::DepartmentLead),
        w.dev(Role::DepartmentLead),
    );
    let puppet = w.dev(Role::DepartmentLead);
    let c = w.create(&bm, &a1, (&l1, &l2));
    let keep = w.seq(&a1, &[c], None, checkpoint(), 1);
    let body = w.doc(9);
    let planted = w.ev(&puppet, &[keep], None, body, 2);
    let body = w.doc(10);
    let honest = w.ev(&l1, &[planted], None, body, 3);
    w.seq(&a1, &[honest], Some(keep), checkpoint(), 4);
    let t = w.draft(&a2, &w.all().into_iter().collect(), take_over_removing(&a1, Some(keep), &[&puppet]), 5).unwrap();
    w.set_attested(t);
    let fold = w.fold(w.all());
    assert_eq!(fold.sequencer, Some(a2.device_id));
    assert_eq!(verdict(&fold, planted), "X");
    assert_eq!(verdict(&fold, honest), "A", "a member's document built on it stays");
    assert!(!fold.reports.order_invalid.contains(&t), "the take-over's order is its batch");
}

/// P1 with F2: the thief hands the role to a puppet Authority and a puppet member writes; the
/// take-over from the puppet cuts back to `keep` and removes the member it names as well.
#[test]
fn p1_a_cut_back_removes_the_puppet_member_it_names_as_well() {
    let mut w = Mini::new();
    let (a1, a2, bm, l1, l2) = (
        w.dev(Role::Authority),
        w.dev(Role::Authority),
        w.dev(Role::BidManager),
        w.dev(Role::DepartmentLead),
        w.dev(Role::DepartmentLead),
    );
    let (puppet, member) = (w.dev(Role::Authority), w.dev(Role::DepartmentLead));
    let c = w.create(&bm, &a1, (&l1, &l2));
    let keep = w.seq(&a1, &[c], None, checkpoint(), 1);
    let ho = w.seq(&a1, &[keep], Some(keep), hand_over(&puppet), 2);
    let body = w.doc(4);
    let planted = w.ev(&member, &[ho], None, body, 3);
    let p = w.seq(&puppet, &[planted], None, checkpoint(), 4);
    let t =
        w.write(&a2, &[p], None, take_over_removing(&puppet, Some(keep), &[&a1, &member]), 5, false, true, |_| true);
    let fold = w.fold(w.all());
    assert_eq!(fold.spine, vec![c, keep, t], "the cut back");
    assert_eq!(verdict(&fold, planted), "X");
    for gone in [a1, puppet, member] {
        assert!(fold.state.removed_devices.contains(&gone.device_id));
    }
}

/// H1, admitted (ADR-0044): the thief hands the role to another Authority device after the
/// loss. The take-over from the sequencer of the successor's view, keeping the stolen PC's last
/// event before the loss, removes every device that held the role after it, that one too, with
/// what it wrote after `keep`.
#[test]
fn h1_admitted_a_cut_back_removes_an_authority_device_the_thief_handed_the_role_to() {
    let mut w = Mini::new();
    let (a1, a2, a3, bm, l1, l2) = (
        w.dev(Role::Authority),
        w.dev(Role::Authority),
        w.dev(Role::Authority),
        w.dev(Role::BidManager),
        w.dev(Role::DepartmentLead),
        w.dev(Role::DepartmentLead),
    );
    let c = w.create(&bm, &a1, (&l1, &l2));
    let keep = w.seq(&a1, &[c], None, checkpoint(), 1);
    let body = w.doc(3);
    let honest_doc = w.ev(&a3, &[keep], None, body, 2);
    let ho = w.seq(&a1, &[honest_doc], Some(keep), hand_over(&a3), 3);
    let a3_spine = w.seq(&a3, &[ho], Some(honest_doc), checkpoint(), 4);
    assert_eq!(verdict(&w.fold(w.all()), honest_doc), "A");
    w.write(&a2, &[a3_spine], None, take_over(&a3, Some(keep)), 5, false, true, |_| true);
    let fold = w.fold(w.all());
    assert_eq!(fold.sequencer, Some(a2.device_id), "the take-over counts");
    assert!(fold.state.removed_devices.contains(&a3.device_id), "admitted: every holder after keep leaves");
    assert_eq!(verdict(&fold, honest_doc), "X", "admitted: with what it wrote after keep");
}

/// K1 in the fold: a take-over cut the thief's rotation to epoch 2, so the tender's epoch is 1
/// again. The successor's rotation may not name 2 again, and may skip to 3.
#[test]
fn k1_a_rotation_never_names_the_epoch_of_a_rotation_the_take_over_cut() {
    let mut w = Mini::new();
    let (a1, a2, bm, l1, l2) = (
        w.dev(Role::Authority),
        w.dev(Role::Authority),
        w.dev(Role::BidManager),
        w.dev(Role::DepartmentLead),
        w.dev(Role::DepartmentLead),
    );
    let c = w.create(&bm, &a1, (&l1, &l2));
    let keep = w.seq(&a1, &[c], None, checkpoint(), 1);
    let cut = w.seq(&a1, &[keep], Some(keep), rotate(2, &[]), 2);
    let t = w.write(&a2, &[cut], None, take_over(&a1, Some(keep)), 3, false, true, |_| true);
    let held = w.fold(w.all());
    assert_eq!(held.next_epoch(|_| false), Some(3), "the honest software skips the cut epoch");
    assert_eq!(
        held.draft(w.workpack_id(), &a2, Mini::at(4), kotev_domain::ids::Salt::from_bytes([1; 16]), rotate(2, &[&a1])),
        Err(kotev_domain::DomainError::WrongKeyEpoch),
        "and its draft refuses the cut one"
    );
    let again = w.seq(&a2, &[t], Some(t), rotate(2, &[&a1]), 4);
    let fresh = w.seq(&a2, &[again], Some(again), rotate(3, &[&a1]), 5);
    let fold = w.fold(w.all());
    assert!(fold.removed.contains(&cut));
    assert_eq!(verdict(&fold, again), "R:WrongKeyEpoch", "two rotations would name epoch 2");
    assert_eq!(verdict(&fold, fresh), "A");
    assert_eq!(fold.state.tender.map(|t| t.key_epoch), Some(3));
}
