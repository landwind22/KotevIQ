//! The fold against a modified client: a key holder, or whoever holds a removed or stolen PC,
//! signs events with any sequence number, clock value and parents it likes. Each test is one
//! attack an independent review ran against the fold, turned into the rule that stops it
//! (ADR-0024).
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

use std::collections::{BTreeMap, BTreeSet};

use kotev_domain::DomainError;
use kotev_domain::event::{
    CriticalFlagSet, CutOff, DeadlineConfirmed, Draft, EventBody, EventPayload, KeyEpochRotated, OutcomeRecorded,
    RequirementsExtracted, ShredReason, Superseded, TenderShredRequested,
};
use kotev_domain::hlc::Hlc;
use kotev_domain::ids::{DeviceId, EventId};
use kotev_domain::org::Actor;
use kotev_domain::state::Fold;
use kotev_domain::tender::{DocKind, Outcome, Supersession, TenderStatus};
use kotev_domain::time::Deadline;
use kotev_testkit::fixtures::{self, id, text, ts, tz};
use kotev_testkit::{ReqSpec, World};

fn flag(critical: bool) -> EventBody {
    EventBody::CriticalFlagSet(CriticalFlagSet { critical })
}

/// An event exactly as a modified client signs it: any number, clock value and parents.
/// It is added to the world's events as if it had arrived from the Work Pack.
fn forge(w: &mut World, actor: Actor, seq: u64, hlc: Hlc, parents: Vec<EventId>, body: EventBody) -> EventId {
    let event = w.forge(actor, seq, hlc, parents, body);
    let event_id = event.meta.event_id;
    w.events.push(event);
    event_id
}

fn refusals(fold: &Fold) -> Vec<(EventId, DomainError)> {
    fold.rejected.iter().map(|r| (r.event_id, r.reason.clone())).collect()
}

fn next_seq(w: &World, device_id: DeviceId) -> u64 {
    w.fold().seqs.get(&device_id).copied().unwrap_or(0) + 1
}

fn heads(w: &World) -> Vec<EventId> {
    w.fold().heads.into_iter().collect()
}

/// A clock value a little after the tender was created, before every later event.
fn just_after_creation(w: &World) -> Hlc {
    Hlc::new(w.events[0].payload.hlc.wall_ms(), 1)
}

fn after_everything(w: &World) -> Hlc {
    Hlc::new(w.events.iter().map(|e| e.payload.hlc.wall_ms()).max().unwrap() + 1_000, 0)
}

fn in_any_arrival_order(w: &World) -> Fold {
    let fold = w.fold();
    assert_eq!(Fold::of(&w.roster, w.events.iter().rev()), fold, "the fold depends on the arrival order");
    fold
}

#[test]
fn a_a_pc_cannot_slip_an_event_in_before_its_own_earlier_ones() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let authority = w.actor(w.authority);
    let own_first = w.events.iter().find(|e| e.meta.device_id == authority.device_id).unwrap().payload.hlc;
    let created = w.events[0].meta.event_id;

    let back_dated = just_after_creation(&w);
    assert!(back_dated < own_first);
    let seq = next_seq(&w, authority.device_id);
    let slipped_in = forge(&mut w, authority, seq, back_dated, vec![created], flag(true));

    let fold = in_any_arrival_order(&w);
    assert_eq!(fold.pending, [slipped_in], "it waits for the PC's earlier events, which sort after it");
    assert!(!fold.applied.contains(&slipped_in));
    assert!(!fold.state.tender.unwrap().critical);
}

#[test]
fn a_of_two_events_with_one_pc_and_number_only_the_first_in_the_order_applies() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let hse = w.actor(w.hse_lead);
    let first = w.publish(w.hse_lead, w.hse_section);
    let original = w.events.last().unwrap().clone();

    let mut second_version = w.version_body(w.hse_section);
    (second_version.seq, second_version.parent_version_id) = (1, None);
    let later = Hlc::new(original.payload.hlc.wall_ms() + 500, 0);
    let duplicate = forge(
        &mut w,
        hse,
        original.payload.seq,
        later,
        original.payload.prev_event_ids.clone(),
        EventBody::SectionVersionPublished(second_version),
    );

    let fold = in_any_arrival_order(&w);
    assert_eq!(refusals(&fold), [(duplicate, DomainError::SequenceReused)]);
    let versions: Vec<_> = fold.state.sections[&w.hse_section].versions.iter().map(|v| v.version_id).collect();
    assert_eq!(versions, [first]);
    assert_eq!(fold.seqs[&hse.device_id], original.payload.seq);
}

