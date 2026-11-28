//! Properties of the event fold: every PC converges on the same state, a refused event
//! changes nothing, and the tender invariants hold after any sequence of events.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

use std::collections::{BTreeMap, BTreeSet};

use kotev_domain::DomainError;
use kotev_domain::event::{
    ApprovalReleased, CriticalFlagSet, CutOff, DeadlineChanged, DeadlineConfirmed, DocumentAdded, Draft, EventBody,
    EventPayload, ImportedForPolish, KeyEpochRotated, ManifestEntry, ManifestPublished, MilestoneSet,
    MissingItemOpened, MissingItemRequested, MissingItemResolved, MissingItemWaived, NewRequirement, OutcomeRecorded,
    RecordedEvent, RequirementOverridden, RequirementReassigned, RequirementsExtracted, ReviewDecided, SectionSeed,
    SectionVersionPublished, ShredReason, Superseded, TenderCreated, TenderShredRequested, TenderSubmitted,
};
use kotev_domain::hlc::Hlc;
use kotev_domain::ids::{
    ApprovalId, DeadlineChangeId, DeviceId, DocId, EventId, KeyId, MilestoneId, MissingItemId, ReqId, Salt, SectionId,
    Uuid7, VersionId, WorkpackId,
};
use kotev_domain::org::{Actor, Department, Role};
use kotev_domain::state::{Fold, Rejection, TenderState};
use kotev_domain::tender::{
    Confidence, DocKind, Outcome, OutputFile, OutputKind, PageNo, ReadabilityReport, RequirementKind,
    RequirementStatus, ReviewDecision, Supersession, TenderStatus, Weight,
};
use kotev_domain::time::{Deadline, UtcMillis};
use kotev_testkit::fixtures::{self, event, evidence, id, sha, text, ts, tz};
use kotev_testkit::{ReqSpec, World};
use proptest::prelude::*;
use proptest::sample::subsequence;

/// The Work Pack the rule-level properties apply their events in.
const WP: WorkpackId = fixtures::workpack(1);

/// A realistic history: two owners answer, the Authority polishes, a review sends it back.
fn history() -> World {
    let (mut w, reqs) =
        World::open_tender(|w| vec![ReqSpec::pass_fail(w.hse_section), ReqSpec::weighted(w.finance_section, 2_000)]);
    w.answer(w.hse_lead, w.hse_section, vec![World::entry(reqs[0], RequirementStatus::Met, vec![evidence(1, None)])])
        .unwrap();
    w.answer(w.finance_lead, w.finance_section, vec![World::entry(reqs[1], RequirementStatus::PartlyMet, vec![])])
        .unwrap();
    w.import_for_polish();
    let approval = w.approval_body(BTreeSet::new());
    let approval_id = approval.approval_id;
    w.write(w.authority, EventBody::ApprovalReleased(approval));
    let review = ReviewDecided { approval_id, section_id: w.hse_section, decision: ReviewDecision::Corrected };
    w.write(w.hse_lead, EventBody::ReviewDecided(review));
    w.publish(w.hse_lead, w.hse_section);
    w
}

#[test]
fn two_owners_writing_offline_converge_whichever_arrives_first() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let hse = w.version_body(w.hse_section);
    let fin = w.version_body(w.finance_section);
    let a = w.draft(w.hse_lead, EventBody::SectionVersionPublished(hse)).unwrap();
    let b = w.draft(w.finance_lead, EventBody::SectionVersionPublished(fin)).unwrap();
    assert_eq!(a.payload.prev_event_ids, b.payload.prev_event_ids, "neither had seen the other");

    let base = w.events.clone();
    let hse_first = Fold::of(&w.roster, base.iter().chain([&a, &b]));
    let fin_first = Fold::of(&w.roster, base.iter().chain([&b, &a]));
    assert_eq!(hse_first, fin_first);
    assert_eq!(hse_first.heads, BTreeSet::from([a.meta.event_id, b.meta.event_id]));
    assert_eq!(hse_first.rejected, [] as [kotev_domain::state::Rejection; 0]);
    assert_eq!(hse_first.state.sections.values().filter(|s| s.versions.len() == 1).count(), 2);
}

