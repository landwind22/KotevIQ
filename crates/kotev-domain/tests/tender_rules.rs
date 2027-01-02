//! The tender rules, exercised the way a bid runs: key holders write events, and the
//! domain allows or refuses each one.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, reason = "a panic in a test is a failed assertion")]

use std::collections::BTreeSet;

use kotev_domain::DomainError;
use kotev_domain::event::{
    BidRulesSet, CountingRuled, CriticalFlagSet, DeadlineChanged, DeadlineConfirmed, DoubtRaised, DoubtSettled,
    EventBody, GateRuled, ImportedForPolish, KeyEpochRotated, ManifestPublished, MilestoneSet, MissingItemOpened,
    MissingItemRequested, MissingItemResolved, MissingItemWaived, NewRequirement, OutcomeRecorded,
    RequirementOverridden, RequirementReassigned, RequirementsExtracted, ReviewDecided, SectionReassigned,
    ShredConfirmed, ShredReason, Superseded, TenderShredRequested, TenderSubmitted,
};
use kotev_domain::fold::Rejection;
use kotev_domain::gates::MandatoryComponents;
use kotev_domain::ids::{DoubtId, EventId, KeyId, MissingItemId, ReqId};
use kotev_domain::learning::LossReason;
use kotev_domain::readiness::ReleaseRule;
use kotev_domain::suggestion::{Insertion, Origin};
use kotev_domain::tender::{
    AiOutput, Binding, Counting, DocKind, DoubtKind, DoubtOutcome, HandChangeKind, Importance, LeadDraft, LeadInput,
    MissingItemStatus, Outcome, RequirementKind, RequirementStatus, ReviewDecision, Score, SectionStatus, Supersession,
    TenderStatus,
};
use kotev_domain::time::Deadline;
use kotev_testkit::fixtures::{date, evidence, id, text, ts, tz};
use kotev_testkit::{ReqSpec, World};

use RequirementStatus::{Met, NotMet, PartlyMet};

fn status(world: &World) -> TenderStatus {
    world.state().tender.unwrap().status
}

/// An open tender with one weighted HSE requirement and one weighted Finance requirement.
fn two_section_tender() -> (World, ReqId, ReqId) {
    let (world, reqs) = World::open_tender(|w| {
        vec![ReqSpec::weighted(w.hse_section, 1_000), ReqSpec::weighted(w.finance_section, 1_000)]
    });
    (world, reqs[0], reqs[1])
}

fn missing_item(world: &mut World, req_id: ReqId) -> (MissingItemId, EventBody) {
    let item_id: MissingItemId = world.fresh();
    let body = EventBody::MissingItemOpened(MissingItemOpened {
        item_id,
        req_id,
        brief: text("ISO 14001 certificate, current year"),
        required_format: Some("PDF, certified copy".into()),
        standard_ref: Some("ISO 14001".into()),
        source_hint: Some("Certification body".into()),
        owner_key_id: world.hse_lead,
        due_date: Some(date("2027-02-01")),
    });
    (item_id, body)
}

fn outcome(outcome: Outcome) -> EventBody {
    EventBody::OutcomeRecorded(OutcomeRecorded { because: None, outcome, retention_days: 90 })
}

fn shred(reason: ShredReason) -> EventBody {
    EventBody::TenderShredRequested(TenderShredRequested { reason })
}

fn confirm(request: EventId) -> EventBody {
    EventBody::ShredConfirmed(ShredConfirmed { request })
}

/// The sequencer asks for the retention shred once retention has run, and the Bid Manager's
/// PC confirms it.
fn shred_after_retention(w: &mut World) -> EventId {
    w.now = w.state().tender.unwrap().retention_until.unwrap();
    let request = w.write(w.authority, shred(ShredReason::RetentionReached));
    w.write(w.bid_manager, confirm(request));
    request
}

#[test]
fn a_tender_runs_from_load_to_shred() {
    let (mut w, hse_req, fin_req) = two_section_tender();
    assert_eq!(status(&w), TenderStatus::Open);

    w.answer(w.hse_lead, w.hse_section, vec![World::entry(hse_req, Met, vec![evidence(1, None)])]).unwrap();
    w.answer(w.finance_lead, w.finance_section, vec![World::entry(fin_req, PartlyMet, vec![])]).unwrap();
    assert_eq!(w.state().sections[&w.hse_section].status, SectionStatus::Published);

    w.import_for_polish();
    assert_eq!(status(&w), TenderStatus::WithAuthority);
    assert_eq!(w.state().sections[&w.finance_section].status, SectionStatus::WithAuthority);

    let approval = w.approval_body(BTreeSet::new());
    let approval_id = approval.approval_id;
    w.write(w.authority, EventBody::ApprovalReleased(approval));
    assert_eq!(status(&w), TenderStatus::Approved);

    for (owner, section) in [(w.hse_lead, w.hse_section), (w.finance_lead, w.finance_section)] {
        let review = ReviewDecided { approval_id, section_id: section, decision: ReviewDecision::Accepted };
        w.write(owner, EventBody::ReviewDecided(review));
    }
    assert_eq!(status(&w), TenderStatus::Approved);

    w.write(w.authority, EventBody::TenderSubmitted(TenderSubmitted {}));
    w.write(w.authority, outcome(Outcome::Won));
    let closed = w.state().tender.unwrap();
    assert_eq!(closed.status, TenderStatus::Closed);
    assert_eq!(closed.retention_until, closed.closed_at.map(|at| at.plus_days(90)));

    let request = shred_after_retention(&mut w);
    assert_eq!(status(&w), TenderStatus::Shredded);
    assert_eq!(w.fold().shredded.map(|s| s.request()), Some(request));
    assert_eq!(w.fold().rejected().collect::<Vec<_>>(), [] as [Rejection; 0]);
}

#[test]
fn c_06_a_tender_is_not_open_until_the_authority_confirms_the_deadline() {
    let mut w = World::new();
    w.create_tender();
    assert_eq!(status(&w), TenderStatus::Draft);

    let version = w.version_body(w.hse_section);
    let refused = w.try_write(w.hse_lead, EventBody::SectionVersionPublished(version));
    assert_eq!(refused, Err(DomainError::WrongTenderState));

    w.confirm_deadline();
    let tender = w.state().tender.unwrap();
    assert_eq!(tender.status, TenderStatus::Open);
    assert_eq!(tender.confirmed.unwrap().confirmed_by, w.authority);
}

#[test]
fn c_10_only_the_authority_key_takes_authority_decisions() {
    let (mut w, hse_req, _) = two_section_tender();
    let (_, open_item) = missing_item(&mut w, hse_req);
    let item_id = match &open_item {
        EventBody::MissingItemOpened(e) => e.item_id,
        _ => unreachable!(),
    };
    w.write(w.hse_lead, open_item);

    let approval = w.approval_body(BTreeSet::new());
    let authority_only = [
        EventBody::DeadlineChanged(DeadlineChanged {
            change_id: w.fresh(),
            deadline: Deadline { at: ts("2027-03-20T15:00:00Z"), tz: tz("Africa/Lagos") },
            source_doc_id: None,
        }),
        EventBody::MilestoneSet(MilestoneSet {
            milestone_id: w.fresh(),
            name: text("Draft ready"),
            due_at: ts("2027-03-03T15:00:00Z"),
            channels: BTreeSet::new(),
        }),
        EventBody::CriticalFlagSet(CriticalFlagSet { critical: true }),
        EventBody::RequirementOverridden(RequirementOverridden {
            req_id: hse_req,
            status: Met,
            reason: text("Confirmed by the registrar"),
        }),
        EventBody::MissingItemWaived(MissingItemWaived { item_id, reason: text("Accepted risk") }),
        EventBody::ImportedForPolish(ImportedForPolish { round: 1 }),
        EventBody::ApprovalReleased(approval),
        EventBody::TenderSubmitted(TenderSubmitted {}),
        outcome(Outcome::Withdrawn),
        EventBody::KeyEpochRotated(KeyEpochRotated { new_epoch: 2, removed: BTreeSet::new() }),
        shred(ShredReason::ClientRequested),
    ];
    for body in authority_only {
        for key in [w.bid_manager, w.hse_lead] {
            assert_eq!(w.try_write(key, body.clone()), Err(DomainError::NotAllowed), "{}", body.type_name());
        }
    }

    let mut draft = World::new();
    draft.create_tender();
    let confirm = EventBody::DeadlineConfirmed(DeadlineConfirmed {
        deadline: World::deadline(),
        submission_method: text("electronicSubmission"),
    });
    assert_eq!(draft.try_write(draft.bid_manager, confirm), Err(DomainError::NotAllowed));
}

#[test]
fn c_11_a_team_key_publishes_only_into_its_own_section() {
    let (mut w, hse_req, _) = two_section_tender();
    for intruder in [w.finance_lead, w.bid_manager, w.authority] {
        let version = w.version_body(w.hse_section);
        assert_eq!(w.try_write(intruder, EventBody::SectionVersionPublished(version)), Err(DomainError::NotAllowed));
    }

    let version_id = w.publish(w.hse_lead, w.hse_section);
    let manifest = ManifestPublished { version_id, entries: vec![World::entry(hse_req, NotMet, vec![])] };
    assert_eq!(w.try_write(w.finance_lead, EventBody::ManifestPublished(manifest)), Err(DomainError::NotAllowed));
}

#[test]
fn c_11_an_owner_cannot_answer_another_sections_requirement() {
    let (mut w, _, fin_req) = two_section_tender();
    let refused = w.answer(w.hse_lead, w.hse_section, vec![World::entry(fin_req, NotMet, vec![])]);
    assert_eq!(refused, Err(DomainError::NotAllowed));
    assert_eq!(w.state().requirements[&fin_req].status, RequirementStatus::Assigned);
}

#[test]
fn c_08_section_versions_are_numbered_strictly_in_order() {
    let (mut w, _, _) = two_section_tender();
    let mut skipped = w.version_body(w.hse_section);
    skipped.seq = 2;
    assert_eq!(
        w.try_write(w.hse_lead, EventBody::SectionVersionPublished(skipped)),
        Err(DomainError::VersionOutOfOrder)
    );

    let first = w.publish(w.hse_lead, w.hse_section);
    let mut repeated = w.version_body(w.hse_section);
    repeated.seq = 1;
    assert_eq!(
        w.try_write(w.hse_lead, EventBody::SectionVersionPublished(repeated)),
        Err(DomainError::VersionOutOfOrder)
    );

    let mut orphan = w.version_body(w.hse_section);
    orphan.parent_version_id = None;
    assert_eq!(
        w.try_write(w.hse_lead, EventBody::SectionVersionPublished(orphan)),
        Err(DomainError::VersionOutOfOrder)
    );

    let mut reused = w.version_body(w.hse_section);
    reused.version_id = first;
    assert_eq!(w.try_write(w.hse_lead, EventBody::SectionVersionPublished(reused)), Err(DomainError::DuplicateId));

    w.publish(w.hse_lead, w.hse_section);
    let seqs: Vec<u32> = w.state().sections[&w.hse_section].versions.iter().map(|v| v.seq).collect();
    assert_eq!(seqs, [1, 2]);
}

#[test]
fn c_08_a_manifest_must_describe_the_latest_version() {
    let (mut w, hse_req, _) = two_section_tender();
    let stale = w.publish(w.hse_lead, w.hse_section);
    w.publish(w.hse_lead, w.hse_section);
    let manifest = ManifestPublished { version_id: stale, entries: vec![World::entry(hse_req, NotMet, vec![])] };
    assert_eq!(w.try_write(w.hse_lead, EventBody::ManifestPublished(manifest)), Err(DomainError::VersionOutOfOrder));
}

#[test]
fn c_04_met_without_a_document_in_date_counts_half() {
    let (mut w, hse_req, _) = two_section_tender();
    let today = date("2027-01-10");
    w.answer(w.hse_lead, w.hse_section, vec![World::entry(hse_req, Met, vec![])]).unwrap();
    assert_eq!(w.state().requirements[&hse_req].score(today), Score::Half);

    let expired = vec![evidence(1, Some("2027-01-09"))];
    w.answer(w.hse_lead, w.hse_section, vec![World::entry(hse_req, Met, expired)]).unwrap();
    assert_eq!(w.state().requirements[&hse_req].score(today), Score::Half);

    let valid = vec![evidence(2, Some("2027-02-01"))];
    w.answer(w.hse_lead, w.hse_section, vec![World::entry(hse_req, Met, valid)]).unwrap();
    let req = w.state().requirements[&hse_req].clone();
    assert_eq!(req.status, Met);
    assert_eq!(req.score(date("2027-02-01")), Score::Full);
    assert_eq!(req.score(date("2027-02-02")), Score::Half, "the certificate has expired since");
}