#[test]
fn a_an_event_another_pc_has_built_on_is_not_displaced_by_a_back_dated_event_with_its_number() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let honest = w.fold();
    let creator = w.actor(w.bid_manager);

    // The creator's modified client signs its first number again, dated before the tender
    // existed. Applied first, it would take the place of the creation event itself.
    let forged = forge(&mut w, creator, 1, Hlc::new(1, 0), Vec::new(), flag(true));

    let fold = in_any_arrival_order(&w);
    assert_eq!(refusals(&fold), [(forged, DomainError::SequenceReused)]);
    assert_eq!((&fold.state, &fold.applied), (&honest.state, &honest.applied), "the tender stands as it was");
}

#[test]
fn b_a_removed_pc_cannot_displace_its_own_earlier_event_by_signing_its_number_again() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let lost = w.replace_device(w.authority, id(199));
    let rotation = w.rotation(2, [lost.device_id]);
    assert_eq!(rotation.cut_offs[0].last_seq, 1, "the lost PC confirmed the deadline, and nothing else");
    w.write(w.authority, EventBody::KeyEpochRotated(rotation));
    let honest = w.fold();
    let created = w.events[0].meta.event_id;

    // Number 1 is within the cut-off. Dated first, the forged event would stand in for the
    // deadline confirmation, and the tender would never have opened.
    let back_dated = just_after_creation(&w);
    let forged = forge(&mut w, lost, 1, back_dated, vec![created], flag(true));

    let fold = in_any_arrival_order(&w);
    assert_eq!(refusals(&fold), [(forged, DomainError::NotAllowed)], "the rotation had never seen it");
    assert_eq!((&fold.state, &fold.applied), (&honest.state, &honest.applied));
    assert_eq!(fold.state.tender.unwrap().status, TenderStatus::Open);
}

#[test]
fn b_a_removed_pc_cannot_fill_the_number_of_an_event_of_its_own_that_was_refused() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let finance = w.actor(w.finance_lead);
    let published = w.publish(w.finance_lead, w.finance_section);
    let first = w.events.last().unwrap().clone();
    // Its second event broke a role rule. Every PC refused it, and it used up number 2.
    let (parents, at) = (heads(&w), after_everything(&w));
    let refused = forge(&mut w, finance, 2, at, parents, flag(true));
    let rotation = w.rotation(2, [finance.device_id]);
    assert_eq!(rotation.cut_offs[0].last_seq, 2);
    w.write(w.authority, EventBody::KeyEpochRotated(rotation));

    // After its removal the PC signs number 2 again: a version the rules would allow, dated
    // right after its first.
    let mut version = w.version_body(w.finance_section);
    version.version_id = fixtures::version(9_001);
    let at = Hlc::new(first.payload.hlc.wall_ms(), 1);
    let forged = forge(&mut w, finance, 2, at, vec![first.meta.event_id], EventBody::SectionVersionPublished(version));

    let fold = in_any_arrival_order(&w);
    assert_eq!(refusals(&fold), [(forged, DomainError::NotAllowed), (refused, DomainError::NotAllowed)]);
    let versions: Vec<_> = fold.state.sections[&w.finance_section].versions.iter().map(|v| v.version_id).collect();
    assert_eq!(versions, [published], "a removed PC writes nothing new");
}

#[test]
fn b_a_removed_pc_cannot_back_date_an_event_before_its_own_earlier_ones() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let lost = w.replace_device(w.authority, id(199));
    let rotation = w.rotation(2, [lost.device_id]);
    w.write(w.authority, EventBody::KeyEpochRotated(rotation));
    let created = w.events[0].meta.event_id;

    let back_dated = just_after_creation(&w);
    let seq = next_seq(&w, lost.device_id);
    let forged = forge(&mut w, lost, seq, back_dated, vec![created], flag(true));

    let fold = in_any_arrival_order(&w);
    assert_eq!(refusals(&fold), [(forged, DomainError::NotAllowed)]);
    assert!(!fold.state.tender.unwrap().critical);
}