#[test]
fn an_event_waits_until_its_parents_arrive() {
    let w = history();
    let (last, earlier) = w.events.split_last().unwrap();
    let (parent, rest) = earlier.split_last().unwrap();

    let without_parent = Fold::of(&w.roster, rest.iter().chain([last]));
    assert_eq!(without_parent.pending, [last.meta.event_id]);
    assert!(!without_parent.applied.contains(&last.meta.event_id));
    assert_eq!(without_parent.state, Fold::of(&w.roster, rest).state);
    assert_eq!(without_parent.clock, Fold::of(&w.roster, rest).clock, "a pending event does not move the clock");

    let complete = Fold::of(&w.roster, rest.iter().chain([last, parent]));
    assert_eq!(complete.pending, [] as [kotev_domain::ids::EventId; 0]);
    assert_eq!(complete, w.fold());
}

#[test]
fn c_08_a_device_cannot_reuse_a_clock_value() {
    let w = history();
    let original = w.events.last().unwrap();
    let mut replay: RecordedEvent = original.clone();
    replay.meta.event_id = event(9_999_999);
    replay.payload.seq += 1;
    replay.payload.body = EventBody::CriticalFlagSet(CriticalFlagSet { critical: true });

    let fold = Fold::of(&w.roster, w.events.iter().chain([&replay]));
    let refused: Vec<_> = fold.rejected.iter().map(|r| r.reason.clone()).collect();
    assert_eq!(refused, [DomainError::ClockNotIncreasing]);
    assert_eq!(fold.applied.len(), w.events.len());
}

#[test]
fn an_event_from_an_unregistered_pc_is_refused() {
    let mut w = history();
    let mut forged = w.draft(w.authority, EventBody::CriticalFlagSet(CriticalFlagSet { critical: true })).unwrap();
    forged.meta.device_id = w.device(w.hse_lead);
    forged.payload.seq = w.fold().seqs[&forged.meta.device_id] + 1;

    let fold = Fold::of(&w.roster, w.events.iter().chain([&forged]));
    let refused: Vec<_> = fold.rejected.iter().map(|r| (r.event_id, r.reason.clone())).collect();
    assert_eq!(refused, [(forged.meta.event_id, DomainError::UnknownAuthor)]);
    assert!(!fold.state.tender.unwrap().critical);
}

#[test]
fn a_locally_written_event_sorts_after_everything_its_author_had_seen() {
    let w = history();
    for (earlier, later) in w.events.iter().zip(w.events.iter().skip(1)) {
        assert!(later.payload.hlc > earlier.payload.hlc);
    }
}

/// Key, PC and role. The finance lead's key has a second PC, the successor's (UC-16), so
/// random sequences keep writing on a key after a rotation removes its first PC.
const ACTORS: [(u64, u64, Role); 5] = [
    (1, 101, Role::Authority),
    (2, 102, Role::BidManager),
    (3, 103, Role::DepartmentLead),
    (4, 104, Role::DepartmentLead),
    (4, 204, Role::DepartmentLead),
];

fn actor() -> impl Strategy<Value = Actor> {
    (0usize..ACTORS.len()).prop_map(|i| {
        let (key, device, role) = ACTORS[i];
        Actor { key_id: id(key), device_id: id(device), role }
    })
}

/// UC-16 as a history. The finance lead publishes from the old PC. The Authority hands the
/// key to a successor's PC and removes the old one in a rotation. The old PC, which has not
/// seen that, publishes once more. Then the successor publishes on the same key.
/// Returns the world, the old PC's late event and the two versions that stand.
fn handover() -> (World, EventId, [VersionId; 2]) {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let from_old_pc = w.publish(w.finance_lead, w.finance_section);
    let mut offline = w.clone();
    let old_pc = w.replace_device(w.finance_lead, id(204));
    let rotation = w.rotation(2, [old_pc.device_id]);
    w.write(w.authority, EventBody::KeyEpochRotated(rotation));

    let body = EventBody::SectionVersionPublished(w.version_body(w.finance_section));
    offline.now = w.now;
    let late = offline.draft_as(old_pc, body).expect("the old PC's own view still allows it");
    let late_id = late.meta.event_id;
    w.events.push(late);
    w.now = UtcMillis::new(w.now.get() + 1_000).unwrap();

    let from_successor = w.publish(w.finance_lead, w.finance_section);
    (w, late_id, [from_old_pc, from_successor])
}

