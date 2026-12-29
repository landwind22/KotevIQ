//! Properties of the tender rules: a refused event changes nothing, the tender invariants hold
//! after any sequence of events, and the synced schema is exactly the reviewed field list. The
//! fold's own invariants are in `fold_invariants.rs`.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

use std::collections::BTreeSet;

use kotev_domain::event::{
    ApprovalReleased, BidRulesSet, CountingRuled, CriticalFlagSet, DeadlineChanged, DeadlineConfirmed, DocumentAdded,
    DoubtRaised, DoubtSettled, EventBody, GateRuled, HandOver, ImportedForPolish, KeyEpochRotated, ManifestEntry,
    ManifestPublished, MilestoneSet, MissingItemOpened, MissingItemRequested, MissingItemResolved, MissingItemWaived,
    NewRequirement, OutcomeRecorded, RecordedEvent, RequirementOverridden, RequirementReassigned,
    RequirementsExtracted, ReviewDecided, SectionReassigned, SectionSeed, SectionVersionPublished, ShredConfirmed,
    ShredReason, Superseded, TakeOver, TenderCreated, TenderShredRequested, TenderSubmitted,
};
use kotev_domain::fold::Fold;
use kotev_domain::gates::MandatoryComponents;
use kotev_domain::ids::{
    ApprovalId, DeadlineChangeId, DeviceId, DocId, DoubtId, KeyId, MilestoneId, MissingItemId, ReqId, SectionId, Uuid7,
    VersionId, WorkpackId,
};
use kotev_domain::learning::LossReason;
use kotev_domain::org::{Actor, Department, Role};
use kotev_domain::readiness::{ReleaseRule, Threshold};
use kotev_domain::state::{Author, Place, TenderState};
use kotev_domain::suggestion::{Insertion, Origin};
use kotev_domain::tender::{
    AiOutput, Binding, Confidence, Counting, DocKind, DoubtKind, DoubtOutcome, Importance, LeadDraft, LeadInput,
    Outcome, OutputFile, OutputKind, PageNo, ReadabilityReport, RequirementKind, RequirementStatus, ReviewDecision,
    Score, Supersession, TenderStatus, Weight,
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

/// Key, PC and role. The finance lead's key has a second PC, the successor's (UC-16), so
/// random sequences keep writing on a key after a rotation removes its first PC.
const ACTORS: [(u64, u64, Role); 5] = [
    (1, 101, Role::Authority),
    (2, 102, Role::BidManager),
    (3, 103, Role::DepartmentLead),
    (4, 104, Role::DepartmentLead),
    (4, 204, Role::DepartmentLead),
];

/// An actor, wherever the fold may place its event, attested by the recovery key or not.
fn actor() -> impl Strategy<Value = Author> {
    let place = prop_oneof![Just(Place::Ordinary), Just(Place::Spine), Just(Place::Succession)];
    (0usize..ACTORS.len(), place, any::<bool>()).prop_map(|(i, place, attested)| {
        let (key, device, role) = ACTORS[i];
        Author::new(&Actor { key_id: id(key), device_id: id(device), role }, place, attested)
    })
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

/// A longer history than `history()`, with a missing item and a flag, so later rules have something to act on.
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
    let raised = DoubtRaised {
        doubt_id: w.fresh(),
        req_id,
        about: AiOutput::Reading,
        kind: DoubtKind::WrongWords,
        note: text("Page 4 says 5 years"),
    };
    w.write(w.bid_manager, EventBody::DoubtRaised(raised));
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

fn doubt_id() -> BoxedStrategy<DoubtId> {
    pick(seeded().state().doubts.keys().copied().collect(), ids(900))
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
            sequencer: id(101),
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
        (section(), key()).prop_map(|(section_id, to_key_id)| {
            EventBody::SectionReassigned(SectionReassigned { section_id, to_key_id })
        }),
        (prop_oneof![Just(9_000u16), Just(8_000)], any::<bool>(), 0usize..3).prop_map(|(bp, overall, listed)| {
            let at_least = Threshold::new(bp).unwrap();
            let components = ["Method statement", "Tax clearance; clearance certificate"].into_iter().take(listed);
            EventBody::BidRulesSet(BidRulesSet {
                release: if overall { ReleaseRule::Overall(at_least) } else { ReleaseRule::Others(at_least) },
                components: MandatoryComponents::new(components).unwrap(),
            })
        }),
        (req(), any::<bool>()).prop_map(|(req_id, is_gate)| {
            EventBody::GateRuled(GateRuled { req_id, is_gate, reason: text("The buyer said so") })
        }),
        (req(), 0usize..3, any::<bool>(), any::<bool>()).prop_map(|(req_id, level, needs_document, applies)| {
            let importance = [Importance::Normal, Importance::Important, Importance::Critical][level];
            let counting = Counting { importance, needs_document, applies };
            EventBody::CountingRuled(CountingRuled { req_id, counting, reason: text("Read with the lead") })
        }),
        (doubt_id(), req(), any::<bool>(), 0usize..4).prop_map(|(doubt_id, req_id, reading, kind)| {
            let kinds = [DoubtKind::NotInSource, DoubtKind::WrongWords, DoubtKind::WrongMeaning, DoubtKind::WeakSource];
            let about = if reading {
                AiOutput::Reading
            } else {
                AiOutput::InsertedText { accepted_at: ts("2027-03-01T09:00:00Z") }
            };
            EventBody::DoubtRaised(DoubtRaised { doubt_id, req_id, about, kind: kinds[kind], note: text("Read again") })
        }),
        (doubt_id(), req(), 0u8..3, 0usize..3).prop_map(|(doubt_id, req_id, outcome, binding)| {
            let outcome = match outcome {
                0 => DoubtOutcome::Stands,
                1 => DoubtOutcome::Corrected {
                    req_id,
                    quote: text("The bidder shall hold a permit."),
                    binding: [Binding::Gate, Binding::Required, Binding::Optional][binding],
                },
                _ => DoubtOutcome::Struck,
            };
            EventBody::DoubtSettled(DoubtSettled { doubt_id, outcome, reason: text("Read on page 4") })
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

fn insertion(req_id: ReqId) -> Insertion {
    Insertion {
        req_id,
        text: text("We hold ISO 45001."),
        origin: Origin::OwnRecord,
        reason: Some(text("The draft names no certificate")),
        accepted_at: ts("2027-03-01T09:00:00Z"),
        lead: Some(LeadInput {
            section_id: id(60),
            draft: Some(LeadDraft { version_id: VersionId::from_bytes([9; 32]), status: Some(RequirementStatus::Met) }),
        }),
    }
}

fn rounds_and_close() -> impl Strategy<Value = EventBody> {
    prop_oneof![
        (1u32..4).prop_map(|round| EventBody::ImportedForPolish(ImportedForPolish { round })),
        (
            pick::<ApprovalId>(vec![], ids(600)),
            1u32..4,
            prop::collection::btree_set(req(), 0..4),
            proptest::option::of(req()),
        )
            .prop_map(|(approval_id, round, acknowledged_gaps, inserted)| {
                EventBody::ApprovalReleased(ApprovalReleased {
                    approval_id,
                    round,
                    change_count: 1,
                    acknowledged_gaps,
                    outputs: vec![OutputFile { kind: OutputKind::Pdf, sha256: sha(3) }],
                    insertions: inserted.into_iter().map(insertion).collect(),
                })
            }),
        (approval(), section(), any::<bool>()).prop_map(|(approval_id, section_id, accept)| {
            let decision = if accept { ReviewDecision::Accepted } else { ReviewDecision::Rejected };
            EventBody::ReviewDecided(ReviewDecided { approval_id, section_id, decision })
        }),
        Just(EventBody::TenderSubmitted(TenderSubmitted {})),
        (any::<bool>(), 0u32..3, any::<bool>()).prop_map(|(withdrawn, retention_days, says_why)| {
            let outcome = if withdrawn { Outcome::Withdrawn } else { Outcome::Lost };
            let because = says_why.then_some(LossReason::Price);
            EventBody::OutcomeRecorded(OutcomeRecorded { because, outcome, retention_days })
        }),
        (1u32..4, prop::collection::btree_set(device(), 0..2))
            .prop_map(|(new_epoch, removed)| EventBody::KeyEpochRotated(KeyEpochRotated { new_epoch, removed })),
        device().prop_map(|to| EventBody::HandOver(HandOver { to })),
        (device(), proptest::option::of((1u64..4).prop_map(event)), prop::collection::btree_set(device(), 0..2))
            .prop_map(|(from, keep, removed)| EventBody::TakeOver(TakeOver { from, keep, removed })),
        any::<bool>().prop_map(|retention| {
            let reason = if retention { ShredReason::RetentionReached } else { ShredReason::ClientRequested };
            EventBody::TenderShredRequested(TenderShredRequested { reason })
        }),
        (1u64..4).prop_map(|n| EventBody::ShredConfirmed(ShredConfirmed { request: event(n) })),
    ]
}

fn body() -> impl Strategy<Value = EventBody> {
    prop_oneof![4 => set_up(), 5 => section_work(), 4 => rounds_and_close()]
}

/// A state part-way through the seeded history, so random steps start from every stage of a bid.
/// Any moment of the history. Half of them stand right before the release, right after it, or at the end with an open
/// flag, because random events seldom lead there.
fn starting_state() -> impl Strategy<Value = TenderState> {
    let w = seeded();
    let release = w.events.iter().position(|e| matches!(e.payload.body, EventBody::ApprovalReleased(_))).unwrap();
    prop_oneof![0..=w.events.len(), proptest::sample::select(vec![release, release + 1, w.events.len()])]
        .prop_map(move |prefix| Fold::of(&w.events[..prefix]).state)
}

fn any_subset() -> impl Strategy<Value = Vec<RecordedEvent>> {
    let events = history().events;
    let len = events.len();
    subsequence(events, 0..=len)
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

    let today = fixtures::date("2027-01-11");
    for req in state.requirements.values() {
        let supported = req.override_reason.is_some() || !req.evidence.is_empty();
        let is_full = req.score(today) == Score::Full;
        prop_assert!(!is_full || supported || !req.counting().needs_document, "C-04: full with nothing behind it");
        let is_closed = req.is_gate() && req.is_live() && !req.blocks_gate(today);
        let is_eased = req.counting_ruling.as_ref().is_some_and(|ruling| ruling.by_authority);
        prop_assert!(!is_closed || supported || is_eased, "C-10: a gate closed that only the Authority can ease");
        prop_assert!(state.sections.contains_key(&req.section_id));
        prop_assert!(state.documents.contains_key(&req.doc_id));
    }
    for doubt in state.doubts.values().filter(|doubt| doubt.about == AiOutput::Reading) {
        let changed = doubt.settled.as_ref().is_some_and(|settled| settled.outcome != DoubtOutcome::Stands);
        prop_assert!(!changed || !state.requirements[&doubt.req_id].is_live(), "FR-107: a wrong reading still counts");
    }
    for section in state.sections.values() {
        for (index, version) in section.versions.iter().enumerate() {
            prop_assert_eq!(version.seq as usize, index + 1, "C-08: seq is not strictly increasing");
            let parent = index.checked_sub(1).map(|i| section.versions[i].version_id);
            prop_assert_eq!(version.parent_version_id, parent);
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
    fn any_subset_of_events_folds_without_inventing_state(subset in any_subset()) {
        let fold = Fold::of(&subset);
        prop_assert_eq!(fold.judged.len() + fold.waiting.len() + fold.removed.len(), subset.len());
        assert_invariants(&fold.state)?;
        // No event of this history moves a section, so its owner wrote every version of it.
        for section in fold.state.sections.values() {
            prop_assert!(section.versions.iter().all(|v| v.author_key_id == section.owner_key_id), "C-11");
        }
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
            if let (Ok(()), EventBody::SectionVersionPublished(version)) = (&verdict, body) {
                let owner = before.sections[&version.section_id].owner_key_id;
                prop_assert_eq!(author.key_id, owner, "C-11: a version by someone who did not own the section");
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
    const SEQUENCES: usize = 1_500;
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;

    let mut runner = TestRunner::deterministic();
    let sequences = (starting_state(), prop::collection::vec((actor(), body()), 60));
    let mut accepted = BTreeSet::new();
    for _ in 0..SEQUENCES {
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
        "SectionReassigned",
        "BidRulesSet",
        "GateRuled",
        "CountingRuled",
        "DoubtRaised",
        "DoubtSettled",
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
        "HandOver",
        "TakeOver",
        "TenderShredRequested",
        "ShredConfirmed",
    ];
    let never: Vec<_> = all.iter().filter(|name| !accepted.contains(*name)).collect();
    assert!(never.is_empty(), "never accepted in {SEQUENCES} random sequences: {never:?}");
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
        // An inserted text is part of the released bid. It passed the check for confidential words, and the Authority
        // accepted it for the client, so the team may read it too (ADR-0075).
        let is_released = field == "ApprovalReleased.insertions.text";
        assert!(!forbidden.contains(&name) || is_released, "{field} looks like local file content");
        // The one file name a Work Pack carries is the tender pack's own document, shared by design.
        assert!(name != "file_name" || field == "DocumentAdded.file_name", "{field}");
    }
}