#[test]
fn b_once_its_successor_has_rotated_a_lost_authority_pc_cannot_back_date_a_withdraw_and_shred_or_a_rotation() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let hse_pc = w.device(w.hse_lead);
    let lost = w.replace_device(w.authority, id(199));
    let successor = w.device(w.authority);
    let before_the_rotation = w.events.last().unwrap().payload.hlc.wall_ms();
    let rotation = w.rotation(2, [lost.device_id]);
    let cut_off = rotation.cut_offs[0].last_seq;
    w.write(w.authority, EventBody::KeyEpochRotated(rotation));

    // The thief holds the old key and dates everything just before the rotation that removes it.
    let ousting = KeyEpochRotated {
        new_epoch: 2,
        cut_offs: vec![CutOff { device_id: successor, last_seq: 0 }, CutOff { device_id: hse_pc, last_seq: 0 }],
    };
    let forged = [
        EventBody::KeyEpochRotated(ousting),
        EventBody::OutcomeRecorded(OutcomeRecorded { outcome: Outcome::Withdrawn, retention_days: 0 }),
        EventBody::TenderShredRequested(TenderShredRequested { reason: ShredReason::ClientRequested }),
    ];
    let mut forged_ids = Vec::new();
    for (n, body) in (1u16..).zip(forged) {
        let at = Hlc::new(before_the_rotation, 60_000 + n);
        forged_ids.push(forge(&mut w, lost, cut_off + u64::from(n), at, Vec::new(), body));
    }

    let fold = in_any_arrival_order(&w);
    let expected: Vec<_> = forged_ids.iter().map(|event_id| (*event_id, DomainError::NotAllowed)).collect();
    assert_eq!(refusals(&fold), expected);
    let tender = fold.state.tender.clone().unwrap();
    assert_eq!((tender.status, tender.key_epoch), (TenderStatus::Open, 2), "neither withdrawn nor shredded");
    assert_eq!(fold.state.removed_devices, BTreeMap::from([(lost.device_id, cut_off)]), "only the lost PC is out");
    w.write(w.authority, flag(true));
    w.publish(w.hse_lead, w.hse_section);
}

#[test]
fn b_what_a_lost_authority_pc_rotated_while_it_held_the_key_still_applies_in_a_replay() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let published = w.publish(w.finance_lead, w.finance_section);
    let finance_pc = w.device(w.finance_lead);
    let first_rotation = w.rotation(2, [finance_pc]);
    let rotated_by_the_old_pc = w.write(w.authority, EventBody::KeyEpochRotated(first_rotation));

    let lost = w.replace_device(w.authority, id(199));
    let second_rotation = w.rotation(3, [lost.device_id]);
    let lost_cut_off = second_rotation.cut_offs[0].last_seq;
    w.write(w.authority, EventBody::KeyEpochRotated(second_rotation));
    let finance = w.roster.author(w.finance_lead, finance_pc).unwrap();
    let back_dated = just_after_creation(&w);
    let late = forge(&mut w, finance, 2, back_dated, Vec::new(), flag(true));

    let fold = in_any_arrival_order(&w);
    assert!(fold.applied.contains(&rotated_by_the_old_pc), "the earlier Authority PC's rotation");
    assert_eq!(refusals(&fold), [(late, DomainError::NotAllowed)], "and the removal it declared");
    assert_eq!(fold.state.removed_devices, BTreeMap::from([(finance_pc, 1), (lost.device_id, lost_cut_off)]));
    assert_eq!(fold.state.tender.unwrap().key_epoch, 3);
    let versions: Vec<_> = fold.state.sections[&w.finance_section].versions.iter().map(|v| v.version_id).collect();
    assert_eq!(versions, [published], "what the removed PC wrote up to its cut-off stays");
}