#[test]
fn uc_16_everything_a_pc_wrote_before_its_removal_stays_applied_and_its_later_event_is_refused() {
    let (w, late, versions) = handover();
    let fold = w.fold();

    let refused: Vec<_> = fold.rejected.iter().map(|r| (r.event_id, r.reason.clone())).collect();
    assert_eq!(refused, [(late, DomainError::NotAllowed)], "only the removed PC's later event");
    assert_eq!(fold.applied.len(), w.events.len() - 1);
    assert_eq!(fold.pending, [] as [EventId; 0]);
    let section = &fold.state.sections[&w.finance_section];
    assert_eq!(section.versions.iter().map(|v| v.version_id).collect::<Vec<_>>(), versions);
    assert!(section.versions.iter().all(|v| v.author_key_id == w.finance_lead), "one key, two PCs");
    assert_eq!(fold.state.removed_devices, BTreeMap::from([(id::<DeviceId>(104), 1)]));
    assert_eq!(fold.state.tender.unwrap().key_epoch, 2);
}

/// Picks one of the identifiers the scripted history uses, or one of two it has never seen,
/// so random events hit both real records and unknown ones.
fn pick<T: Copy + std::fmt::Debug + 'static>(known: Vec<T>, unknown: [T; 2]) -> BoxedStrategy<T> {
    let mut pool = known;
    pool.extend(unknown);
    proptest::sample::select(pool).boxed()
}

fn ids<T: From<Uuid7>>(base: u64) -> [T; 2] {
    [id(base), id(base + 1)]
}

/// A longer history than `history()`, with a missing item, so later rules have something to act on.
fn seeded() -> World {
    let mut w = history();
    let req_id = *w.state().requirements.keys().next().unwrap();
    let opened = MissingItemOpened {
        item_id: w.fresh(),
        req_id,
        brief: text("Tax clearance certificate"),
        required_format: None,
        standard_ref: None,
        source_hint: None,
        owner_key_id: w.hse_lead,
        due_date: None,
    };
    w.write(w.hse_lead, EventBody::MissingItemOpened(opened));
    w
}

fn section() -> BoxedStrategy<SectionId> {
    pick(vec![id(60), id(61)], ids(62))
}

fn req() -> BoxedStrategy<ReqId> {
    pick(seeded().state().requirements.keys().copied().collect(), ids(200))
}

fn doc() -> BoxedStrategy<DocId> {
    pick(seeded().state().documents.keys().copied().collect(), ids(300))
}

fn version() -> BoxedStrategy<VersionId> {
    pick(
        seeded().state().sections.values().flat_map(|s| &s.versions).map(|v| v.version_id).collect(),
        [fixtures::version(400), fixtures::version(401)],
    )
}

fn item() -> BoxedStrategy<MissingItemId> {
    pick(seeded().state().missing_items.keys().copied().collect(), ids(500))
}

fn approval() -> BoxedStrategy<ApprovalId> {
    pick(seeded().state().approvals.iter().map(|a| a.approval_id).collect(), ids(600))
}

fn key() -> BoxedStrategy<KeyId> {
    pick(vec![id(3), id(4)], ids(5))
}

fn device() -> BoxedStrategy<DeviceId> {
    pick(vec![id(103), id(104)], ids(105))
}

fn status() -> impl Strategy<Value = RequirementStatus> {
    prop_oneof![
        Just(RequirementStatus::Assigned),
        Just(RequirementStatus::InProgress),
        Just(RequirementStatus::Met),
        Just(RequirementStatus::PartlyMet),
        Just(RequirementStatus::NotMet),
        Just(RequirementStatus::NotFound),
    ]
}

fn deadline() -> impl Strategy<Value = Deadline> {
    (0u32..40).prop_map(|days| Deadline { at: ts("2027-03-01T15:00:00Z").plus_days(days), tz: tz("Africa/Lagos") })
}