#[test]
fn c_04_the_authority_reason_stands_and_the_owner_cannot_overwrite_it() {
    let (mut w, hse_req, _) = two_section_tender();
    let overridden =
        RequirementOverridden { req_id: hse_req, status: Met, reason: text("Renewal confirmed by the registrar") };
    w.write(w.authority, EventBody::RequirementOverridden(overridden));

    w.answer(w.hse_lead, w.hse_section, vec![World::entry(hse_req, NotMet, vec![])]).unwrap();
    let req = w.state().requirements[&hse_req].clone();
    assert_eq!(req.status, Met);
    assert_eq!(req.score(date("2027-01-10")), Score::Full);

    let working = RequirementOverridden { req_id: hse_req, status: RequirementStatus::InProgress, reason: text("x") };
    assert_eq!(w.try_write(w.authority, EventBody::RequirementOverridden(working)), Err(DomainError::StatusNotAllowed));
}

#[test]
fn c_10_each_change_by_hand_keeps_who_when_and_why_whatever_comes_after_it() {
    use HandChangeKind::{GateSet, ItemWaived, StatusSet};
    let (mut w, hse_req, _) = two_section_tender();
    let set = |status, why| {
        EventBody::RequirementOverridden(RequirementOverridden { req_id: hse_req, status, reason: text(why) })
    };
    let first = w.write(w.authority, set(Met, "The registrar confirmed it"));
    w.write(w.authority, set(NotMet, "The registrar took it back"));
    let (item_id, open) = missing_item(&mut w, hse_req);
    w.write(w.hse_lead, open);
    w.write(w.hse_lead, EventBody::MissingItemRequested(MissingItemRequested { item_id }));
    let waive = MissingItemWaived { item_id, reason: text("The client dropped it") };
    w.write(w.authority, EventBody::MissingItemWaived(waive));
    let gate = GateRuled { req_id: hse_req, is_gate: true, reason: text("Clause 4 says so") };
    w.write(w.bid_manager, EventBody::GateRuled(gate));
    let again = GateRuled { req_id: hse_req, is_gate: true, reason: text("The buyer confirmed it") };
    w.write(w.authority, EventBody::GateRuled(again));

    let state = w.state();
    let brief = state.missing_items[&item_id].brief.clone();
    let changes: Vec<_> = state
        .hand_changes
        .iter()
        .map(|c| (c.changed_by, c.what.clone(), c.reason.as_ref().unwrap().as_str()))
        .collect();
    assert_eq!(
        changes,
        [
            (w.authority, StatusSet { from: RequirementStatus::Assigned, to: Met }, "The registrar confirmed it"),
            (w.authority, StatusSet { from: Met, to: NotMet }, "The registrar took it back"),
            (w.authority, ItemWaived { brief, was_requested: true }, "The client dropped it"),
            (w.bid_manager, GateSet { was_gate: false, is_gate: true }, "Clause 4 says so"),
            (w.authority, GateSet { was_gate: true, is_gate: true }, "The buyer confirmed it"),
        ]
    );
    assert!(state.hand_changes.iter().all(|c| c.req_id == hse_req));
    assert!(state.hand_changes.is_sorted_by_key(|c| c.changed_at), "{first:?}");
}

#[test]
fn c_10_a_change_keeps_what_the_lead_had_given_and_a_move_after_a_draft_is_a_change() {
    let (mut w, hse_req, _) = two_section_tender();
    let to = |to_section_id| EventBody::RequirementReassigned(RequirementReassigned { req_id: hse_req, to_section_id });
    let (hse, finance) = (w.hse_section, w.finance_section);
    w.write(w.bid_manager, to(finance));
    w.write(w.bid_manager, to(hse));
    assert!(w.state().hand_changes.is_empty(), "nobody had written yet");

    let first = w.answer(w.hse_lead, hse, vec![World::entry(hse_req, PartlyMet, vec![])]).unwrap();
    let gate = GateRuled { req_id: hse_req, is_gate: true, reason: text("Clause 4 says so") };
    w.write(w.bid_manager, EventBody::GateRuled(gate));
    let claim = |status| ManifestPublished { version_id: first, entries: vec![World::entry(hse_req, status, vec![])] };
    w.write(w.hse_lead, EventBody::ManifestPublished(claim(NotMet)));
    // The app publishes a draft without a manifest. The claim stands until the lead changes it.
    let second = w.publish(w.hse_lead, hse);
    w.write(w.bid_manager, to(finance));

    let state = w.state();
    let [gate, moved] = state.hand_changes.as_slice() else { panic!("{:?}", state.hand_changes) };
    let given = |version_id, status| LeadInput { section_id: hse, draft: Some(LeadDraft { version_id, status }) };
    assert_eq!(gate.lead, given(first, Some(PartlyMet)), "a later claim changes no earlier entry");
    assert_eq!(moved.lead, given(second, Some(NotMet)));
    assert_eq!((&moved.what, &moved.reason), (&HandChangeKind::Moved { to: finance, dropped: NotMet }, &None));
    assert_eq!(state.lead_input(hse_req), Some(LeadInput { section_id: finance, draft: None }));
    let section = &state.sections[&hse];
    assert_eq!([1, 2].map(|seq| state.claimed_with(section, seq, hse_req)), [Some(NotMet); 2]);
}

#[test]
fn uc_09_a_release_keeps_the_inserted_texts_and_names_only_known_requirements() {
    let (mut w, hse_req, _) = two_section_tender();
    let version = w.publish(w.hse_lead, w.hse_section);
    w.import_for_polish();
    let mut approval = w.approval_body(w.state().requirements.keys().copied().collect());
    let insertion = Insertion {
        req_id: id(999),
        text: text("We hold ISO 45001."),
        origin: Origin::OwnRecord,
        reason: Some(text("The draft names no certificate")),
        accepted_at: ts("2027-03-01T09:00:00Z"),
        lead: Some(LeadInput {
            section_id: w.hse_section,
            draft: Some(LeadDraft { version_id: version, status: None }),
        }),
    };
    approval.insertions = vec![insertion.clone()];
    let unknown = w.try_write(w.authority, EventBody::ApprovalReleased(approval.clone()));
    assert_eq!(unknown, Err(DomainError::UnknownReference));
    approval.insertions = vec![Insertion { req_id: hse_req, ..insertion }];
    w.write(w.authority, EventBody::ApprovalReleased(approval.clone()));
    assert_eq!(w.state().approvals[0].insertions, approval.insertions);
}

#[test]
fn c_16_a_superseded_requirement_is_read_only() {
    let (mut w, hse_req, _) = two_section_tender();
    let addendum = w.add_document(DocKind::Addendum { addendum_no: 1 }, 6);
    let replacement = w.new_requirement(ReqSpec::weighted(w.hse_section, 2_000));
    let new_id = replacement.req_id;
    let rerun = RequirementsExtracted {
        doc_id: addendum,
        requirements: vec![replacement],
        superseded: vec![Superseded { req_id: hse_req, by: Supersession::ReplacedBy(new_id) }],
    };
    w.write(w.bid_manager, EventBody::RequirementsExtracted(rerun));

    let state = w.state();
    assert_eq!(state.requirements[&hse_req].superseded, Some(Supersession::ReplacedBy(new_id)));
    assert!(state.requirements.contains_key(&hse_req), "superseded rows are kept, never deleted");

    let answer = w.answer(w.hse_lead, w.hse_section, vec![World::entry(hse_req, NotMet, vec![])]);
    assert_eq!(answer, Err(DomainError::Superseded));
    let reassign = RequirementReassigned { req_id: hse_req, to_section_id: w.finance_section };
    assert_eq!(w.try_write(w.bid_manager, EventBody::RequirementReassigned(reassign)), Err(DomainError::Superseded));
    let (_, item) = missing_item(&mut w, hse_req);
    assert_eq!(w.try_write(w.hse_lead, item), Err(DomainError::Superseded));
    let again = RequirementsExtracted {
        doc_id: addendum,
        requirements: vec![],
        superseded: vec![Superseded { req_id: hse_req, by: Supersession::Withdrawn }],
    };
    assert_eq!(w.try_write(w.bid_manager, EventBody::RequirementsExtracted(again)), Err(DomainError::Superseded));
}

#[test]
fn c_03_a_requirement_cannot_cite_a_page_beyond_its_document() {
    let mut w = World::new();
    w.create_tender();
    let doc_id = w.add_document(DocKind::Main, 3);
    let mut beyond = w.new_requirement(ReqSpec::weighted(w.hse_section, 1_000));
    beyond.page = 4.try_into().unwrap();
    let body = RequirementsExtracted { doc_id, requirements: vec![beyond], superseded: vec![] };
    assert_eq!(w.try_write(w.bid_manager, EventBody::RequirementsExtracted(body)), Err(DomainError::PageOutOfRange));
}

#[test]
fn fr_03_a_section_goes_to_another_key_holder_with_its_work_and_its_open_items() {
    let (mut w, hse_req, finance_req) = two_section_tender();
    w.answer(w.hse_lead, w.hse_section, vec![World::entry(hse_req, Met, vec![evidence(1, None)])]).unwrap();
    let (item_id, item) = missing_item(&mut w, hse_req);
    w.write(w.hse_lead, item);
    // The same person may be asked for something in a section they do not own.
    let (elsewhere, item) = missing_item(&mut w, finance_req);
    w.write(w.finance_lead, item);
    let before = w.state();

    let reassign =
        EventBody::SectionReassigned(SectionReassigned { section_id: w.hse_section, to_key_id: w.finance_lead });
    assert_eq!(
        w.try_write(w.hse_lead, reassign.clone()),
        Err(DomainError::NotAllowed),
        "a department lead cannot hand a section on"
    );
    w.write(w.bid_manager, reassign);

    let after = w.state();
    let (old, new) = (&before.sections[&w.hse_section], &after.sections[&w.hse_section]);
    assert_eq!(new.owner_key_id, w.finance_lead);
    assert_eq!((new.status, &new.versions), (old.status, &old.versions), "the work stays");
    assert_eq!(after.requirements, before.requirements, "answers and evidence stay");
    assert_eq!(after.missing_items[&item_id].owner_key_id, w.finance_lead);
    assert_eq!(after.missing_items[&elsewhere].owner_key_id, w.hse_lead);

    let version = EventBody::SectionVersionPublished(w.version_body(w.hse_section));
    assert_eq!(w.try_write(w.hse_lead, version), Err(DomainError::NotAllowed));
    w.answer(w.finance_lead, w.hse_section, vec![World::entry(hse_req, Met, vec![evidence(2, None)])]).unwrap();
}

#[test]
fn fr_03_a_section_no_tender_has_or_one_already_submitted_is_not_handed_on() {
    let (mut w, ..) = two_section_tender();
    let to = |section_id, to_key_id| EventBody::SectionReassigned(SectionReassigned { section_id, to_key_id });
    assert_eq!(w.try_write(w.authority, to(id(999), w.finance_lead)), Err(DomainError::UnknownReference));
    w.import_for_polish();
    let approval = w.approval_body(w.state().requirements.keys().copied().collect());
    w.write(w.authority, EventBody::ApprovalReleased(approval));
    w.write(w.authority, EventBody::TenderSubmitted(TenderSubmitted {}));
    let late = w.try_write(w.authority, to(w.hse_section, w.finance_lead));
    assert_eq!(late, Err(DomainError::WrongTenderState));
}