#[test]
fn b_until_its_successor_rotates_a_lost_authority_pc_still_writes_and_that_rotation_closes_the_window() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let lost = w.replace_device(w.authority, id(199));
    let successor = w.device(w.authority);

    // Nothing in the stream has removed the lost PC yet, so the fold cannot tell it from the Authority.
    let ousting = KeyEpochRotated { new_epoch: 2, cut_offs: vec![CutOff { device_id: successor, last_seq: 0 }] };
    let in_the_window =
        [w.try_write_as(lost, flag(true)).unwrap(), w.try_write_as(lost, EventBody::KeyEpochRotated(ousting)).unwrap()];
    let open = w.fold();
    assert!(in_the_window.iter().all(|event_id| open.applied.contains(event_id)));
    assert_eq!(open.state.removed_devices, BTreeMap::new(), "an earlier Authority PC never cuts off the active one");

    let rotation = w.rotation(3, [lost.device_id]);
    let cut_off = rotation.cut_offs[0].last_seq;
    w.write(w.authority, EventBody::KeyEpochRotated(rotation));
    let parents = heads(&w);
    let after = forge(&mut w, lost, cut_off + 1, Hlc::new(1, 0), parents, flag(false));

    let fold = in_any_arrival_order(&w);
    assert_eq!(refusals(&fold), [(after, DomainError::NotAllowed)], "the window is closed");
    assert!(fold.state.tender.unwrap().critical, "what it wrote inside the window stands");
}

#[test]
fn b_a_pc_an_earlier_authority_removed_cannot_undo_that_after_the_authority_pc_changed_again() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    w.publish(w.hse_lead, w.hse_section);
    let hse_pc = w.device(w.hse_lead);
    let first = w.replace_device(w.authority, id(199));
    let rotation = w.rotation(2, [first.device_id]);
    let first_cut_off = rotation.cut_offs[0].last_seq;
    w.write(w.authority, EventBody::KeyEpochRotated(rotation));
    let second = w.replace_device(w.authority, id(299));
    let rotation = w.rotation(3, [second.device_id]);
    let second_cut_off = rotation.cut_offs[0].last_seq;
    w.write(w.authority, EventBody::KeyEpochRotated(rotation));
    let honest = w.fold();

    // The first PC's thief cuts off the PC that removed it, and a lead, dated before everything.
    let undo = KeyEpochRotated {
        new_epoch: 2,
        cut_offs: vec![CutOff { device_id: second.device_id, last_seq: 0 }, CutOff { device_id: hse_pc, last_seq: 0 }],
    };
    let back_dated = just_after_creation(&w);
    let forged = forge(&mut w, first, first_cut_off + 1, back_dated, Vec::new(), EventBody::KeyEpochRotated(undo));

    let fold = in_any_arrival_order(&w);
    assert_eq!(refusals(&fold), [(forged, DomainError::NotAllowed)]);
    assert_eq!(
        fold.state.removed_devices,
        BTreeMap::from([(first.device_id, first_cut_off), (second.device_id, second_cut_off)])
    );
    assert_eq!((&fold.state, &fold.applied), (&honest.state, &honest.applied), "nothing anyone wrote is undone");
}

#[test]
fn b_a_cut_off_the_active_authority_declared_is_not_lowered_by_an_earlier_authority_pc() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let published = w.publish(w.finance_lead, w.finance_section);
    let finance_pc = w.device(w.finance_lead);
    let lost = w.replace_device(w.authority, id(199));

    // Inside the window the lost PC cuts the finance lead's PC off at nothing.
    let wipe = KeyEpochRotated { new_epoch: 2, cut_offs: vec![CutOff { device_id: finance_pc, last_seq: 0 }] };
    w.try_write_as(lost, EventBody::KeyEpochRotated(wipe)).unwrap();
    assert!(w.state().sections[&w.finance_section].versions.is_empty(), "inside the window that counts");

    // The successor removes both PCs and names the finance lead's one event as accepted.
    let lost_cut_off = w.fold().seqs[&lost.device_id];
    let cut = |device_id, last_seq| CutOff { device_id, last_seq };
    let rotation =
        KeyEpochRotated { new_epoch: 3, cut_offs: vec![cut(lost.device_id, lost_cut_off), cut(finance_pc, 1)] };
    w.write(w.authority, EventBody::KeyEpochRotated(rotation));

    let fold = in_any_arrival_order(&w);
    assert_eq!(fold.state.removed_devices, BTreeMap::from([(finance_pc, 1), (lost.device_id, lost_cut_off)]));
    let versions: Vec<_> = fold.state.sections[&w.finance_section].versions.iter().map(|v| v.version_id).collect();
    assert_eq!(versions, [published], "the active Authority's word is settled first and stands");
}