fn new_requirement() -> impl Strategy<Value = NewRequirement> {
    (pick::<ReqId>(vec![], ids(200)), section(), any::<bool>(), any::<bool>(), 1u32..5_000, 1u32..150, any::<bool>())
        .prop_map(|(req_id, section_id, mandatory, pass_fail, weight, page, sure)| NewRequirement {
            req_id,
            section_id,
            shared_with: BTreeSet::new(),
            clause_ref: None,
            page: PageNo::new(page).unwrap(),
            quote: text("The bidder shall comply."),
            kind: RequirementKind::Requirement,
            mandatory,
            pass_fail,
            condition: None,
            weight: Weight::from_thousandths(weight).unwrap(),
            confidence: Some(if sure { Confidence::High } else { Confidence::Low }),
        })
}

fn supersession() -> impl Strategy<Value = Superseded> {
    (req(), proptest::option::of(req())).prop_map(|(req_id, by)| Superseded {
        req_id,
        by: by.map_or(Supersession::Withdrawn, Supersession::ReplacedBy),
    })
}

fn manifest_entry() -> impl Strategy<Value = ManifestEntry> {
    let expiry = prop_oneof![Just(None), Just(Some("2027-01-05")), Just(Some("2028-01-01"))];
    (req(), status(), proptest::option::of(expiry)).prop_map(|(req_id, status, ev)| ManifestEntry {
        req_id,
        status,
        evidence: ev.map(|expires| evidence(1, expires)).into_iter().collect(),
    })
}

fn set_up() -> impl Strategy<Value = EventBody> {
    prop_oneof![
        Just(EventBody::TenderCreated(TenderCreated {
            org_id: id(71),
            title: text("Tender"),
            buyer: None,
            reference_no: None,
            jurisdiction: None,
            sections: vec![
                SectionSeed { section_id: id(60), department: Department::Hse, owner_key_id: id(3) },
                SectionSeed { section_id: id(61), department: Department::Finance, owner_key_id: id(4) },
            ],
        })),
        (pick::<DocId>(vec![], ids(300)), 200u8..203, any::<bool>()).prop_map(|(doc_id, n, addendum)| {
            EventBody::DocumentAdded(DocumentAdded {
                doc_id,
                file_name: text("ITT.pdf"),
                sha256: sha(n),
                pages: Some(100),
                kind: if addendum { DocKind::Addendum { addendum_no: 1 } } else { DocKind::Main },
                readability: ReadabilityReport::default(),
            })
        }),
        (doc(), prop::collection::vec(new_requirement(), 0..3), prop::collection::vec(supersession(), 0..2)).prop_map(
            |(doc_id, requirements, superseded)| {
                EventBody::RequirementsExtracted(RequirementsExtracted { doc_id, requirements, superseded })
            }
        ),
        (req(), section()).prop_map(|(req_id, to_section_id)| {
            EventBody::RequirementReassigned(RequirementReassigned { req_id, to_section_id })
        }),
        deadline().prop_map(|deadline| {
            EventBody::DeadlineConfirmed(DeadlineConfirmed { deadline, submission_method: text("written") })
        }),
        (pick::<DeadlineChangeId>(vec![], ids(700)), deadline(), proptest::option::of(doc())).prop_map(
            |(change_id, deadline, source_doc_id)| {
                EventBody::DeadlineChanged(DeadlineChanged { change_id, deadline, source_doc_id })
            }
        ),
        (pick::<MilestoneId>(vec![], ids(800)), 0u32..80).prop_map(|(milestone_id, days)| {
            EventBody::MilestoneSet(MilestoneSet {
                milestone_id,
                name: text("Draft ready"),
                due_at: ts("2027-02-01T09:00:00Z").plus_days(days),
                channels: BTreeSet::new(),
            })
        }),
        any::<bool>().prop_map(|critical| EventBody::CriticalFlagSet(CriticalFlagSet { critical })),
    ]
}