#[test]
fn c_10_from_the_import_on_only_the_authority_moves_a_section_so_no_bid_manager_reviews_a_release_alone() {
    let (mut w, ..) = two_section_tender();
    w.publish(w.hse_lead, w.hse_section);
    let to = |section_id, to_key_id| EventBody::SectionReassigned(SectionReassigned { section_id, to_key_id });
    w.import_for_polish();
    let taken = w.try_write(w.bid_manager, to(w.hse_section, w.bid_manager));
    assert_eq!(taken, Err(DomainError::NotAllowed), "with the Authority");

    let approval = w.approval_body(w.state().requirements.keys().copied().collect());
    let approval_id = approval.approval_id;
    w.write(w.authority, EventBody::ApprovalReleased(approval));
    let taken = w.try_write(w.bid_manager, to(w.hse_section, w.bid_manager));
    assert_eq!(taken, Err(DomainError::NotAllowed), "released");
    let review = |section_id| {
        EventBody::ReviewDecided(ReviewDecided { approval_id, section_id, decision: ReviewDecision::Accepted })
    };
    assert_eq!(w.try_write(w.bid_manager, review(w.hse_section)), Err(DomainError::NotAllowed));

    // The Authority still can: a lead who left must not hold the release up.
    w.write(w.authority, to(w.hse_section, w.finance_lead));
    w.write(w.finance_lead, review(w.hse_section));
}

#[test]
fn c_10_only_the_authority_sets_the_rules_of_a_bid_and_takes_a_gate_away() {
    let (mut w, hse_req, _) = two_section_tender();
    let rules = |list: &[&str]| {
        let components = MandatoryComponents::new(list.iter().copied()).unwrap();
        EventBody::BidRulesSet(BidRulesSet { release: ReleaseRule::default(), components })
    };
    let rule = |is_gate| EventBody::GateRuled(GateRuled { req_id: hse_req, is_gate, reason: text("Clause 4 says so") });
    for key in [w.hse_lead, w.bid_manager] {
        assert_eq!(w.try_write(key, rules(&[])), Err(DomainError::NotAllowed));
        assert_eq!(w.try_write(key, rule(false)), Err(DomainError::NotAllowed));
    }
    assert_eq!(w.try_write(w.hse_lead, rule(true)), Err(DomainError::NotAllowed));

    w.write(w.bid_manager, rule(true));
    let ruling = w.state().requirements[&hse_req].gate_ruling.clone().unwrap();
    assert_eq!((ruling.is_gate, ruling.ruled_by, ruling.reason), (true, w.bid_manager, text("Clause 4 says so")));
    w.write(w.authority, rules(&["Valid certificate"]));
    w.write(w.authority, rule(false));
    let req = w.state().requirements[&hse_req].clone();
    assert!(req.listed_as.is_some() && !req.is_gate(), "the ruling stands above the list");
    let undone = w.try_write(w.bid_manager, rule(true));
    assert_eq!(undone, Err(DomainError::NotAllowed), "the Bid Manager does not undo a ruling of the Authority");
    assert_eq!(w.state().rule_changes[0].changed_by, w.authority);
}

#[test]
fn fr_41_a_gate_by_hand_stays_one_when_an_addendum_words_its_clause_anew() {
    for (is_gate, by) in [(true, "bid manager"), (false, "authority")] {
        let (mut w, hse_req, _) = two_section_tender();
        let author = if is_gate { w.bid_manager } else { w.authority };
        w.write(author, EventBody::GateRuled(GateRuled { req_id: hse_req, is_gate, reason: text("Site visit") }));
        let doc_id = w.add_document(DocKind::Addendum { addendum_no: 1 }, 6);
        let replacement = w.new_requirement(ReqSpec::weighted(w.hse_section, 2_000));
        let new_id = replacement.req_id;
        let extracted = RequirementsExtracted {
            doc_id,
            requirements: vec![replacement],
            superseded: vec![Superseded { req_id: hse_req, by: Supersession::ReplacedBy(new_id) }],
        };
        w.write(w.bid_manager, EventBody::RequirementsExtracted(extracted));
        let kept = w.state().requirements[&new_id].gate_ruling.clone();
        assert_eq!(kept.map(|ruling| ruling.ruled_by), is_gate.then_some(author), "ruled by the {by}");
    }
}

const AS_READ: Counting = Counting { importance: Importance::Normal, needs_document: true, applies: true };

fn count(req_id: ReqId, counting: Counting) -> EventBody {
    EventBody::CountingRuled(CountingRuled { req_id, counting, reason: text("The buyer answered question 7") })
}

#[test]
fn fr_40_whoever_runs_the_bid_says_how_a_requirement_counts_and_the_trace_keeps_it() {
    let (mut w, hse_req, finance_req) = two_section_tender();
    let critical = Counting { importance: Importance::Critical, needs_document: false, applies: true };
    assert_eq!(w.try_write(w.hse_lead, count(hse_req, critical)), Err(DomainError::NotAllowed));
    w.write(w.bid_manager, count(hse_req, critical));
    w.answer(w.hse_lead, w.hse_section, vec![World::entry(hse_req, Met, vec![])]).unwrap();

    let today = date("2027-01-10");
    let req = w.state().requirements[&hse_req].clone();
    assert_eq!((req.weight, req.score(today)), (Importance::Critical.weight(), Score::Full), "no document is needed");
    let ruling = req.counting_ruling.unwrap();
    assert_eq!((ruling.ruled_by, ruling.by_authority), (w.bid_manager, false));
    assert_eq!(w.state().hand_changes[0].what, HandChangeKind::CountingSet { from: AS_READ, to: critical });

    w.write(w.bid_manager, count(finance_req, Counting { applies: false, ..AS_READ }));
    let left_out = w.state().requirements[&finance_req].clone();
    assert!(left_out.is_live() && !left_out.counts(), "it stays in the register and leaves the score");
}

#[test]
fn c_10_only_the_authority_eases_a_gate_and_nobody_else_undoes_what_the_authority_said() {
    let (mut w, hse_req, _) = two_section_tender();
    w.write(
        w.bid_manager,
        EventBody::GateRuled(GateRuled { req_id: hse_req, is_gate: true, reason: text("Clause 4") }),
    );
    let eased = [Counting { applies: false, ..AS_READ }, Counting { needs_document: false, ..AS_READ }];
    for counting in eased {
        assert_eq!(w.try_write(w.bid_manager, count(hse_req, counting)), Err(DomainError::NotAllowed));
    }
    w.write(w.bid_manager, count(hse_req, Counting { importance: Importance::Critical, ..AS_READ }));
    w.write(w.authority, count(hse_req, eased[0]));
    assert!(w.state().blocking_gaps(date("2027-01-10")).is_empty(), "a gate that does not apply holds nothing up");
    assert_eq!(w.try_write(w.bid_manager, count(hse_req, AS_READ)), Err(DomainError::NotAllowed));
    let gate = |is_gate| EventBody::GateRuled(GateRuled { req_id: hse_req, is_gate, reason: text("Site visit") });
    assert_eq!(w.try_write(w.bid_manager, gate(true)), Err(DomainError::NotAllowed));
    w.write(w.authority, gate(true));
    assert!(w.state().requirements[&hse_req].blocks_gate(date("2027-01-10")), "the later word stands");
}

/// Somebody had left the clause out, or freed it of its document, before anybody knew that it can lose the bid.
#[test]
fn c_10_a_clause_that_turns_into_a_gate_is_read_as_every_other_gate() {
    let by_the_list = |w: &mut World, _| {
        let components = MandatoryComponents::new(["Valid certificate"]).unwrap();
        w.write(w.authority, EventBody::BidRulesSet(BidRulesSet { release: ReleaseRule::default(), components }));
    };
    let by_hand = |w: &mut World, req_id| {
        w.write(w.authority, EventBody::GateRuled(GateRuled { req_id, is_gate: true, reason: text("Clause 4") }));
    };
    for turn_into_a_gate in [&by_the_list as &dyn Fn(&mut World, ReqId), &by_hand] {
        for by_authority in [false, true] {
            for eased in [Counting { applies: false, ..AS_READ }, Counting { needs_document: false, ..AS_READ }] {
                let (mut w, hse_req, _) = two_section_tender();
                let author = if by_authority { w.authority } else { w.bid_manager };
                w.write(author, count(hse_req, eased));
                w.answer(w.hse_lead, w.hse_section, vec![World::entry(hse_req, Met, vec![])]).unwrap();
                turn_into_a_gate(&mut w, hse_req);
                let req = w.state().requirements[&hse_req].clone();
                assert!(req.blocks_gate(date("2027-01-10")), "its document is missing: {eased:?}");
                assert!(req.counting_ruling.unwrap().importance_only, "the list says that the rest is over");
                w.write(w.authority, count(hse_req, eased));
                let req = w.state().requirements[&hse_req].clone();
                assert!(!req.blocks_gate(date("2027-01-10")), "the Authority said it of the gate");
            }
        }
    }
}

#[test]
fn c_10_a_gate_that_the_authority_eased_stays_eased_until_it_turns_into_a_gate_again() {
    let (mut w, hse_req, _) = two_section_tender();
    let list = |w: &mut World, names: &[&str]| {
        let components = MandatoryComponents::new(names.iter().copied()).unwrap();
        w.write(w.authority, EventBody::BidRulesSet(BidRulesSet { release: ReleaseRule::default(), components }));
    };
    let blocks = |w: &World| w.state().requirements[&hse_req].blocks_gate(date("2027-01-10"));
    w.answer(w.hse_lead, w.hse_section, vec![World::entry(hse_req, Met, vec![])]).unwrap();
    list(&mut w, &["Valid certificate"]);
    w.write(w.authority, count(hse_req, Counting { needs_document: false, ..AS_READ }));
    assert!(!blocks(&w));
    list(&mut w, &["Valid certificate", "Bid bond"]);
    assert!(!blocks(&w), "it was a gate before this list too");

    list(&mut w, &[]);
    list(&mut w, &["Valid certificate"]);
    assert!(blocks(&w), "it turned into a gate again");
}

/// The Authority said that a statement is enough. A gate would ask for the document again, so the Bid Manager asks the
/// Authority. What the Authority said of the importance alone is no reason to refuse a gate.
#[test]
fn c_10_a_bid_manager_makes_no_gate_of_what_the_authority_freed_of_its_document() {
    let gate = |req_id| EventBody::GateRuled(GateRuled { req_id, is_gate: true, reason: text("Clause 4") });
    for (said, refused) in [
        (Counting { needs_document: false, ..AS_READ }, true),
        (Counting { applies: false, ..AS_READ }, true),
        (Counting { importance: Importance::Critical, ..AS_READ }, false),
    ] {
        let (mut w, hse_req, _) = two_section_tender();
        w.write(w.authority, count(hse_req, said));
        let outcome = w.try_write(w.bid_manager, gate(hse_req));
        assert_eq!(outcome.is_err(), refused, "{said:?}");
        let new_words = worded_anew(&mut w, hse_req, 1);
        assert!(refused == w.try_write(w.bid_manager, gate(new_words)).is_ok(), "the new words are read afresh");
    }
}

/// A format rule asks for no document as it reads. An Authority that changes only its importance frees it of nothing.
#[test]
fn c_10_a_format_rule_can_become_a_gate_and_stop_being_one() {
    let (mut w, _, _) = two_section_tender();
    let doc_id = w.add_document(DocKind::Addendum { addendum_no: 1 }, 6);
    let spec = ReqSpec::weighted(w.hse_section, 1_000);
    let rule = NewRequirement { kind: RequirementKind::FormatRule, ..w.new_requirement(spec) };
    let req_id = rule.req_id;
    let extracted = RequirementsExtracted { doc_id, requirements: vec![rule], superseded: Vec::new() };
    w.write(w.bid_manager, EventBody::RequirementsExtracted(extracted));
    let as_read = Counting { importance: Importance::Important, needs_document: false, applies: true };
    w.write(w.authority, count(req_id, as_read));

    let gate = |is_gate| EventBody::GateRuled(GateRuled { req_id, is_gate, reason: text("Clause 4") });
    w.write(w.bid_manager, gate(true));
    assert!(w.state().requirements[&req_id].needs_document(), "every gate does");
    w.write(w.authority, gate(false));
    assert_eq!(w.state().requirements[&req_id].counting(), as_read);
}

/// The Authority read the clause and took the gate away. What the Bid Manager said before that is over.
#[test]
fn c_10_a_clause_that_is_no_gate_any_more_still_counts() {
    let (mut w, hse_req, _) = two_section_tender();
    w.write(w.bid_manager, count(hse_req, Counting { applies: false, ..AS_READ }));
    for is_gate in [true, false] {
        w.write(w.authority, EventBody::GateRuled(GateRuled { req_id: hse_req, is_gate, reason: text("Clause 4") }));
        assert!(w.state().requirements[&hse_req].counts(), "is a gate: {is_gate}");
    }
}