#[test]
fn b_a_rotation_from_a_key_that_is_not_the_authority_removes_no_one() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    w.publish(w.hse_lead, w.hse_section);
    let honest = w.fold();
    let bid_manager = w.actor(w.bid_manager);
    let ousting =
        KeyEpochRotated { new_epoch: 2, cut_offs: vec![CutOff { device_id: w.device(w.hse_lead), last_seq: 0 }] };
    let parents = heads(&w);
    let seq = next_seq(&w, bid_manager.device_id);
    let at = after_everything(&w);
    let forged = forge(&mut w, bid_manager, seq, at, parents, EventBody::KeyEpochRotated(ousting));

    let fold = in_any_arrival_order(&w);
    assert_eq!(refusals(&fold), [(forged, DomainError::NotAllowed)]);
    assert_eq!(fold.state, honest.state);
}

#[test]
fn d_a_refused_event_with_the_largest_clock_value_holds_no_later_event_back() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let removed = w.actor(w.finance_lead);
    let rotation = w.rotation(2, [removed.device_id]);
    w.write(w.authority, EventBody::KeyEpochRotated(rotation));
    let latest = Hlc::new(u64::MAX, u16::MAX);

    // One from a removed PC, and one a role rule refuses from a PC that is still a member.
    let member = w.actor(w.bid_manager);
    let (parents, seq) = (heads(&w), next_seq(&w, member.device_id));
    let poison = [
        forge(&mut w, member, seq, latest, parents.clone(), flag(false)),
        forge(&mut w, removed, 1, latest, parents, flag(false)),
    ];
    let poisoned = w.fold();
    assert_eq!(refusals(&poisoned), poison.map(|event_id| (event_id, DomainError::NotAllowed)));
    assert!(poisoned.clock < latest && poison.iter().all(|event_id| !poisoned.heads.contains(event_id)));

    let flagged = w.write(w.authority, flag(true));
    let rotated = w.write(w.authority, EventBody::KeyEpochRotated(KeyEpochRotated { new_epoch: 3, cut_offs: vec![] }));
    let published = w.publish(w.hse_lead, w.hse_section);

    let fold = in_any_arrival_order(&w);
    assert_eq!(fold.pending, [] as [EventId; 0], "nothing waits behind the refused events");
    assert!(fold.applied.contains(&flagged) && fold.applied.contains(&rotated));
    let tender = fold.state.tender.clone().unwrap();
    assert!(tender.critical && tender.key_epoch == 3);
    assert_eq!(fold.state.sections[&w.hse_section].versions[0].version_id, published);
}

#[test]
fn d_a_pending_event_with_the_largest_clock_value_holds_no_later_event_back() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let member = w.actor(w.finance_lead);
    let parents = heads(&w);
    let version = w.version_body(w.finance_section);
    let gap = next_seq(&w, member.device_id) + 5;
    let stuck =
        forge(&mut w, member, gap, Hlc::new(u64::MAX, u16::MAX), parents, EventBody::SectionVersionPublished(version));
    assert_eq!(w.fold().pending, [stuck]);

    let flagged = w.write(w.authority, flag(true));
    let fold = in_any_arrival_order(&w);
    assert_eq!(fold.pending, [stuck], "only the event with the gap before it");
    assert!(fold.applied.contains(&flagged) && fold.state.tender.unwrap().critical);
}

#[test]
fn d_writing_stops_with_an_error_when_no_later_clock_value_exists() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let member = w.actor(w.hse_lead);
    let parents = heads(&w);
    let version = w.version_body(w.hse_section);
    let seq = next_seq(&w, member.device_id);
    let applied =
        forge(&mut w, member, seq, Hlc::new(u64::MAX, u16::MAX), parents, EventBody::SectionVersionPublished(version));
    assert!(w.fold().applied.contains(&applied), "a store that let this in has no later clock value left");

    assert_eq!(w.try_write(w.authority, flag(true)), Err(DomainError::ClockExhausted));
}