fn section_work() -> impl Strategy<Value = EventBody> {
    prop_oneof![
        (
            pick(vec![], [fixtures::version(400), fixtures::version(401)]),
            section(),
            1u32..4,
            proptest::option::of(version())
        )
            .prop_map(|(version_id, section_id, seq, parent_version_id)| {
                EventBody::SectionVersionPublished(SectionVersionPublished {
                    version_id,
                    section_id,
                    seq,
                    parent_version_id,
                })
            }),
        (version(), prop::collection::vec(manifest_entry(), 0..3))
            .prop_map(|(version_id, entries)| EventBody::ManifestPublished(ManifestPublished { version_id, entries })),
        (req(), status()).prop_map(|(req_id, status)| {
            EventBody::RequirementOverridden(RequirementOverridden { req_id, status, reason: text("Logged reason") })
        }),
        (pick::<MissingItemId>(vec![], ids(500)), req(), key()).prop_map(|(item_id, req_id, owner_key_id)| {
            EventBody::MissingItemOpened(MissingItemOpened {
                item_id,
                req_id,
                brief: text("Tax clearance certificate"),
                required_format: None,
                standard_ref: None,
                source_hint: None,
                owner_key_id,
                due_date: None,
            })
        }),
        item().prop_map(|item_id| EventBody::MissingItemRequested(MissingItemRequested { item_id })),
        item().prop_map(|item_id| {
            EventBody::MissingItemResolved(MissingItemResolved { item_id, evidence: evidence(2, None) })
        }),
        item().prop_map(|item_id| {
            EventBody::MissingItemWaived(MissingItemWaived { item_id, reason: text("Accepted") })
        }),
    ]
}

fn rounds_and_close() -> impl Strategy<Value = EventBody> {
    prop_oneof![
        (1u32..4).prop_map(|round| EventBody::ImportedForPolish(ImportedForPolish { round })),
        (pick::<ApprovalId>(vec![], ids(600)), 1u32..4, prop::collection::btree_set(req(), 0..4)).prop_map(
            |(approval_id, round, acknowledged_gaps)| {
                EventBody::ApprovalReleased(ApprovalReleased {
                    approval_id,
                    round,
                    change_count: 1,
                    acknowledged_gaps,
                    outputs: vec![OutputFile { kind: OutputKind::Pdf, sha256: sha(3) }],
                })
            }
        ),
        (approval(), section(), any::<bool>()).prop_map(|(approval_id, section_id, accept)| {
            let decision = if accept { ReviewDecision::Accepted } else { ReviewDecision::Rejected };
            EventBody::ReviewDecided(ReviewDecided { approval_id, section_id, decision })
        }),
        Just(EventBody::TenderSubmitted(TenderSubmitted {})),
        (any::<bool>(), 0u32..3).prop_map(|(withdrawn, retention_days)| {
            let outcome = if withdrawn { Outcome::Withdrawn } else { Outcome::Lost };
            EventBody::OutcomeRecorded(OutcomeRecorded { outcome, retention_days })
        }),
        (1u32..4, prop::collection::vec((device(), 0u64..4), 0..2)).prop_map(|(new_epoch, removed)| {
            let cut_offs = removed.into_iter().map(|(device_id, last_seq)| CutOff { device_id, last_seq }).collect();
            EventBody::KeyEpochRotated(KeyEpochRotated { new_epoch, cut_offs })
        }),
        any::<bool>().prop_map(|retention| {
            let reason = if retention { ShredReason::RetentionReached } else { ShredReason::ClientRequested };
            EventBody::TenderShredRequested(TenderShredRequested { reason })
        }),
    ]
}

fn body() -> impl Strategy<Value = EventBody> {
    prop_oneof![4 => set_up(), 5 => section_work(), 4 => rounds_and_close()]
}

/// A state part-way through the seeded history, so random steps start from every stage of a bid.
fn starting_state() -> impl Strategy<Value = TenderState> {
    let w = seeded();
    (0..=w.events.len()).prop_map(move |prefix| Fold::of(&w.roster, &w.events[..prefix]).state)
}

fn any_subset() -> impl Strategy<Value = Vec<RecordedEvent>> {
    let events = history().events;
    let len = events.len();
    subsequence(events, 0..=len)
}

/// Any clock value a modified client might sign: the smallest, one among the real events,
/// and the largest.
fn any_clock() -> impl Strategy<Value = Hlc> {
    let start = World::new().now.get().unsigned_abs();
    prop_oneof![
        (0u64..10, any::<u16>()).prop_map(|(wall, counter)| Hlc::new(wall, counter)),
        (0u64..30_000, any::<u16>()).prop_map(move |(ms, counter)| Hlc::new(start + ms, counter)),
        any::<u16>().prop_map(|counter| Hlc::new(u64::MAX, counter)),
    ]
}