/// The Authority says that a status stands, so nobody else takes the requirement out of the count.
#[test]
fn c_10_only_the_authority_changes_how_a_requirement_counts_whose_status_the_authority_set() {
    let (mut w, hse_req, _) = two_section_tender();
    w.write(w.bid_manager, count(hse_req, Counting { importance: Importance::Critical, ..AS_READ }));
    let not_met = RequirementOverridden { req_id: hse_req, status: RequirementStatus::NotMet, reason: text("Refused") };
    w.write(w.authority, EventBody::RequirementOverridden(not_met));
    assert_eq!(w.try_write(w.bid_manager, count(hse_req, AS_READ)), Err(DomainError::NotAllowed));
    assert!(w.state().requirements[&hse_req].holds_release(date("2027-01-10")));
    w.write(w.authority, count(hse_req, AS_READ));
    assert!(!w.state().requirements[&hse_req].holds_release(date("2027-01-10")));
}

/// An addendum that words the clause anew, and gives the ID of the new words.
fn worded_anew(w: &mut World, req_id: ReqId, addendum_no: u32) -> ReqId {
    let doc_id = w.add_document(DocKind::Addendum { addendum_no }, 6);
    let replacement = w.new_requirement(ReqSpec::weighted(w.hse_section, 1_000));
    let new_id = replacement.req_id;
    let superseded = vec![Superseded { req_id, by: Supersession::ReplacedBy(new_id) }];
    let extracted = RequirementsExtracted { doc_id, requirements: vec![replacement], superseded };
    w.write(w.bid_manager, EventBody::RequirementsExtracted(extracted));
    new_id
}

/// The Authority read the new words and left them out. What they said of the old words arrives later, from a PC that
/// had not heard of the addendum. It changes the importance alone.
#[test]
fn c_10_a_late_word_on_the_old_words_does_not_end_what_the_authority_said_of_the_new_ones() {
    for said in [Counting { applies: false, ..AS_READ }, Counting { needs_document: false, ..AS_READ }] {
        let (mut w, hse_req, _) = two_section_tender();
        let new_words = worded_anew(&mut w, hse_req, 1);
        w.write(w.authority, count(new_words, said));
        w.write(w.authority, count(hse_req, Counting { importance: Importance::Critical, ..AS_READ }));
        let req = w.state().requirements[&new_words].clone();
        assert_eq!(req.counting(), Counting { importance: Importance::Critical, ..said });
        assert!(!req.counting_ruling.unwrap().importance_only, "the rest still stands: {said:?}");
        let gate = GateRuled { req_id: new_words, is_gate: true, reason: text("Clause 4") };
        assert!(w.try_write(w.bid_manager, EventBody::GateRuled(gate)).is_err(), "{said:?}");
    }
}

/// The Bid Manager left the new words out, and the Authority had only heard of the old ones. The Authority said nothing
/// of the new words, so the clause is back in the bid, and the Bid Manager can still make it a gate.
#[test]
fn c_10_a_late_word_of_the_authority_does_not_take_over_what_the_bid_manager_said() {
    let (mut w, hse_req, _) = two_section_tender();
    let new_words = worded_anew(&mut w, hse_req, 1);
    w.write(w.bid_manager, count(new_words, Counting { applies: false, ..AS_READ }));
    let critical = Counting { importance: Importance::Critical, ..AS_READ };
    w.write(w.authority, count(hse_req, critical));
    let req = w.state().requirements[&new_words].clone();
    assert_eq!(req.counting(), critical);
    assert!(req.counting_ruling.unwrap().importance_only);
    let gate = GateRuled { req_id: new_words, is_gate: true, reason: text("Clause 4") };
    w.write(w.bid_manager, EventBody::GateRuled(gate));
}

/// Each addendum and each correction keeps the importance with who said it, so nobody else lifts the hold.
#[test]
fn c_10_new_words_of_a_clause_keep_what_the_authority_said_of_its_importance() {
    let (mut w, hse_req, _) = two_section_tender();
    let critical = Counting { importance: Importance::Critical, needs_document: false, applies: true };
    w.write(w.authority, count(hse_req, critical));
    let first = worded_anew(&mut w, hse_req, 1);
    let second = worded_anew(&mut w, first, 2);
    let bid_manager = w.bid_manager;
    let doubt = raise(&mut w, bid_manager, second, AiOutput::Reading).unwrap();
    let outcome = reads(&mut w, "Valid certificate of 2027");
    let third = corrected_id(&outcome);
    w.write(w.authority, settle(doubt, outcome));
    let fourth = worded_anew(&mut w, third, 3);
    for req_id in [first, second, third, fourth] {
        let req = w.state().requirements[&req_id].clone();
        assert_eq!(req.counting(), Counting { importance: Importance::Critical, ..AS_READ });
        let ruling = req.counting_ruling.unwrap();
        assert_eq!((ruling.ruled_by, ruling.by_authority), (w.authority, true));
    }
    for lifted in [AS_READ, Counting { applies: false, ..critical }] {
        assert_eq!(w.try_write(w.bid_manager, count(fourth, lifted)), Err(DomainError::NotAllowed));
    }
}

#[test]
fn fr_40_new_words_keep_the_importance_and_have_to_be_read_again_for_the_rest() {
    let (mut w, hse_req, _) = two_section_tender();
    let ruled = Counting { importance: Importance::Critical, needs_document: false, applies: false };
    w.write(w.bid_manager, count(hse_req, ruled));
    let new_id = worded_anew(&mut w, hse_req, 1);
    assert_eq!(w.state().requirements[&new_id].counting(), Counting { importance: Importance::Critical, ..AS_READ });

    // Another PC had not seen the addendum. The importance goes on to the new words, and the rest was said of the old.
    let late = Counting { importance: Importance::Important, needs_document: false, applies: false };
    w.write(w.bid_manager, count(hse_req, late));
    assert_eq!(w.state().requirements[&new_id].counting(), Counting { importance: Importance::Important, ..AS_READ });
}

#[test]
fn fr_40_nobody_looks_for_what_does_not_apply() {
    let (mut w, hse_req, _) = two_section_tender();
    let (_, opened) = missing_item(&mut w, hse_req);
    w.write(w.hse_lead, opened);
    assert_eq!(w.state().open_items().count(), 1);
    w.write(w.bid_manager, count(hse_req, Counting { applies: false, ..AS_READ }));
    assert_eq!(w.state().open_items().count(), 0);
    w.write(w.bid_manager, count(hse_req, AS_READ));
    assert_eq!(w.state().open_items().count(), 1, "it is asked for again");
}

#[test]
fn fr_40_nobody_changes_how_a_released_bid_counted() {
    let (mut w, hse_req, _) = two_section_tender();
    w.import_for_polish();
    let approval = w.approval_body(w.state().requirements.keys().copied().collect());
    w.write(w.authority, EventBody::ApprovalReleased(approval));
    assert_eq!(w.try_write(w.authority, count(hse_req, AS_READ)), Err(DomainError::WrongTenderState));
}

/// The Bid Manager makes the gate on one PC while two addenda word the clause anew on another. No PC may lose it.
#[test]
fn fr_41_a_gate_made_on_words_that_an_addendum_replaced_meanwhile_goes_on_to_the_new_ones() {
    let (mut w, hse_req, _) = two_section_tender();
    let mut latest = hse_req;
    for addendum_no in 1..=2 {
        let doc_id = w.add_document(DocKind::Addendum { addendum_no }, 6);
        let replacement = w.new_requirement(ReqSpec::weighted(w.hse_section, 2_000));
        let by = Supersession::ReplacedBy(replacement.req_id);
        let superseded = vec![Superseded { req_id: std::mem::replace(&mut latest, replacement.req_id), by }];
        let extracted = RequirementsExtracted { doc_id, requirements: vec![replacement], superseded };
        w.write(w.authority, EventBody::RequirementsExtracted(extracted));
    }
    let rule = |is_gate| EventBody::GateRuled(GateRuled { req_id: hse_req, is_gate, reason: text("Site visit") });
    w.write(w.bid_manager, rule(true));
    assert_eq!(w.state().requirements[&latest].gate_ruling.as_ref().unwrap().ruled_by, w.bid_manager);
    assert_eq!(w.state().requirements[&hse_req].gate_ruling, None);
    // The new words may ask for what the old ones did not, so nobody takes a gate away without having read them.
    assert_eq!(w.try_write(w.authority, rule(false)), Err(DomainError::Superseded));
}

/// The Authority said that the clause is no gate, and read an addendum. The Bid Manager had heard of neither.
#[test]
fn fr_41_a_late_gate_does_not_get_around_what_the_authority_decided_before_the_addendum() {
    let (mut w, hse_req, _) = two_section_tender();
    let rule = |req_id, is_gate| EventBody::GateRuled(GateRuled { req_id, is_gate, reason: text("Site visit") });
    w.write(w.authority, rule(hse_req, false));
    let doc_id = w.add_document(DocKind::Addendum { addendum_no: 1 }, 6);
    let replacement = w.new_requirement(ReqSpec::weighted(w.hse_section, 2_000));
    let new_id = replacement.req_id;
    let superseded = vec![Superseded { req_id: hse_req, by: Supersession::ReplacedBy(new_id) }];
    let extracted = RequirementsExtracted { doc_id, requirements: vec![replacement], superseded };
    w.write(w.authority, EventBody::RequirementsExtracted(extracted));
    assert_eq!(w.try_write(w.bid_manager, rule(hse_req, true)), Err(DomainError::NotAllowed));
    assert_eq!(w.state().requirements[&new_id].gate_ruling, None);
    // Whoever has read the new words may make them a gate.
    w.write(w.bid_manager, rule(new_id, true));
    assert!(w.state().requirements[&new_id].is_gate());
    // The Authority had not heard of the addendum. The change stands in the trace beside the words that it holds for.
    w.write(w.authority, rule(hse_req, true));
    let state = w.state();
    let last = state.hand_changes.last().unwrap();
    assert_eq!((last.req_id, &last.what), (new_id, &HandChangeKind::GateSet { was_gate: true, is_gate: true }));
}

#[test]
fn fr_41_a_released_bid_keeps_its_rules_and_takes_a_gate_that_somebody_added_meanwhile() {
    let (mut w, hse_req, _) = two_section_tender();
    w.answer(w.hse_lead, w.hse_section, vec![World::entry(hse_req, NotMet, vec![])]).unwrap();
    w.import_for_polish();
    let approval = w.approval_body(w.state().requirements.keys().copied().collect());
    let approval_id = approval.approval_id;
    w.write(w.authority, EventBody::ApprovalReleased(approval));
    let rules = BidRulesSet { release: ReleaseRule::default(), components: MandatoryComponents::default() };
    let ruling = |is_gate| EventBody::GateRuled(GateRuled { req_id: hse_req, is_gate, reason: text("late") });
    for body in [EventBody::BidRulesSet(rules), ruling(false)] {
        assert_eq!(w.try_write(w.authority, body), Err(DomainError::WrongTenderState));
    }

    // The Bid Manager made this gate on another PC while the Authority released the bid.
    w.write(w.bid_manager, ruling(true));
    let sent_back = ReviewDecided { approval_id, section_id: w.hse_section, decision: ReviewDecision::Corrected };
    w.write(w.hse_lead, EventBody::ReviewDecided(sent_back));
    assert_eq!(status(&w), TenderStatus::Open);
    assert!(w.state().requirements[&hse_req].is_gate(), "the gate stands in the next round");
}

fn raise(w: &mut World, by: KeyId, req_id: ReqId, about: AiOutput) -> Result<DoubtId, DomainError> {
    let doubt_id: DoubtId = w.fresh();
    let raised =
        DoubtRaised { doubt_id, req_id, about, kind: DoubtKind::WrongWords, note: text("Page 4 says 5 years") };
    w.try_write(by, EventBody::DoubtRaised(raised)).map(|_| doubt_id)
}

fn reads(w: &mut World, quote: &str) -> DoubtOutcome {
    DoubtOutcome::Corrected { req_id: w.fresh(), quote: text(quote), binding: Binding::Required }
}

fn corrected_id(outcome: &DoubtOutcome) -> ReqId {
    let DoubtOutcome::Corrected { req_id, .. } = outcome else { panic!("{outcome:?}") };
    *req_id
}