#[test]
fn e_only_those_who_run_the_bid_take_a_requirement_off_the_list_and_only_for_an_addendum() {
    let (mut w, reqs) = World::open_tender(|w| vec![ReqSpec::pass_fail(w.hse_section)]);
    let gate = BTreeSet::from([reqs[0]]);
    let main_doc = w.state().requirements[&reqs[0]].doc_id;
    let addendum = w.add_document(DocKind::Addendum { addendum_no: 1 }, 4);
    let withdraw = |doc_id| {
        EventBody::RequirementsExtracted(RequirementsExtracted {
            doc_id,
            requirements: Vec::new(),
            superseded: vec![Superseded { req_id: reqs[0], by: Supersession::Withdrawn }],
        })
    };

    for lead in [w.finance_lead, w.hse_lead] {
        for doc_id in [main_doc, addendum] {
            assert_eq!(w.try_write(lead, withdraw(doc_id)), Err(DomainError::NotAllowed), "a department lead");
        }
    }
    for key in [w.bid_manager, w.authority] {
        assert_eq!(w.try_write(key, withdraw(main_doc)), Err(DomainError::AddendumRequired), "not an addendum");
    }
    let today = w.state().today(w.now);
    assert_eq!(w.state().blocking_gaps(today), gate, "the pass/fail requirement still blocks the gate");

    // FR-01: any key holder still adds requirements from any document.
    let added = w.new_requirement(ReqSpec::weighted(w.finance_section, 1_000));
    let extraction = RequirementsExtracted { doc_id: main_doc, requirements: vec![added], superseded: Vec::new() };
    w.write(w.finance_lead, EventBody::RequirementsExtracted(extraction));

    w.write(w.bid_manager, withdraw(addendum));
    assert_eq!(w.state().requirements[&reqs[0]].superseded, Some(Supersession::Withdrawn));
}

#[test]
fn e_the_authority_withdraws_a_requirement_with_an_addendum() {
    let (mut w, reqs) = World::open_tender(|w| vec![ReqSpec::pass_fail(w.hse_section)]);
    let addendum = w.add_document(DocKind::Addendum { addendum_no: 1 }, 4);
    let withdrawal = RequirementsExtracted {
        doc_id: addendum,
        requirements: Vec::new(),
        superseded: vec![Superseded { req_id: reqs[0], by: Supersession::Withdrawn }],
    };
    w.write(w.authority, EventBody::RequirementsExtracted(withdrawal));
    let today = w.state().today(w.now);
    assert_eq!(w.state().blocking_gaps(today), BTreeSet::new());
}

/// F3 (independent review). The thief of a lost Authority PC signs a second deadline
/// confirmation, three weeks later, to stand where the one its removal had seen stood. A name
/// is the hash of what it names, so the copy is another event under another name: the
/// removal, which keeps the first by its name, refuses it, and a PC served the copy in the
/// first one's place never shows the copy's deadline.
#[test]
fn f3_a_removed_pcs_copy_of_an_event_is_another_event_and_its_removal_refuses_it() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let lost = w.replace_device(w.authority, id(199));
    let rotation = w.rotation(2, [lost.device_id]);
    w.write(w.authority, EventBody::KeyEpochRotated(rotation));
    let honest = w.fold();
    let at = |e: &kotev_domain::event::RecordedEvent| {
        e.meta.device_id == lost.device_id && matches!(e.payload.body, EventBody::DeadlineConfirmed(_))
    };
    let original = w.events.iter().position(at).unwrap();

    let first = w.events[original].clone();
    let three_weeks_late = Deadline { at: ts("2027-03-31T15:00:00Z"), tz: tz("Africa/Lagos") };
    let body = EventBody::DeadlineConfirmed(DeadlineConfirmed {
        deadline: three_weeks_late.clone(),
        submission_method: text("electronicSubmission"),
    });
    let copy = w.name(Draft {
        workpack_id: first.meta.workpack_id,
        key_epoch: first.meta.key_epoch,
        device_id: first.meta.device_id,
        payload: EventPayload { body, ..first.payload.clone() },
    });
    assert_ne!(copy.meta.event_id, first.meta.event_id, "one name, one content");

    let mut late_pc = w.clone();
    late_pc.events[original] = copy.clone();
    let late = late_pc.fold();
    let refused: Vec<_> = late.rejected.iter().map(|r| (r.event_id, r.reason.clone())).collect();
    assert_eq!(refused, [(copy.meta.event_id, DomainError::NotAllowed)], "the removal had not seen this name");
    let shown = late.state.tender.as_ref().and_then(|t| t.confirmed.as_ref()).map(|c| c.deadline.clone());
    assert_ne!(shown, Some(three_weeks_late), "the copy never stands");

    late_pc.events.push(first);
    assert_eq!(late_pc.fold().state, honest.state, "once the original arrives, every PC agrees");
}