/// Events signed by a modified client on one of `devices` (a key and its PC): any sequence
/// number in `seqs`, any clock value, any body, and any of the real events as parents.
fn forged(
    base: &World,
    devices: &'static [(u64, u64)],
    seqs: std::ops::Range<u64>,
) -> impl Strategy<Value = Vec<RecordedEvent>> + use<> {
    let known: Vec<EventId> = base.events.iter().map(|e| e.meta.event_id).collect();
    let (workpack_id, now) = (base.workpack_id, base.now);
    let one = (proptest::sample::select(devices), seqs, any_clock(), subsequence(known, 0..=3), body());
    let names = base.clone();
    prop::collection::vec(one, 1..6).prop_map(move |events| {
        let signed = (8_000_000u64..).zip(events).map(|(n, ((key, device), seq, hlc, parents, body))| {
            let payload = EventPayload {
                v: 1,
                salt: Salt::from_bytes(u128::from(n).to_be_bytes()),
                seq,
                hlc,
                author_key_id: id(key),
                created_at: now,
                prev_event_ids: parents,
                body,
            };
            names.name(Draft { workpack_id, key_epoch: 1, device_id: id(device), payload })
        });
        signed.collect()
    })
}

/// The events of `base` with the forged ones, in a random arrival order.
fn delivered(base: &World, forged: Vec<RecordedEvent>) -> impl Strategy<Value = Vec<RecordedEvent>> + use<> {
    Just(base.events.iter().cloned().chain(forged).collect::<Vec<_>>()).prop_shuffle()
}

fn step_time(step: usize) -> UtcMillis {
    UtcMillis::new(ts("2027-01-11T08:00:00Z").get() + i64::try_from(step).unwrap() * 6 * 3_600_000).unwrap()
}