fn settle(doubt_id: DoubtId, outcome: DoubtOutcome) -> EventBody {
    EventBody::DoubtSettled(DoubtSettled { doubt_id, outcome, reason: text("I read page 4") })
}

#[test]
fn fr_107_only_those_who_run_the_bid_doubt_the_ai_and_only_the_authority_changes_what_it_read() {
    let (mut w, hse_req, _) = two_section_tender();
    let (lead, bid_manager, authority) = (w.hse_lead, w.bid_manager, w.authority);
    assert_eq!(raise(&mut w, lead, hse_req, AiOutput::Reading), Err(DomainError::NotAllowed));
    let doubt = raise(&mut w, bid_manager, hse_req, AiOutput::Reading).unwrap();
    assert_eq!(w.state().open_doubts().map(|open| open.raised_by).collect::<Vec<_>>(), [bid_manager]);

    let corrected = reads(&mut w, "Hold a licence for 5 years");
    for outcome in [DoubtOutcome::Struck, corrected, DoubtOutcome::Stands] {
        assert_eq!(w.try_write(lead, settle(doubt, outcome.clone())), Err(DomainError::NotAllowed));
        if outcome != DoubtOutcome::Stands {
            assert_eq!(w.try_write(bid_manager, settle(doubt, outcome)), Err(DomainError::NotAllowed));
        }
    }
    w.write(bid_manager, settle(doubt, DoubtOutcome::Stands));
    assert_eq!(w.state().open_doubts().count(), 0, "whoever raised a doubt takes it back");
    assert_eq!(w.try_write(authority, settle(doubt, DoubtOutcome::Struck)), Err(DomainError::DoubtSettled));

    let own = raise(&mut w, authority, hse_req, AiOutput::Reading).unwrap();
    assert_eq!(w.try_write(bid_manager, settle(own, DoubtOutcome::Stands)), Err(DomainError::NotAllowed));
}

#[test]
fn fr_107_corrected_words_are_a_new_requirement_and_no_old_answer_counts_for_them() {
    let (mut w, hse_req, _) = two_section_tender();
    let (bid_manager, authority) = (w.bid_manager, w.authority);
    w.write(bid_manager, EventBody::GateRuled(GateRuled { req_id: hse_req, is_gate: true, reason: text("Clause 4") }));
    w.answer(w.hse_lead, w.hse_section, vec![World::entry(hse_req, Met, vec![evidence(1, None)])]).unwrap();
    let doubt = raise(&mut w, bid_manager, hse_req, AiOutput::Reading).unwrap();
    let corrected = reads(&mut w, "Hold a licence for 5 years");
    let (new_id, quote) = (corrected_id(&corrected), text("Hold a licence for 5 years"));
    w.write(authority, settle(doubt, corrected));

    let state = w.state();
    let (old, new) = (&state.requirements[&hse_req], &state.requirements[&new_id]);
    assert_eq!((old.superseded, old.status), (Some(Supersession::ReplacedBy(new_id)), Met), "C-16: the old row stays");
    assert_eq!((&new.quote, new.status, new.evidence.len()), (&quote, RequirementStatus::Assigned, 0));
    assert_eq!((new.section_id, new.page, new.doc_id), (old.section_id, old.page, old.doc_id));
    assert!(new.is_gate(), "a gate by hand stays one");
    let last = state.hand_changes.last().unwrap();
    assert_eq!(
        (last.req_id, &last.what),
        (hse_req, &HandChangeKind::ReadingCorrected { to: quote, was: Binding::Required, binding: Binding::Required })
    );
    assert_eq!((last.changed_by, last.reason.as_ref().unwrap().as_str()), (authority, "I read page 4"));
}

/// The Authority and the Bid Manager worked at the same time on two PCs. What the Bid Manager wrote comes after the
/// finding, and still names the clause as it was read first.
#[test]
fn fr_107_what_others_wrote_while_the_authority_corrected_a_clause_is_not_lost() {
    let (mut w, hse_req, _) = two_section_tender();
    let (bid_manager, authority) = (w.bid_manager, w.authority);
    let first = raise(&mut w, authority, hse_req, AiOutput::Reading).unwrap();
    let second = raise(&mut w, bid_manager, hse_req, AiOutput::Reading).unwrap();
    let corrected = reads(&mut w, "Hold a licence for 5 years");
    let new_id = corrected_id(&corrected);
    w.write(authority, settle(first, corrected));
    let third = raise(&mut w, bid_manager, hse_req, AiOutput::Reading).unwrap();
    let open: Vec<_> = w.state().open_doubts().map(|doubt| (doubt.doubt_id, doubt.req_id)).collect();
    assert_eq!(open, [(second, new_id), (third, new_id)], "one finding answers one doubt");
    assert_eq!(w.state().doubts[&first].req_id, hse_req, "and it stays with the words that were wrong");

    let to = RequirementReassigned { req_id: hse_req, to_section_id: w.finance_section };
    w.write(bid_manager, EventBody::RequirementReassigned(to));
    assert_eq!(w.state().requirements[&new_id].section_id, w.finance_section);

    let doc_id = w.add_document(DocKind::Addendum { addendum_no: 1 }, 6);
    let mut amended = w.new_requirement(ReqSpec::pass_fail(w.finance_section));
    amended.quote = text("Hold a licence for 6 years");
    let by = Supersession::ReplacedBy(amended.req_id);
    let replaced = vec![Superseded { req_id: hse_req, by }];
    let read = RequirementsExtracted { doc_id, requirements: vec![amended], superseded: replaced };
    w.write(bid_manager, EventBody::RequirementsExtracted(read));
    let state = w.state();
    assert_eq!(state.requirements[&new_id].superseded, Some(by));
    assert_eq!(state.open_doubts().count(), 0, "an addendum has other words, so the doubts go with the old ones");
}

#[test]
fn fr_107_an_addendum_is_kept_when_the_authority_struck_one_of_its_clauses_meanwhile() {
    let (mut w, hse_req, _) = two_section_tender();
    let (bid_manager, authority) = (w.bid_manager, w.authority);
    let doubt = raise(&mut w, authority, hse_req, AiOutput::Reading).unwrap();
    w.write(authority, settle(doubt, DoubtOutcome::Struck));
    let doc_id = w.add_document(DocKind::Addendum { addendum_no: 1 }, 6);
    let amended = w.new_requirement(ReqSpec::pass_fail(w.hse_section));
    let new_id = amended.req_id;
    let superseded = vec![Superseded { req_id: hse_req, by: Supersession::ReplacedBy(new_id) }];
    let read = RequirementsExtracted { doc_id, requirements: vec![amended], superseded };
    w.write(bid_manager, EventBody::RequirementsExtracted(read));
    let state = w.state();
    assert!(state.requirements[&new_id].is_live(), "the addendum asks for it now");
    assert_eq!(state.requirements[&hse_req].superseded, Some(Supersession::Struck));
    assert_eq!(raise(&mut w, bid_manager, hse_req, AiOutput::Reading), Err(DomainError::Superseded));
}

#[test]
fn fr_107_the_authority_says_how_binding_a_corrected_requirement_is() {
    for (binding, counts, is_gate) in
        [(Binding::Gate, true, true), (Binding::Required, true, false), (Binding::Optional, false, false)]
    {
        let (mut w, hse_req, _) = two_section_tender();
        let authority = w.authority;
        let doubt = raise(&mut w, authority, hse_req, AiOutput::Reading).unwrap();
        let (new_id, quote): (ReqId, _) = (w.fresh(), w.state().requirements[&hse_req].quote.clone());
        w.write(authority, settle(doubt, DoubtOutcome::Corrected { req_id: new_id, quote, binding }));
        let new = &w.state().requirements[&new_id];
        assert_eq!((new.counts(), new.is_gate()), (counts, is_gate), "{binding:?}");
    }
}

#[test]
fn fr_107_a_gate_from_the_list_of_components_stays_one_when_the_corrected_words_do_not_name_it() {
    let (mut w, hse_req, _) = two_section_tender();
    let authority = w.authority;
    let components = MandatoryComponents::new(["Valid certificate"]).unwrap();
    let rules = |components| EventBody::BidRulesSet(BidRulesSet { release: ReleaseRule::default(), components });
    w.write(authority, rules(components.clone()));
    assert!(w.state().requirements[&hse_req].listed_as.is_some(), "only the list makes it a gate");
    let doubt = raise(&mut w, authority, hse_req, AiOutput::Reading).unwrap();
    let corrected = reads(&mut w, "120 days of tender security");
    let new_id = corrected_id(&corrected);
    w.write(authority, settle(doubt, corrected));
    assert!(w.state().requirements[&new_id].is_gate());
    w.write(authority, rules(components));
    assert!(w.state().requirements[&new_id].is_gate(), "the same list again changes nothing");
    w.write(authority, rules(MandatoryComponents::default()));
    assert!(!w.state().requirements[&new_id].is_gate(), "without the component on the list there is no gate");
}

#[test]
fn fr_107_a_doubt_that_comes_while_the_release_is_made_holds_it() {
    let (mut w, hse_req, _) = two_section_tender();
    let (bid_manager, authority) = (w.bid_manager, w.authority);
    for (lead, section) in [(w.hse_lead, w.hse_section), (w.finance_lead, w.finance_section)] {
        w.publish(lead, section);
    }
    w.import_for_polish();
    let release = EventBody::ApprovalReleased(w.approval_body(BTreeSet::new()));
    let doubt = raise(&mut w, bid_manager, hse_req, AiOutput::Reading).unwrap();
    assert_eq!(w.try_write(authority, release.clone()).map(drop), Err(DomainError::OpenDoubt));
    w.write(authority, settle(doubt, DoubtOutcome::Stands));
    w.write(authority, release);
}

#[test]
fn fr_107_no_addendum_strikes_a_requirement() {
    let (mut w, hse_req, _) = two_section_tender();
    let doc_id = w.add_document(DocKind::Addendum { addendum_no: 1 }, 6);
    for (by, verdict) in [(Supersession::Struck, Err(DomainError::NotAllowed)), (Supersession::Withdrawn, Ok(()))] {
        let superseded = vec![Superseded { req_id: hse_req, by }];
        let read = RequirementsExtracted { doc_id, requirements: Vec::new(), superseded };
        assert_eq!(w.try_write(w.bid_manager, EventBody::RequirementsExtracted(read)).map(drop), verdict);
    }
}

/// A released bid whose HSE requirement holds a text that the Authority accepted.
fn released_with_text() -> (World, ReqId, AiOutput) {
    let (mut w, hse_req, _) = two_section_tender();
    for (lead, section) in [(w.hse_lead, w.hse_section), (w.finance_lead, w.finance_section)] {
        w.publish(lead, section);
    }
    w.import_for_polish();
    let accepted_at = w.now;
    let mut approval = w.approval_body(BTreeSet::new());
    approval.insertions = vec![Insertion {
        req_id: hse_req,
        text: text("We hold a licence."),
        origin: Origin::External,
        reason: Some(text("The register says so")),
        accepted_at,
        lead: None,
    }];
    w.write(w.authority, EventBody::ApprovalReleased(approval));
    (w, hse_req, AiOutput::InsertedText { accepted_at })
}

#[test]
fn fr_107_a_released_text_that_is_wrong_opens_the_bid_again() {
    let (mut w, hse_req, about) = released_with_text();
    let (bid_manager, authority) = (w.bid_manager, w.authority);
    let unknown = AiOutput::InsertedText { accepted_at: ts("2020-01-01T00:00:00Z") };
    assert_eq!(raise(&mut w, bid_manager, hse_req, unknown), Err(DomainError::UnknownReference));

    let doubt = raise(&mut w, bid_manager, hse_req, about).unwrap();
    assert_eq!(status(&w), TenderStatus::Approved, "a doubt alone changes no release");
    let rewrite = reads(&mut w, "We hold none.");
    assert_eq!(w.try_write(authority, settle(doubt, rewrite)), Err(DomainError::StatusNotAllowed));
    w.write(authority, settle(doubt, DoubtOutcome::Struck));
    assert_eq!(status(&w), TenderStatus::Open);
    assert!(w.state().requirements[&hse_req].is_live(), "the requirement itself stands");
    assert!(w.state().found_wrong(hse_req, &text("We hold a licence.")), "however often somebody accepts it again");
    assert!(!w.state().found_wrong(hse_req, &text("We hold a licence since 2020.")));
    assert_eq!(
        raise(&mut w, bid_manager, hse_req, about),
        Err(DomainError::DoubtSettled),
        "it was found wrong already"
    );
    w.import_for_polish();
    assert_eq!(w.state().round_in_progress.unwrap().round, 2);
}