fn assert_invariants(state: &TenderState) -> Result<(), TestCaseError> {
    let Some(tender) = &state.tender else {
        prop_assert!(state.requirements.is_empty() && state.sections.is_empty());
        return Ok(());
    };
    let needs_deadline = matches!(
        tender.status,
        TenderStatus::Open | TenderStatus::WithAuthority | TenderStatus::Approved | TenderStatus::Submitted
    );
    prop_assert!(!needs_deadline || tender.confirmed.is_some(), "C-06: {:?} without a deadline", tender.status);
    prop_assert_eq!(tender.status == TenderStatus::Shredded, tender.shredded_at.is_some());
    prop_assert!(tender.status < TenderStatus::Closed || tender.closed_at.is_some(), "C-15");
    prop_assert_eq!(tender.status == TenderStatus::WithAuthority, state.round_in_progress.is_some());

    for req in state.requirements.values() {
        let supported = req.override_reason.is_some() || !req.evidence.is_empty();
        prop_assert!(req.status != RequirementStatus::Met || supported, "C-04: met with nothing behind it");
        prop_assert!(state.sections.contains_key(&req.section_id));
        prop_assert!(state.documents.contains_key(&req.doc_id));
    }
    for section in state.sections.values() {
        for (index, version) in section.versions.iter().enumerate() {
            prop_assert_eq!(version.seq as usize, index + 1, "C-08: seq is not strictly increasing");
            let parent = index.checked_sub(1).map(|i| section.versions[i].version_id);
            prop_assert_eq!(version.parent_version_id, parent);
            prop_assert_eq!(version.author_key_id, section.owner_key_id, "C-11");
        }
    }
    let departments: BTreeSet<_> = state.sections.values().map(|s| s.department).collect();
    prop_assert_eq!(departments.len(), state.sections.len());
    for req_id in state.requirements.keys() {
        let open = state.missing_items.values().filter(|i| i.req_id == *req_id && i.status.is_open()).count();
        prop_assert!(open <= 1, "C-17: {} open missing items for one requirement", open);
    }
    for (index, approval) in state.approvals.iter().enumerate() {
        prop_assert_eq!(approval.round as usize, index + 1);
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 300, ..ProptestConfig::default() })]

    #[test]
    fn the_fold_does_not_depend_on_arrival_order_or_duplicates(
        shuffled in Just(history().events).prop_shuffle(),
        duplicates in subsequence(history().events, 0..6),
    ) {
        let w = history();
        let delivered: Vec<&RecordedEvent> = shuffled.iter().chain(&duplicates).collect();
        prop_assert_eq!(Fold::of(&w.roster, delivered), w.fold());
    }

    #[test]
    fn uc_16_a_handover_replays_in_full_in_any_arrival_order(
        shuffled in Just(handover().0.events).prop_shuffle(),
        duplicates in subsequence(handover().0.events, 0..4),
    ) {
        let (w, late, versions) = handover();
        let fold = Fold::of(&w.roster, shuffled.iter().chain(&duplicates));
        prop_assert_eq!(&fold, &w.fold());
        let refused: Vec<_> = fold.rejected.iter().map(|r| r.event_id).collect();
        prop_assert_eq!(refused, vec![late]);
        let standing: Vec<_> = fold.state.sections[&w.finance_section].versions.iter().map(|v| v.version_id).collect();
        prop_assert_eq!(standing, versions.to_vec());
    }

    #[test]
    fn b_no_number_clock_value_or_arrival_order_lets_a_removed_pc_apply_an_event_its_removal_had_not_seen(
        (forged, delivered) in forged(&handover().0, &[(4, 104)], 1..9)
            .prop_flat_map(|forged| (Just(forged.clone()), delivered(&handover().0, forged))),
    ) {
        let (w, _, _) = handover();
        let honest = w.fold();
        let fold = Fold::of(&w.roster, &delivered);
        for event in &forged {
            let refusal = Rejection { event_id: event.meta.event_id, reason: DomainError::NotAllowed };
            prop_assert!(fold.rejected.contains(&refusal), "seq {} at {}", event.payload.seq, event.payload.hlc);
        }
        // Nothing else moves: not the state, the clock, the heads or any PC's place in its sequence.
        prop_assert_eq!(Fold { rejected: honest.rejected.clone(), ..fold }, honest);
    }

    #[test]
    fn a_each_pc_applies_its_events_in_sequence_whatever_a_modified_client_signs_and_in_any_arrival_order(
        (forged, delivered) in forged(&history(), &[(1, 101), (2, 102), (3, 103), (4, 104)], 1..12)
            .prop_flat_map(|forged| (Just(forged.clone()), delivered(&history(), forged))),
    ) {
        let w = history();
        let fold = Fold::of(&w.roster, &delivered);
        prop_assert_eq!(&fold, &Fold::of(&w.roster, w.events.iter().chain(&forged)), "the arrival order changed the fold");
        prop_assert_eq!(fold.applied.len() + fold.rejected.len() + fold.pending.len(), delivered.len());

        let author: BTreeMap<EventId, (DeviceId, u64)> =
            delivered.iter().map(|e| (e.meta.event_id, (e.meta.device_id, e.payload.seq))).collect();
        let mut last: BTreeMap<DeviceId, u64> = BTreeMap::new();
        for event_id in &fold.applied {
            let (device_id, seq) = author[event_id];
            let earlier = last.insert(device_id, seq);
            prop_assert!(earlier.is_none_or(|earlier| seq > earlier), "{} applied seq {} after {:?}", device_id, seq, earlier);
        }
        assert_invariants(&fold.state)?;
    }

    #[test]
    fn any_subset_of_events_folds_without_inventing_state(subset in any_subset()) {
        let w = history();
        let fold = Fold::of(&w.roster, &subset);
        prop_assert_eq!(fold.applied.len() + fold.rejected.len() + fold.pending.len(), subset.len());
        assert_invariants(&fold.state)?;
    }

    #[test]
    fn a_refused_event_changes_nothing_and_invariants_always_hold(
        start in starting_state(),
        steps in prop::collection::vec((actor(), body()), 1..60),
    ) {
        let mut state = start;
        let mut key_epoch = state.tender.as_ref().map_or(0, |t| t.key_epoch);
        let mut shredded = false;
        for (step, (author, body)) in steps.iter().enumerate() {
            let before = state.clone();
            let verdict = state.apply(WP, author, step_time(step), body);
            if verdict.is_err() {
                prop_assert_eq!(&state, &before, "{} was refused but changed the state", body.type_name());
            }
            prop_assert!(!shredded || verdict.is_err(), "a shredded tender accepted {}", body.type_name());
            prop_assert_eq!(before.check(WP, author, step_time(step), body), verdict);
            assert_invariants(&state)?;

            let epoch = state.tender.as_ref().map_or(0, |t| t.key_epoch);
            prop_assert!(epoch >= key_epoch, "the key epoch never goes back");
            key_epoch = epoch;
            shredded = state.tender.as_ref().is_some_and(|t| t.status == TenderStatus::Shredded);
        }
    }
}