#[test]
fn fr_107_a_wrong_reading_after_the_release_gives_the_section_back_to_its_lead() {
    for (outcome, reopened) in [(DoubtOutcome::Stands, false), (DoubtOutcome::Struck, true)] {
        let (mut w, hse_req, _) = released_with_text();
        let (bid_manager, authority) = (w.bid_manager, w.authority);
        let doubt = raise(&mut w, bid_manager, hse_req, AiOutput::Reading).unwrap();
        w.write(authority, settle(doubt, outcome));
        assert_eq!(status(&w) == TenderStatus::Open, reopened);
        let state = w.state();
        assert_eq!(state.sections[&w.hse_section].status == SectionStatus::Published, reopened);
        assert_eq!(state.sections[&w.finance_section].status, SectionStatus::WithAuthority);
        assert_eq!(state.requirements[&hse_req].superseded, reopened.then_some(Supersession::Struck));
    }
    let (mut w, hse_req, about) = released_with_text();
    let (bid_manager, authority) = (w.bid_manager, w.authority);
    w.write(authority, EventBody::TenderSubmitted(TenderSubmitted {}));
    for about in [AiOutput::Reading, about] {
        assert_eq!(raise(&mut w, bid_manager, hse_req, about), Err(DomainError::WrongTenderState));
    }
}

#[test]
fn fr_03_reassigning_a_requirement_drops_the_previous_owners_claim() {
    let (mut w, hse_req, _) = two_section_tender();
    w.answer(w.hse_lead, w.hse_section, vec![World::entry(hse_req, Met, vec![evidence(1, None)])]).unwrap();

    let reassign = RequirementReassigned { req_id: hse_req, to_section_id: w.finance_section };
    assert_eq!(
        w.try_write(w.hse_lead, EventBody::RequirementReassigned(reassign)),
        Err(DomainError::NotAllowed),
        "a department lead cannot reroute requirements"
    );
    w.write(w.bid_manager, EventBody::RequirementReassigned(reassign));

    let req = w.state().requirements[&hse_req].clone();
    assert_eq!(req.section_id, w.finance_section);
    assert_eq!(req.status, RequirementStatus::Assigned);
    assert_eq!(req.evidence, [] as [kotev_domain::tender::EvidenceRef; 0]);
}

#[test]
fn c_10_only_the_authority_moves_a_requirement_whose_status_they_set() {
    let (mut w, hse_req, _) = two_section_tender();
    let decided = RequirementOverridden { req_id: hse_req, status: NotMet, reason: text("The certificate is forged") };
    w.write(w.authority, EventBody::RequirementOverridden(decided));

    let reassign = RequirementReassigned { req_id: hse_req, to_section_id: w.finance_section };
    assert_eq!(
        w.try_write(w.bid_manager, EventBody::RequirementReassigned(reassign)),
        Err(DomainError::NotAllowed),
        "moving it would undo the Authority's decision"
    );
    let req = &w.state().requirements[&hse_req];
    assert_eq!((req.section_id, req.status, req.override_reason.is_some()), (w.hse_section, NotMet, true));

    w.write(w.authority, EventBody::RequirementReassigned(reassign));
    let req = &w.state().requirements[&hse_req];
    assert_eq!(
        (req.section_id, req.status, req.override_reason.is_some()),
        (w.finance_section, RequirementStatus::Assigned, false)
    );
}

#[test]
fn fr_03_an_open_missing_item_follows_its_requirement_to_the_new_owner() {
    let (mut w, hse_req, _) = two_section_tender();
    let (item_id, open) = missing_item(&mut w, hse_req);
    w.write(w.hse_lead, open);
    assert_eq!(w.state().missing_items[&item_id].owner_key_id, w.hse_lead);

    let reassign = RequirementReassigned { req_id: hse_req, to_section_id: w.finance_section };
    w.write(w.bid_manager, EventBody::RequirementReassigned(reassign));
    assert_eq!(w.state().missing_items[&item_id].owner_key_id, w.finance_lead);
    let request = EventBody::MissingItemRequested(MissingItemRequested { item_id });
    assert_eq!(w.try_write(w.hse_lead, request.clone()), Err(DomainError::NotAllowed), "the old owner is out of it");
    w.write(w.finance_lead, request);
}

#[test]
fn c_17_at_most_one_open_missing_item_per_requirement() {
    let (mut w, hse_req, _) = two_section_tender();
    let (item_id, first) = missing_item(&mut w, hse_req);
    w.write(w.hse_lead, first);
    let (_, second) = missing_item(&mut w, hse_req);
    assert_eq!(w.try_write(w.hse_lead, second.clone()), Err(DomainError::MissingItemAlreadyOpen));

    w.write(w.hse_lead, EventBody::MissingItemRequested(MissingItemRequested { item_id }));
    assert_eq!(w.try_write(w.hse_lead, second.clone()), Err(DomainError::MissingItemAlreadyOpen));

    let resolved = MissingItemResolved { item_id, evidence: evidence(5, None) };
    w.write(w.hse_lead, EventBody::MissingItemResolved(resolved));
    assert_eq!(w.try_write(w.hse_lead, second), Ok(w.events.last().unwrap().meta.event_id));
}

#[test]
fn fr_15_a_gap_stays_missing_until_the_real_file_is_attached() {
    let (mut w, hse_req, _) = two_section_tender();
    let (item_id, open) = missing_item(&mut w, hse_req);
    assert_eq!(w.try_write(w.finance_lead, open.clone()), Err(DomainError::NotAllowed));
    w.write(w.hse_lead, open);
    assert!(w.state().missing_items[&item_id].status.is_open());

    let attached = evidence(5, None);
    let resolved = MissingItemResolved { item_id, evidence: attached.clone() };
    w.write(w.hse_lead, EventBody::MissingItemResolved(resolved.clone()));
    let state = w.state();
    assert!(matches!(state.missing_items[&item_id].status, MissingItemStatus::Resolved { .. }));
    assert_eq!(state.requirements[&hse_req].evidence, [attached]);
    assert_eq!(w.try_write(w.hse_lead, EventBody::MissingItemResolved(resolved)), Err(DomainError::MissingItemClosed));
}

#[test]
fn a_waived_gap_records_who_accepted_it_and_why() {
    let (mut w, hse_req, _) = two_section_tender();
    let (item_id, open) = missing_item(&mut w, hse_req);
    w.write(w.hse_lead, open);
    let waive = MissingItemWaived { item_id, reason: text("Buyer confirmed it is optional") };
    w.write(w.authority, EventBody::MissingItemWaived(waive));
    let expected = MissingItemStatus::Waived { reason: text("Buyer confirmed it is optional"), waived_by: w.authority };
    assert_eq!(w.state().missing_items[&item_id].status, expected);
}

#[test]
fn c_18_a_deadline_changes_only_through_a_logged_change() {
    let (mut w, _, _) = two_section_tender();
    let again = DeadlineConfirmed {
        deadline: Deadline { at: ts("2027-04-01T15:00:00Z"), tz: tz("Africa/Lagos") },
        submission_method: text("electronicSubmission"),
    };
    assert_eq!(
        w.try_write(w.authority, EventBody::DeadlineConfirmed(again)),
        Err(DomainError::DeadlineAlreadyConfirmed)
    );

    let same = DeadlineChanged { change_id: w.fresh(), deadline: World::deadline(), source_doc_id: None };
    assert_eq!(w.try_write(w.authority, EventBody::DeadlineChanged(same)), Err(DomainError::DeadlineUnchanged));

    let main_doc = *w.state().documents.keys().next().unwrap();
    let moved = Deadline { at: ts("2027-03-24T15:00:00Z"), tz: tz("Africa/Lagos") };
    let not_addendum = DeadlineChanged { change_id: w.fresh(), deadline: moved.clone(), source_doc_id: Some(main_doc) };
    assert_eq!(w.try_write(w.authority, EventBody::DeadlineChanged(not_addendum)), Err(DomainError::UnknownReference));

    let addendum = w.add_document(DocKind::Addendum { addendum_no: 1 }, 2);
    let change = DeadlineChanged { change_id: w.fresh(), deadline: moved.clone(), source_doc_id: Some(addendum) };
    w.write(w.authority, EventBody::DeadlineChanged(change));

    let state = w.state();
    assert_eq!(state.tender.unwrap().confirmed.unwrap().deadline, moved);
    let logged = &state.deadline_changes[0];
    assert_eq!((&logged.old, &logged.new), (&World::deadline(), &moved));
    assert_eq!((logged.changed_by, logged.source_doc_id), (w.authority, Some(addendum)));
}

#[test]
fn an_internal_milestone_must_fall_before_the_deadline() {
    let (mut w, _, _) = two_section_tender();
    let late = MilestoneSet {
        milestone_id: w.fresh(),
        name: text("Polish done"),
        due_at: World::deadline().at,
        channels: BTreeSet::new(),
    };
    assert_eq!(w.try_write(w.authority, EventBody::MilestoneSet(late)), Err(DomainError::MilestoneAfterDeadline));
}

#[test]
fn fr_41_approve_needs_every_blocking_gap_acknowledged() {
    let (mut w, reqs) =
        World::open_tender(|w| vec![ReqSpec::pass_fail(w.hse_section), ReqSpec::weighted(w.finance_section, 1_000)]);
    let gate_req = reqs[0];
    w.answer(w.hse_lead, w.hse_section, vec![World::entry(gate_req, PartlyMet, vec![])]).unwrap();
    assert_eq!(w.state().blocking_gaps(date("2027-01-10")), BTreeSet::from([gate_req]));
    w.import_for_polish();

    let silent = w.approval_body(BTreeSet::new());
    assert_eq!(w.try_write(w.authority, EventBody::ApprovalReleased(silent)), Err(DomainError::GapsNotAcknowledged));
    assert_eq!(status(&w), TenderStatus::WithAuthority);

    let acknowledged = w.approval_body(BTreeSet::from([gate_req]));
    w.write(w.authority, EventBody::ApprovalReleased(acknowledged));
    let state = w.state();
    assert_eq!(state.tender.unwrap().status, TenderStatus::Approved);
    assert_eq!(state.approvals[0].acknowledged_gaps, BTreeSet::from([gate_req]));
}

#[test]
fn uc_10_the_requirements_of_a_released_bid_stay_in_their_sections() {
    let (mut w, hse_req, _) = two_section_tender();
    w.answer(w.hse_lead, w.hse_section, vec![World::entry(hse_req, NotMet, vec![])]).unwrap();
    w.import_for_polish();
    let approval = w.approval_body(BTreeSet::new());
    w.write(w.authority, EventBody::ApprovalReleased(approval));

    let reassign = RequirementReassigned { req_id: hse_req, to_section_id: w.finance_section };
    for author in [w.bid_manager, w.authority] {
        assert_eq!(w.try_write(author, EventBody::RequirementReassigned(reassign)), Err(DomainError::WrongTenderState));
    }
}

#[test]
fn uc_10_a_rejected_review_reopens_the_tender_for_a_new_round() {
    let (mut w, hse_req, _) = two_section_tender();
    w.answer(w.hse_lead, w.hse_section, vec![World::entry(hse_req, NotMet, vec![])]).unwrap();
    w.import_for_polish();
    let approval = w.approval_body(BTreeSet::new());
    let approval_id = approval.approval_id;
    w.write(w.authority, EventBody::ApprovalReleased(approval));

    let stranger = ReviewDecided { approval_id, section_id: w.hse_section, decision: ReviewDecision::Accepted };
    assert_eq!(w.try_write(w.finance_lead, EventBody::ReviewDecided(stranger)), Err(DomainError::NotAllowed));

    let sent_back = ReviewDecided { approval_id, section_id: w.hse_section, decision: ReviewDecision::Corrected };
    w.write(w.hse_lead, EventBody::ReviewDecided(sent_back));
    assert_eq!(status(&w), TenderStatus::Open);
    assert_eq!(w.state().sections[&w.hse_section].status, SectionStatus::Published);

    let wrong_round = EventBody::ImportedForPolish(ImportedForPolish { round: 1 });
    assert_eq!(w.try_write(w.authority, wrong_round), Err(DomainError::WrongRound));
    w.import_for_polish();
    assert_eq!(w.state().round_in_progress.unwrap().round, 2);
}

/// A signature stands over the bytes, so an event that names no reason must not gain a field when an app writes it again.
#[test]
fn fr_109_an_outcome_from_before_there_were_reasons_keeps_its_bytes() {
    let before = r#"{"outcome":"lost","retention_days":90}"#;
    let read: OutcomeRecorded = serde_json::from_str(before).unwrap();
    assert_eq!((read.because, serde_json::to_string(&read).unwrap().as_str()), (None, before));
}

#[test]
fn fr_109_only_a_bid_that_was_not_won_has_a_reason() {
    for (outcome, kept) in [(Outcome::Lost, Some(LossReason::Price)), (Outcome::Won, None)] {
        let (mut w, _, _) = released_with_text();
        w.write(w.authority, EventBody::TenderSubmitted(TenderSubmitted {}));
        w.write(
            w.authority,
            EventBody::OutcomeRecorded(OutcomeRecorded {
                because: Some(LossReason::Price),
                outcome,
                retention_days: 90,
            }),
        );
        assert_eq!(w.state().tender.unwrap().lost_because, kept);
    }
}

#[test]
fn c_15_a_tender_is_shredded_only_after_close_and_retention() {
    let (mut w, _, _) = two_section_tender();
    assert_eq!(w.try_write(w.authority, shred(ShredReason::ClientRequested)), Err(DomainError::WrongTenderState));

    assert_eq!(w.try_write(w.authority, outcome(Outcome::Won)), Err(DomainError::WrongTenderState));
    w.write(w.authority, outcome(Outcome::Withdrawn));
    assert_eq!(w.try_write(w.authority, shred(ShredReason::RetentionReached)), Err(DomainError::RetentionNotReached));

    w.now = w.state().tender.unwrap().retention_until.unwrap();
    let request = w.write(w.authority, shred(ShredReason::RetentionReached));
    assert_eq!(w.fold().shredded, None, "a retention request alone shreds nothing");
    assert_eq!(status(&w), TenderStatus::Closed);
    w.write(w.authority, confirm(request));
    assert_eq!(w.fold().shredded, None, "the requester cannot confirm its own request");
    w.write(w.hse_lead, confirm(request));
    assert_eq!(w.fold().shredded, None, "nor a PC that did not create the tender");
    w.write(w.bid_manager, confirm(request));
    let tender = w.state().tender.unwrap();
    assert_eq!(tender.status, TenderStatus::Shredded);
    assert!(tender.shredded_at.is_some());
}

#[test]
fn fr_88_an_early_shred_counts_only_with_the_recovery_key() {
    let (mut w, _, _) = two_section_tender();
    w.write(w.authority, outcome(Outcome::Withdrawn));
    let unattested = w.write(w.authority, shred(ShredReason::ClientRequested));
    let refusal = w.fold().verdict(unattested).map(|j| j.verdict.clone());
    assert_eq!(refusal, Some(Err(DomainError::NotAttested)));
    assert_eq!(w.fold().shredded, None);

    let attested = w.write_attested(w.authority, shred(ShredReason::ClientRequested));
    assert_eq!(w.fold().shredded.map(|s| s.request()), Some(attested), "final on its own");
}

#[test]
fn a_shredded_tender_accepts_nothing_more() {
    let (mut w, hse_req, _) = two_section_tender();
    w.write(w.authority, outcome(Outcome::Withdrawn));
    w.write_attested(w.authority, shred(ShredReason::ClientRequested));
    let (_, item) = missing_item(&mut w, hse_req);
    for (key, body) in [
        (w.hse_lead, item),
        (w.authority, outcome(Outcome::Lost)),
        (w.authority, shred(ShredReason::ClientRequested)),
        (w.authority, EventBody::CriticalFlagSet(CriticalFlagSet { critical: true })),
    ] {
        assert_eq!(w.try_write(key, body), Err(DomainError::Shredded));
    }
}

#[test]
fn e_07_a_device_rotated_out_can_no_longer_write() {
    let (mut w, _, _) = two_section_tender();
    let same = KeyEpochRotated { new_epoch: 1, removed: BTreeSet::new() };
    assert_eq!(w.try_write(w.authority, EventBody::KeyEpochRotated(same)), Err(DomainError::WrongKeyEpoch));

    // A rotation entry naming the sequencer is ignored: it is replaced only by a take-over.
    let oust_self = World::rotation(2, [w.device(w.authority)]);
    w.write(w.authority, EventBody::KeyEpochRotated(oust_self));
    assert!(w.state().removed_devices.is_empty());
    assert_eq!(w.fold().sequencer, Some(w.device(w.authority)));

    let rotation = World::rotation(3, [w.device(w.finance_lead)]);
    w.write(w.authority, EventBody::KeyEpochRotated(rotation));
    assert_eq!(w.state().tender.unwrap().key_epoch, 3);

    let version = w.version_body(w.finance_section);
    assert_eq!(w.try_write(w.finance_lead, EventBody::SectionVersionPublished(version)), Err(DomainError::NotAllowed));
    let next = w.draft(w.hse_lead, EventBody::SectionVersionPublished(w.clone().version_body(w.hse_section))).unwrap();
    assert_eq!(next.meta.key_epoch, 3, "new events are written under the new epoch");
}

#[test]
fn uc_16_a_successor_pc_writes_on_the_key_whose_old_pc_was_removed() {
    let (mut w, _, _) = two_section_tender();
    let first = w.publish(w.finance_lead, w.finance_section);
    let old_pc = w.replace_device(w.finance_lead, id(204));
    let rotation = World::rotation(2, [old_pc.device_id]);
    w.write(w.authority, EventBody::KeyEpochRotated(rotation));

    let from_old_pc = w.version_body(w.finance_section);
    assert_eq!(
        w.try_write_as(old_pc, EventBody::SectionVersionPublished(from_old_pc)),
        Err(DomainError::NotAllowed),
        "the removed PC"
    );
    let second = w.publish(w.finance_lead, w.finance_section);

    let fold = w.fold();
    assert_eq!(fold.rejected().count(), 0, "the old PC's earlier version still replays");
    let versions: Vec<_> = fold.state.sections[&w.finance_section].versions.iter().map(|v| v.version_id).collect();
    assert_eq!(versions, [first, second], "one section, written from the old PC and then from its successor");
    assert_eq!(fold.state.removed_devices, BTreeSet::from([old_pc.device_id]));
}