/// Guards the generator: if random sequences stopped reaching an event type, the
/// invariant property above would pass while checking nothing about it.
#[test]
fn the_random_sequences_get_every_event_type_accepted() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;

    let mut runner = TestRunner::deterministic();
    let sequences = (starting_state(), prop::collection::vec((actor(), body()), 60));
    let mut accepted = BTreeSet::new();
    for _ in 0..600 {
        let (start, steps) = sequences.new_tree(&mut runner).unwrap().current();
        let mut state = start;
        for (step, (author, body)) in steps.iter().enumerate() {
            if state.apply(WP, author, step_time(step), body).is_ok() {
                accepted.insert(body.type_name());
            }
        }
    }
    let all = [
        "TenderCreated",
        "DocumentAdded",
        "RequirementsExtracted",
        "RequirementReassigned",
        "DeadlineConfirmed",
        "DeadlineChanged",
        "MilestoneSet",
        "CriticalFlagSet",
        "SectionVersionPublished",
        "ManifestPublished",
        "RequirementOverridden",
        "MissingItemOpened",
        "MissingItemRequested",
        "MissingItemResolved",
        "MissingItemWaived",
        "ImportedForPolish",
        "ApprovalReleased",
        "ReviewDecided",
        "TenderSubmitted",
        "OutcomeRecorded",
        "KeyEpochRotated",
        "TenderShredRequested",
    ];
    let never: Vec<_> = all.iter().filter(|name| !accepted.contains(*name)).collect();
    assert!(never.is_empty(), "never accepted in 600 random sequences: {never:?}");
}

fn field_paths(prefix: &str, value: &serde_json::Value, out: &mut BTreeSet<String>) {
    match value {
        serde_json::Value::Object(map) => {
            for (key, child) in map {
                let path = format!("{prefix}.{key}");
                out.insert(path.clone());
                field_paths(&path, child, out);
            }
        }
        serde_json::Value::Array(items) => items.iter().for_each(|item| field_paths(prefix, item, out)),
        _ => {}
    }
}

/// Every field any Work Pack event can carry, as `EventType.field.subfield`.
fn all_event_fields() -> BTreeSet<String> {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;

    let mut runner = TestRunner::deterministic();
    let bodies = prop::collection::vec(body(), 4_000);
    let mut fields = BTreeSet::new();
    for body in bodies.new_tree(&mut runner).unwrap().current() {
        let json = serde_json::to_value(&body).unwrap();
        field_paths(body.type_name(), &json["body"], &mut fields);
    }
    fields
}

/// The schema test for rule C-19. This list is every field a synced event can carry. Adding
/// a field fails the test until someone has read the new name here and confirmed it cannot
/// hold a path, the name of a file from a key holder's PC, or chunk text.
#[test]
fn c_19_the_sync_event_schema_is_exactly_this_reviewed_field_list() {
    let expected: BTreeSet<String> = include_str!("event_fields.txt").lines().map(str::to_owned).collect();
    let actual = all_event_fields();
    let added: Vec<_> = actual.difference(&expected).collect();
    let removed: Vec<_> = expected.difference(&actual).collect();
    assert!(added.is_empty() && removed.is_empty(), "new fields: {added:?}\nmissing fields: {removed:?}");
}

#[test]
fn c_19_no_event_field_is_named_for_a_path_a_source_file_or_chunk_text() {
    let forbidden = ["path", "file_path", "source_path", "folder", "chunk", "chunk_text", "excerpt", "text"];
    for field in all_event_fields() {
        let name = field.rsplit('.').next().unwrap();
        assert!(!forbidden.contains(&name), "{field} looks like local file content");
        // The one file name a Work Pack carries is the tender pack's own document, shared by design.
        assert!(name != "file_name" || field == "DocumentAdded.file_name", "{field}");
    }
}