#[test]
fn only_one_tender_lives_in_a_work_pack() {
    let mut w = World::new();
    w.create_tender();
    let first = w.events[0].payload.body.clone();
    assert_eq!(w.try_write(w.bid_manager, first), Err(DomainError::WrongTenderState));

    let mut empty = World::new();
    let orphan = EventBody::CriticalFlagSet(CriticalFlagSet { critical: true });
    assert_eq!(empty.try_write(empty.authority, orphan), Err(DomainError::NoTender));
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

#[test]
fn fr_107_new_reading_replaces_id_confidence_rulings_override_and_timestamp() {
    use kotev_domain::tender::Confidence;

    let (mut w, _) = World::open_tender(|_| vec![]);
    let doc_id = w.add_document(DocKind::Annex, 4);
    let t0 = w.now;
    let mut spec = w.new_requirement(ReqSpec::pass_fail(w.hse_section));
    spec.confidence = Some(Confidence::Low);
    let old_id = spec.req_id;
    let extracted = RequirementsExtracted { doc_id, requirements: vec![spec], superseded: Vec::new() };
    w.write(w.bid_manager, EventBody::RequirementsExtracted(extracted));

    let gate_ruled = GateRuled { req_id: old_id, is_gate: false, reason: text("Clarified not a gate") };
    w.write(w.authority, EventBody::GateRuled(gate_ruled));
    let overridden = RequirementOverridden { req_id: old_id, status: Met, reason: text("Verified by registrar") };
    w.write(w.authority, EventBody::RequirementOverridden(overridden));

    let t1 = t0.plus_days(2);
    w.now = t1;
    let doubt_id: DoubtId = w.fresh();
    let raised = DoubtRaised {
        doubt_id,
        req_id: old_id,
        about: AiOutput::Reading,
        kind: DoubtKind::WrongWords,
        note: text("Clause wording differs"),
    };
    w.write(w.bid_manager, EventBody::DoubtRaised(raised));
    let new_id: ReqId = w.fresh();
    let settled = DoubtSettled {
        doubt_id,
        outcome: DoubtOutcome::Corrected {
            req_id: new_id,
            quote: text("The bidder shall submit a signed policy."),
            binding: Binding::Required,
        },
        reason: text("Corrected against page 2"),
    };
    let settle_ev = w.write(w.authority, EventBody::DoubtSettled(settled));

    let settled_at = w.fold().verdict(settle_ev).unwrap().at;
    let corrected = &w.state().requirements[&new_id];
    assert_eq!(corrected.req_id, new_id);
    assert_eq!(corrected.confidence, Some(Confidence::High));
    assert_eq!(corrected.gate_ruling, None);
    assert_eq!(corrected.override_reason, None);
    assert_eq!(corrected.extracted_at, settled_at);
    assert_ne!(corrected.extracted_at, w.state().requirements[&old_id].extracted_at);
}

#[test]
fn fr_01_extract_requirements_checks_last_page_and_shared_sections() {
    use kotev_domain::tender::PageNo;

    let (mut w, _) = World::open_tender(|_| vec![]);
    let doc_id = w.add_document(DocKind::Annex, 4);
    let mut valid = w.new_requirement(ReqSpec::weighted(w.hse_section, 1_000));
    valid.page = PageNo::new(4).unwrap();
    valid.shared_with = BTreeSet::from([w.finance_section]);
    let extract = |req| {
        EventBody::RequirementsExtracted(RequirementsExtracted {
            doc_id,
            requirements: vec![req],
            superseded: Vec::new(),
        })
    };
    w.write(w.bid_manager, extract(valid));

    let unknown_sec = w.fresh();
    let mut self_share = w.new_requirement(ReqSpec::weighted(w.hse_section, 1_000));
    self_share.shared_with = BTreeSet::from([w.hse_section]);
    assert_eq!(w.try_write(w.bid_manager, extract(self_share)), Err(DomainError::UnknownReference));

    let mut bad_share = w.new_requirement(ReqSpec::weighted(w.hse_section, 1_000));
    bad_share.shared_with = BTreeSet::from([unknown_sec]);
    assert_eq!(w.try_write(w.bid_manager, extract(bad_share)), Err(DomainError::UnknownReference));

    let bad_owner = w.new_requirement(ReqSpec::weighted(unknown_sec, 1_000));
    assert_eq!(w.try_write(w.bid_manager, extract(bad_owner)), Err(DomainError::UnknownReference));
}

#[test]
fn fr_15_resolve_missing_item_appends_new_evidence_and_skips_duplicate() {
    let (mut w, hse_req, _) = two_section_tender();
    let ev1 = evidence(1, None);
    let ev2 = evidence(2, None);
    w.answer(w.hse_lead, w.hse_section, vec![World::entry(hse_req, PartlyMet, vec![ev1.clone()])]).unwrap();

    let (item1, open1) = missing_item(&mut w, hse_req);
    w.write(w.hse_lead, open1);
    let res1 = MissingItemResolved { item_id: item1, evidence: ev2 };
    w.write(w.hse_lead, EventBody::MissingItemResolved(res1));
    assert_eq!(w.state().requirements[&hse_req].evidence.len(), 2);

    let (item2, open2) = missing_item(&mut w, hse_req);
    w.write(w.hse_lead, open2);
    let res2 = MissingItemResolved { item_id: item2, evidence: ev1 };
    w.write(w.hse_lead, EventBody::MissingItemResolved(res2));
    assert_eq!(w.state().requirements[&hse_req].evidence.len(), 2);
}

#[test]
fn reassign_requirement_preserves_status_and_moves_only_matching_open_items() {
    let (mut w, reqs) = World::open_tender(|w| vec![ReqSpec::weighted(w.hse_section, 1_000); 3]);
    let (r1, r2, r3) = (reqs[0], reqs[1], reqs[2]);

    w.write(
        w.bid_manager,
        EventBody::RequirementReassigned(RequirementReassigned { req_id: r1, to_section_id: w.finance_section }),
    );
    assert_eq!(w.state().requirements[&r1].section_id, w.finance_section);
    assert_eq!(w.state().hand_changes, []);

    w.write(
        w.bid_manager,
        EventBody::RequirementReassigned(RequirementReassigned { req_id: r1, to_section_id: w.hse_section }),
    );
    w.answer(w.hse_lead, w.hse_section, vec![World::entry(r1, Met, vec![evidence(1, None)])]).unwrap();
    w.write(
        w.bid_manager,
        EventBody::RequirementReassigned(RequirementReassigned { req_id: r1, to_section_id: w.hse_section }),
    );
    assert_eq!(w.state().requirements[&r1].status, Met);
    assert_eq!(w.state().hand_changes, []);

    let (i_closed, open_closed) = missing_item(&mut w, r1);
    w.write(w.hse_lead, open_closed);
    w.write(w.authority, EventBody::MissingItemWaived(MissingItemWaived { item_id: i_closed, reason: text("Waived") }));
    let (i1, open1) = missing_item(&mut w, r1);
    w.write(w.hse_lead, open1);
    let (i_other, open_other) = missing_item(&mut w, r2);
    w.write(w.hse_lead, open_other);
    let i_bm: MissingItemId = w.fresh();
    w.write(
        w.hse_lead,
        EventBody::MissingItemOpened(MissingItemOpened {
            item_id: i_bm,
            req_id: r3,
            brief: text("Bid manager item"),
            required_format: None,
            standard_ref: None,
            source_hint: None,
            owner_key_id: w.bid_manager,
            due_date: None,
        }),
    );

    w.write(
        w.bid_manager,
        EventBody::RequirementReassigned(RequirementReassigned { req_id: r1, to_section_id: w.finance_section }),
    );
    w.write(
        w.bid_manager,
        EventBody::RequirementReassigned(RequirementReassigned { req_id: r3, to_section_id: w.finance_section }),
    );
    let items = &w.state().missing_items;
    assert_eq!(items[&i1].owner_key_id, w.finance_lead);
    assert_eq!(items[&i_closed].owner_key_id, w.hse_lead);
    assert_eq!(items[&i_other].owner_key_id, w.hse_lead);
    assert_eq!(items[&i_bm].owner_key_id, w.bid_manager);
}

#[test]
fn c_10_authority_removing_a_gate_keeps_its_document_easing() {
    let (mut w, reqs) = World::open_tender(|w| vec![ReqSpec::pass_fail(w.hse_section)]);
    let req_id = reqs[0];
    let ease = CountingRuled {
        req_id,
        counting: Counting { importance: Importance::Normal, needs_document: false, applies: true },
        reason: text("No certificate asked"),
    };
    w.write(w.authority, EventBody::CountingRuled(ease));
    let drop_gate = GateRuled { req_id, is_gate: false, reason: text("Not disqualifying") };
    w.write(w.authority, EventBody::GateRuled(drop_gate));

    let req = &w.state().requirements[&req_id];
    assert!(!req.is_gate());
    assert!(!req.needs_document());
}

#[test]
fn fr_107_move_other_doubts_moves_only_open_reading_doubts_for_that_requirement() {
    let (mut w, r1, r2) = two_section_tender();
    let accepted_at = w.now;
    w.import_for_polish();
    let mut approval = w.approval_body(BTreeSet::new());
    let approval_id = approval.approval_id;
    approval.insertions = vec![Insertion {
        req_id: r1,
        text: text("Text One"),
        origin: Origin::OwnRecord,
        reason: None,
        accepted_at,
        lead: None,
    }];
    w.write(w.authority, EventBody::ApprovalReleased(approval));
    w.write(
        w.hse_lead,
        EventBody::ReviewDecided(ReviewDecided {
            approval_id,
            section_id: w.hse_section,
            decision: ReviewDecision::Rejected,
        }),
    );

    let raise = |w: &mut World, req_id, about| {
        let doubt_id: DoubtId = w.fresh();
        w.write(
            w.bid_manager,
            EventBody::DoubtRaised(DoubtRaised {
                doubt_id,
                req_id,
                about,
                kind: DoubtKind::WrongWords,
                note: text("Check wording"),
            }),
        );
        doubt_id
    };
    let d_settled = raise(&mut w, r1, AiOutput::Reading);
    w.write(
        w.authority,
        EventBody::DoubtSettled(DoubtSettled {
            doubt_id: d_settled,
            outcome: DoubtOutcome::Stands,
            reason: text("Ok"),
        }),
    );
    let d_answer = raise(&mut w, r1, AiOutput::Reading);
    let d_open_reading = raise(&mut w, r1, AiOutput::Reading);
    let d_open_inserted = raise(&mut w, r1, AiOutput::InsertedText { accepted_at });
    let d_other_req = raise(&mut w, r2, AiOutput::Reading);

    let new_id: ReqId = w.fresh();
    w.write(
        w.authority,
        EventBody::DoubtSettled(DoubtSettled {
            doubt_id: d_answer,
            outcome: DoubtOutcome::Corrected {
                req_id: new_id,
                quote: text("Corrected clause"),
                binding: Binding::Required,
            },
            reason: text("Fixed"),
        }),
    );

    let doubts = &w.state().doubts;
    assert_eq!(doubts[&d_settled].req_id, r1);
    assert_eq!(doubts[&d_answer].req_id, r1);
    assert_eq!(doubts[&d_open_reading].req_id, new_id);
    assert_eq!(doubts[&d_open_inserted].req_id, r1);
    assert_eq!(doubts[&d_other_req].req_id, r2);
}

#[test]
fn fr_107_found_wrong_matches_only_struck_doubts_for_the_same_clause_and_timestamp() {
    let (mut w, r1, r2) = two_section_tender();
    let at_1 = w.now;
    let at_2 = at_1.plus_days(1);
    w.import_for_polish();
    let mut r1_approval = w.approval_body(BTreeSet::new());
    let a1 = r1_approval.approval_id;
    r1_approval.insertions = vec![
        Insertion {
            req_id: r1,
            text: text("Text One"),
            origin: Origin::OwnRecord,
            reason: None,
            accepted_at: at_1,
            lead: None,
        },
        Insertion {
            req_id: r2,
            text: text("Text Other"),
            origin: Origin::OwnRecord,
            reason: None,
            accepted_at: at_2,
            lead: None,
        },
    ];
    w.write(w.authority, EventBody::ApprovalReleased(r1_approval));
    let d_stands: DoubtId = w.fresh();
    w.write(
        w.bid_manager,
        EventBody::DoubtRaised(DoubtRaised {
            doubt_id: d_stands,
            req_id: r2,
            about: AiOutput::InsertedText { accepted_at: at_2 },
            kind: DoubtKind::WeakSource,
            note: text("Check"),
        }),
    );
    w.write(
        w.authority,
        EventBody::DoubtSettled(DoubtSettled {
            doubt_id: d_stands,
            outcome: DoubtOutcome::Stands,
            reason: text("Valid"),
        }),
    );
    w.write(
        w.hse_lead,
        EventBody::ReviewDecided(ReviewDecided {
            approval_id: a1,
            section_id: w.hse_section,
            decision: ReviewDecision::Rejected,
        }),
    );

    let at_3 = at_1.plus_days(2);
    w.import_for_polish();
    let mut r2_approval = w.approval_body(BTreeSet::new());
    r2_approval.insertions = vec![Insertion {
        req_id: r1,
        text: text("Text Two"),
        origin: Origin::OwnRecord,
        reason: None,
        accepted_at: at_3,
        lead: None,
    }];
    w.write(w.authority, EventBody::ApprovalReleased(r2_approval));

    let d_struck: DoubtId = w.fresh();
    w.write(
        w.bid_manager,
        EventBody::DoubtRaised(DoubtRaised {
            doubt_id: d_struck,
            req_id: r1,
            about: AiOutput::InsertedText { accepted_at: at_3 },
            kind: DoubtKind::NotInSource,
            note: text("Unsupported"),
        }),
    );
    w.write(
        w.authority,
        EventBody::DoubtSettled(DoubtSettled {
            doubt_id: d_struck,
            outcome: DoubtOutcome::Struck,
            reason: text("Removed"),
        }),
    );

    let state = w.state();
    assert!(state.found_wrong(r1, &text("Text Two")));
    assert!(!state.found_wrong(r1, &text("Text One")));
    assert!(!state.found_wrong(r2, &text("Text Two")));
    assert!(!state.found_wrong(r2, &text("Text Other")));
}

#[test]
fn c_18_deadline_changes_and_release_approvals_reject_only_reused_ids() {
    let (mut w, _, _) = two_section_tender();
    let c1 = w.fresh();
    let c2 = w.fresh();
    let d1 = Deadline { at: ts("2027-04-01T15:00:00Z"), tz: tz("Africa/Lagos") };
    let d2 = Deadline { at: ts("2027-04-15T15:00:00Z"), tz: tz("Africa/Lagos") };
    let d3 = Deadline { at: ts("2027-05-01T15:00:00Z"), tz: tz("Africa/Lagos") };
    w.write(
        w.authority,
        EventBody::DeadlineChanged(DeadlineChanged { change_id: c1, deadline: d1, source_doc_id: None }),
    );
    w.write(
        w.authority,
        EventBody::DeadlineChanged(DeadlineChanged { change_id: c2, deadline: d2, source_doc_id: None }),
    );
    assert_eq!(
        w.try_write(
            w.authority,
            EventBody::DeadlineChanged(DeadlineChanged { change_id: c1, deadline: d3, source_doc_id: None })
        ),
        Err(DomainError::DuplicateId)
    );

    w.import_for_polish();
    let ap1 = w.approval_body(BTreeSet::new());
    let id1 = ap1.approval_id;
    w.write(w.authority, EventBody::ApprovalReleased(ap1));
    w.write(
        w.hse_lead,
        EventBody::ReviewDecided(ReviewDecided {
            approval_id: id1,
            section_id: w.hse_section,
            decision: ReviewDecision::Rejected,
        }),
    );

    w.import_for_polish();
    let ap2 = w.approval_body(BTreeSet::new());
    let id2 = ap2.approval_id;
    w.write(w.authority, EventBody::ApprovalReleased(ap2));
    w.write(
        w.hse_lead,
        EventBody::ReviewDecided(ReviewDecided {
            approval_id: id2,
            section_id: w.hse_section,
            decision: ReviewDecision::Rejected,
        }),
    );

    w.import_for_polish();
    let mut reused = w.approval_body(BTreeSet::new());
    reused.approval_id = id1;
    assert_eq!(w.try_write(w.authority, EventBody::ApprovalReleased(reused)), Err(DomainError::DuplicateId));
}

#[test]
fn state_due_date_today_submission_guard_and_claimed_with() {
    let mut w = World::new();
    w.create_tender();
    let doc_id = w.add_document(DocKind::Main, 10);
    let reqs = w.extract(doc_id, &[ReqSpec::weighted(w.hse_section, 1_000), ReqSpec::weighted(w.hse_section, 1_000)]);
    let (r1, r2) = (reqs[0], reqs[1]);

    assert_eq!(w.state().due_date(), None);
    assert_eq!(w.state().today(ts("2027-03-09T23:30:00Z")), date("2027-03-09"));
    assert_eq!(w.state().check_before_submission(), Ok(()));

    w.confirm_deadline();
    assert_eq!(w.state().due_date(), Some(date("2027-03-10")));
    assert_eq!(w.state().today(ts("2027-03-09T23:30:00Z")), date("2027-03-10"));

    w.answer(w.hse_lead, w.hse_section, vec![World::entry(r1, PartlyMet, vec![])]).unwrap();
    w.answer(w.hse_lead, w.hse_section, vec![World::entry(r1, Met, vec![])]).unwrap();
    let state = w.state();
    let hse = &state.sections[&w.hse_section];
    assert_eq!(state.claimed_with(hse, 1, r1), Some(PartlyMet));
    assert_eq!(state.claimed_with(hse, 2, r1), Some(Met));
    assert_eq!(state.claimed_with(hse, 2, r2), None);

    w.import_for_polish();
    let approval = w.approval_body(BTreeSet::new());
    w.write(w.authority, EventBody::ApprovalReleased(approval));
    w.write(w.authority, EventBody::TenderSubmitted(TenderSubmitted {}));
    assert_eq!(w.state().check_before_submission(), Err(DomainError::WrongTenderState));
}
