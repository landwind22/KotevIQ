//! Shredding removes the tender from the PC (FR-23, FR-88, ADR-0024 rule F). The tests read
//! every decrypted page of the store file back, as someone with the store key could.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::sync::Arc;

use common::{KEY, READ_MODELS, count, decrypted_pages, dump, raw, scripted_tender, service, temp_store, wal_len};
use kotev_app::ports::{
    Commit, Envelopes as _, PageKind, PortErrorKind, PortResult, ReadinessCalculator, SectionFiles as _,
    StoredRequirementReview, StoredTenderPage, TenderPages, Tombstone, WorkPackStore as _,
};
use kotev_app::{AppError, ReceiveReport};
use kotev_crypto::content_key::ContentKeyId;
use kotev_crypto::{ContentKey, KeyVault as _};
use kotev_domain::DomainError;
use kotev_domain::event::{
    CriticalFlagSet, EventBody, OutcomeRecorded, ShredConfirmed, ShredReason, TenderShredRequested,
};
use kotev_domain::fold::Fold;
use kotev_domain::ids::{EventId, VersionId, WorkpackId};
use kotev_domain::org::Role;
use kotev_domain::tender::Outcome;
use kotev_domain::time::UtcMillis;
use kotev_store::{
    InAppAlert, NewMatchRating, PendingDecisionTrail, SHREDDED, StepKind, Store, SuccessLogEntry, TenderOutcome,
    TransferredDecision,
};
use kotev_testkit::World;
use kotev_testkit::fakes::FakeDigest;
use kotev_testkit::fixtures::{self, id, ts, workpack};

const TITLE: &[u8] = b"Gas Pipeline EPC, Lot 2";
const QUOTE: &[u8] = b"The bidder shall provide a valid certificate.";
const PAGE: &[u8] = b"Section 4 of the employer's requirements, as the tender document prints it";
const DRAFT: &[u8] = b"HSE method statement, draft 7: lift plan for the 40-tonne skid";
const SEALED: &[u8] = b"the sealed bytes of the section version, as they travel";
const ENVELOPE: &[u8] = b"the sealed envelope of the creation event, as it travelled";
const ALERT_SECRET: &[u8] = b"Overdue missing item: classified bank guarantee for Lot 2";
const OTHER_DRAFT: &[u8] = b"Finance schedule of another tender, which is not shredded";

fn now() -> UtcMillis {
    ts("2027-02-01T12:00:00Z")
}

fn holds(pages: &[u8], needle: &[u8]) -> bool {
    pages.windows(needle.len()).any(|window| window == needle)
}

fn key(workpack_id: WorkpackId, byte: u8) -> ContentKey {
    ContentKey::from_keystore_bytes(ContentKeyId { workpack_id, epoch: 1 }, &[byte; 32])
}

/// The Authority's early shred (FR-88), co-signed by the organisation's recovery key, which
/// makes it final on its own.
fn shred(world: &mut World) -> kotev_domain::event::RecordedEvent {
    world.now = now();
    let body = EventBody::TenderShredRequested(TenderShredRequested { reason: ShredReason::ClientRequested });
    world.write_attested(world.authority, body);
    world.events.last().unwrap().clone()
}

/// Commits the text of one page and no event.
fn keep_a_page(store: &Store, world: &World, fold: &Fold) -> PortResult<()> {
    let document = world.events.iter().find_map(|event| match &event.payload.body {
        EventBody::DocumentAdded(document) => Some(document.doc_id),
        _ => None,
    });
    store.commit(Commit {
        workpack_id: world.workpack_id,
        new_events: &[],
        upload: false,
        fold,
        readiness: &common::Rail.compute(&fold.state, now()),
        change: None,
        audit: &[],
        held_at: now(),
        pages: Some(TenderPages {
            doc_id: document.unwrap(),
            pages: &[StoredTenderPage {
                number: 1,
                text: String::from_utf8(PAGE.to_vec()).unwrap(),
                ocr_used: true,
                ocr_confidence: Some(88),
                page_kind: PageKind::Scan,
                blocks_json: Some(
                    r#"[{"kind":"paragraph","char_start":0,"char_end":4,"bbox":null,"confidence":88,"marker":"ocr-block-secret-xyz"}]"#
                        .to_owned(),
                ),
            }],
            ocr_run: None,
            reviews: &[StoredRequirementReview {
                req_id: id(811),
                reasons: vec!["review-secret-xyz".to_owned()],
                critical_fields_json: "[]".to_owned(),
            }],
            source_path: Some(("/secret/shred-tender-path-xyz.pdf", &fixtures::sha(44))),
        }),
    })
}

/// A closed tender held in full: its events and read models, a content key and a section
/// version with its draft. Beside it, a key and a section file of another Work Pack.
fn a_pc_that_holds_the_tender(store: &Arc<Store>, world: &World) -> VersionId {
    let pc = service(store.clone(), now());
    pc.receive(world.workpack_id, world.events.clone()).unwrap();
    keep_a_page(store, world, &pc.view(world.workpack_id).unwrap()).unwrap();
    let version = pc.view(world.workpack_id).unwrap().state.sections[&world.hse_section].versions[0].version_id;
    store.keep(world.workpack_id, version, SEALED, DRAFT).unwrap();
    store.keep_envelope(world.workpack_id, world.events[0].meta.event_id, ENVELOPE).unwrap();
    store.store(&key(world.workpack_id, 0xa7)).unwrap();
    store
        .record_in_app_alert(&InAppAlert {
            alert_id: id(801),
            tender_id: Some(world.workpack_id),
            code: "N-09".into(),
            recipient_key: None,
            summary: String::from_utf8(ALERT_SECRET.to_vec()).unwrap(),
            detail_json: Some(
                r#"{"kind":"missing_item_due","brief":"alert-detail-secret-xyz","due_at":1804690800000,"due_tz":"Africa/Lagos"}"#
                    .into(),
            ),
            created_at: now(),
            acknowledged_at: None,
            dedupe_key: "N-09/shred-test".into(),
        })
        .unwrap();
    store
        .record_match_rating(&NewMatchRating {
            rating_id: id(802),
            tender_id: world.workpack_id,
            department: "hse",
            file_id: "doc-shred-test",
            useful: true,
            forgotten: false,
            at: now(),
        })
        .unwrap();
    store
        .record_success_log(&SuccessLogEntry {
            tender_id: world.workpack_id,
            title: "Archived outcome metadata".into(),
            outcome: TenderOutcome::Won,
            score_bps: Some(9_900),
            debrief: "Kept per C-15".into(),
            pack_loaded_at: Some(now()),
            first_draft_at: None,
            go_reached_at: Some(now()),
            approved_at: Some(now()),
            submitted_at: Some(now()),
            baseline_hours: 120,
            actual_hours: 20,
            recorded_at: now(),
            buyer: None,
            jurisdiction: None,
            contract_value_band: None,
            currency: None,
            loss_reason_code: None,
            addendum_count: 0,
            deadline_revision_count: 0,
            override_count: 0,
            gate_blocks_at_submit: 0,
            dept_scores_json: None,
        })
        .unwrap();
    store.record_ocr_run(&sample_ocr_run(805, world.workpack_id, 42)).unwrap();
    store
        .save_transferred_decisions(
            world.workpack_id,
            id(101),
            now(),
            &[sample_transferred(901, 902, "transferred-decision-text-xyz", Some("transferred-decision-reason-xyz"))],
        )
        .unwrap();
    store
        .keep_decision_trail_outbox(&PendingDecisionTrail {
            tender_id: world.workpack_id,
            recipient_id: id(102),
            written_at: now(),
            payload: b"decision-outbox-secret-xyz".to_vec(),
        })
        .unwrap();
    store.keep(workpack(51), fixtures::version(900), b"sealed", OTHER_DRAFT).unwrap();
    store.store(&key(workpack(51), 0xb8)).unwrap();
    version
}

fn sample_ocr_run(run_id: u64, tender_id: WorkpackId, sha_byte: u8) -> kotev_store::NewOcrRun {
    kotev_store::NewOcrRun {
        run_id: id(run_id),
        tender_id: Some(tender_id),
        doc_id: None,
        source_file_id: None,
        doc_sha256: fixtures::sha(sha_byte),
        engine: "rapidocr-onnxruntime".into(),
        model_manifest_sha256: None,
        languages: vec!["ocr-run-secret-xyz".into()],
        pages_total: 1,
        pages_ocr: 1,
        mean_confidence: Some(88),
        min_confidence: Some(88),
        created_at: now(),
    }
}

fn sample_transferred(suggestion_id: u64, req_id: u64, text: &str, reason: Option<&str>) -> TransferredDecision {
    TransferredDecision {
        from_device_id: id(101),
        suggestion_id: id(suggestion_id),
        step_index: 0,
        req_id: id(req_id),
        text: fixtures::text(text),
        origin: kotev_domain::suggestion::Origin::OwnRecord,
        kind: StepKind::Rejected,
        at: now(),
        by: Some(id(1)),
        reason: reason.map(fixtures::text),
        lead: None,
    }
}

fn assert_post_shred_rejections(store: &Store, path: &std::path::Path, wp: WorkpackId) {
    let rejected = sample_transferred(903, 904, "after-shred", None);
    assert_eq!(store.save_transferred_decisions(wp, id(101), now(), &[rejected]).unwrap(), 0);
    store
        .keep_decision_trail_outbox(&PendingDecisionTrail {
            tender_id: wp,
            recipient_id: id(102),
            written_at: now(),
            payload: b"after-shred".to_vec(),
        })
        .unwrap();
    assert_eq!(rows(path, "transferred_decision"), 0);
    assert_eq!(rows(path, "imported_decision_trail"), 0);
    assert_eq!(rows(path, "decision_trail_outbox"), 0);
    assert_eq!(rows(path, "sent_decision_trail"), 0);
    assert_eq!(store.last_sent_decision_trail_at(wp), Ok(None));
    assert!(
        !store
            .record_in_app_alert(&InAppAlert {
                alert_id: id(803),
                tender_id: Some(wp),
                code: "N-09".into(),
                recipient_key: None,
                summary: "Should not be stored after shred".into(),
                detail_json: None,
                created_at: now(),
                acknowledged_at: None,
                dedupe_key: "N-09/after-shred".into(),
            })
            .unwrap()
    );
    store
        .record_match_rating(&NewMatchRating {
            rating_id: id(804),
            tender_id: wp,
            department: "hse",
            file_id: "doc-after-shred",
            useful: true,
            forgotten: false,
            at: now(),
        })
        .unwrap();
    assert_eq!(store.match_ratings(wp).unwrap(), Vec::new());
}

fn rows(path: &std::path::Path, table: &str) -> i64 {
    count(&raw(path), &format!("SELECT count(*) FROM {table}"))
}

#[test]
fn fr_23_fr_88_after_a_shred_no_page_of_the_store_holds_the_title_a_requirement_quote_a_draft_or_a_key() {
    let mut world = scripted_tender();
    let temp = temp_store();
    let version = a_pc_that_holds_the_tender(&temp.store, &world);
    let pc = service(temp.store.clone(), now());
    let tender_key = key(world.workpack_id, 0xa7);
    let secrets: [&[u8]; 16] = [
        TITLE,
        QUOTE,
        PAGE,
        DRAFT,
        SEALED,
        ENVELOPE,
        ALERT_SECRET,
        b"alert-detail-secret-xyz",
        b"ocr-block-secret-xyz",
        b"ocr-run-secret-xyz",
        b"review-secret-xyz",
        b"/secret/shred-tender-path-xyz.pdf",
        b"transferred-decision-text-xyz",
        b"transferred-decision-reason-xyz",
        b"decision-outbox-secret-xyz",
        &tender_key.to_keystore_bytes()[..],
    ];
    let before = decrypted_pages(&temp.path);
    assert!(secrets.iter().all(|secret| holds(&before, secret)), "the page reader finds what is stored");

    let shredded = shred(&mut world);
    let report = pc.receive(world.workpack_id, vec![shredded.clone()]).unwrap();
    assert_eq!(report.stored, [shredded.meta.event_id]);

    assert_eq!(wal_len(&temp.path), 0, "the log, which held the pages as they were, is cut to nothing");
    let after = decrypted_pages(&temp.path);
    for secret in secrets {
        assert!(!holds(&after, secret), "{:?} is still in a page", String::from_utf8_lossy(secret));
    }
    assert!(holds(&after, OTHER_DRAFT), "another tender is untouched");
    let tables = [
        "sync_event",
        "sync_envelope",
        "outbox",
        "readiness_snapshot",
        "notification",
        "suggestion",
        "in_app_alert",
        "match_rating",
        "ocr_run",
        "requirement_review",
        "tender_source_path",
        "transferred_decision",
        "imported_decision_trail",
        "decision_trail_outbox",
        "sent_decision_trail",
    ];
    for table in READ_MODELS.iter().chain(&tables) {
        assert_eq!(rows(&temp.path, table), 0, "{table}");
    }
    assert_eq!(rows(&temp.path, "success_log"), 1, "Success Log metadata survives shred per C-15");
    assert_eq!((rows(&temp.path, "content_key"), rows(&temp.path, "section_file")), (1, 1), "the other Work Pack's");
    let tombstone = Tombstone { shredded_at: now() };
    assert_eq!(temp.store.shredded(world.workpack_id), Ok(Some(tombstone)), "the Work Pack's ID and a time stay");
    assert_eq!(pc.view(world.workpack_id).unwrap().state.tender, None);

    // Nothing of it is taken again: not an event, a key, a file or a new command.
    assert_eq!(pc.receive(world.workpack_id, world.events.clone()), Ok(ReceiveReport::default()));
    assert_eq!(temp.store.store(&tender_key), Err(SHREDDED));
    assert_eq!(keep_a_page(&temp.store, &world, &pc.view(world.workpack_id).unwrap()), Err(SHREDDED));
    assert_eq!(rows(&temp.path, "tender_page"), 0);
    assert!(!temp.store.record_ocr_run(&sample_ocr_run(806, world.workpack_id, 43)).unwrap());
    assert_eq!(rows(&temp.path, "ocr_run"), 0);
    assert_post_shred_rejections(&temp.store, &temp.path, world.workpack_id);
    temp.store.keep(world.workpack_id, version, SEALED, DRAFT).unwrap();
    assert_eq!(temp.store.holds(world.workpack_id, version), Ok(false));
    temp.store.keep_envelope(world.workpack_id, world.events[0].meta.event_id, ENVELOPE).unwrap();
    assert_eq!(temp.store.envelope(world.workpack_id, world.events[0].meta.event_id), Ok(None));
    let flag = EventBody::CriticalFlagSet(CriticalFlagSet { critical: true });
    let written = pc.execute(world.workpack_id, &world.actor(world.authority), flag);
    assert_eq!(written, Err(AppError::Domain(DomainError::Shredded)));
    assert!(!holds(&decrypted_pages(&temp.path), DRAFT));

    let path = temp.path.clone();
    drop((pc, temp.store));
    let reopened = Store::open(&path, &KEY, Arc::new(FakeDigest)).unwrap();
    assert_eq!(reopened.shredded(world.workpack_id), Ok(Some(tombstone)), "and it stays so after a restart");
    assert_eq!(reopened.section_draft(workpack(51), fixtures::version(900)).unwrap().as_deref(), Some(OTHER_DRAFT));
}

#[test]
fn fr_23_the_pc_that_writes_the_shred_keeps_the_tender_until_the_event_is_uploaded_and_then_holds_nothing() {
    let mut world = scripted_tender();
    let temp = temp_store();
    a_pc_that_holds_the_tender(&temp.store, &world);
    let after_retention = world.state().tender.unwrap().retention_until.unwrap().plus_days(1);
    let pc = service(temp.store.clone(), after_retention);

    let body = EventBody::TenderShredRequested(TenderShredRequested { reason: ShredReason::RetentionReached });
    let shredded = pc.execute(world.workpack_id, &world.actor(world.authority), body).unwrap();
    assert_eq!(temp.store.shredded(world.workpack_id), Ok(None), "a retention request alone shreds nothing");

    // Another PC confirms once its own clock is past retention.
    world.now = after_retention;
    let confirmation = world.forge(
        world.actor(world.bid_manager),
        None,
        [shredded],
        EventBody::ShredConfirmed(ShredConfirmed { request: shredded }),
    );
    pc.receive(world.workpack_id, vec![confirmation]).unwrap();

    // The shred event is sealed under the tender's key, so it and that key wait for the upload.
    assert_eq!(temp.store.shredded(world.workpack_id), Ok(None));
    let waiting: Vec<_> = temp.store.outbox(10).unwrap().iter().map(|e| e.meta.event_id).collect();
    assert_eq!(waiting, [shredded]);
    assert!(temp.store.load(ContentKeyId { workpack_id: world.workpack_id, epoch: 1 }).unwrap().is_some());

    temp.store.mark_uploaded(shredded).unwrap();
    pc.rebuild(world.workpack_id).unwrap();

    assert!(temp.store.shredded(world.workpack_id).unwrap().is_some());
    let after = decrypted_pages(&temp.path);
    for secret in [TITLE, QUOTE, DRAFT] {
        assert!(!holds(&after, secret), "{:?} is still in a page", String::from_utf8_lossy(secret));
    }
    assert_eq!(rows(&temp.path, "sync_event"), 0);
}

#[test]
fn a_tombstoned_work_pack_refuses_new_events_at_the_store_itself() {
    let mut world = scripted_tender();
    let temp = temp_store();
    a_pc_that_holds_the_tender(&temp.store, &world);
    let pc = service(temp.store.clone(), now());
    let shredded = shred(&mut world);
    pc.receive(world.workpack_id, vec![shredded]).unwrap();

    let fold = world.fold();
    let readiness = ReadinessCalculator::compute(&common::Rail, &fold.state, now());
    let commit = Commit {
        workpack_id: world.workpack_id,
        new_events: &world.events[..1],
        upload: false,
        fold: &fold,
        readiness: &readiness,
        change: None,
        audit: &[],
        held_at: now(),
        pages: None,
    };
    assert_eq!(temp.store.commit(commit).map_err(|e| e.kind), Err(PortErrorKind::Denied));
    assert_eq!(rows(&temp.path, "sync_event"), 0);
}

/// F4 on the real store (independent review), on the new shape. The thief of the lost
/// sequencer PC withdraws and asks for an early shred it cannot attest; the successor's PC
/// takes over with the recovery key. One store takes everything in one pull, another takes the
/// thief's events a pull before the take-over. The store purges only on the fold's proof, so
/// neither purges and both hold the same rows.
#[test]
fn f4_the_real_store_purges_only_on_a_set_every_superset_shreds_so_the_pulls_do_not_matter() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let lost = w.actor(w.authority);
    let keep = w.events.iter().rev().find(|e| e.meta.device_id == lost.device_id).map(|e| e.meta.event_id);
    let before_the_theft = w.events.clone();
    let withdrawn =
        EventBody::OutcomeRecorded(OutcomeRecorded { because: None, outcome: Outcome::Withdrawn, retention_days: 0 });
    w.write(w.authority, withdrawn);
    let early = EventBody::TenderShredRequested(TenderShredRequested { reason: ShredReason::ClientRequested });
    w.write(w.authority, early);
    let theft = w.events[before_the_theft.len()..].to_vec();
    w.replace_device(w.authority, id(199));
    w.take_over(w.authority, lost.device_id, keep);
    let take_over = w.events.last().unwrap().clone();
    let late = UtcMillis::new(w.now.get() + 86_400_000).unwrap();

    let (one_pull, two_pulls) = (temp_store(), temp_store());
    let together = service(one_pull.store.clone(), late);
    together.receive(w.workpack_id, w.events.clone()).unwrap();
    let early_pc = service(two_pulls.store.clone(), late);
    early_pc.receive(w.workpack_id, before_the_theft.into_iter().chain(theft).collect()).unwrap();
    assert_eq!(two_pulls.store.shredded(w.workpack_id), Ok(None), "an unattested early request is never final");
    early_pc.receive(w.workpack_id, vec![take_over]).unwrap();

    for store in [&one_pull, &two_pulls] {
        assert_eq!(store.store.shredded(w.workpack_id), Ok(None));
    }
    assert_eq!(dump(&raw(&one_pull.path)), dump(&raw(&two_pulls.path)), "the same events leave the same rows");
}

/// Whoever saw two sheets of a kit can attest any event with them, also from another PC of the team. Such events never
/// take the places on the list, because the kit's word counts only on what the Authority's PC writes.
#[test]
fn adr_0091_only_a_take_over_or_a_deletion_of_the_authoritys_pc_is_noted_as_attested() {
    let mut w = scripted_tender();
    let mut of_another_pc = shred(&mut w);
    of_another_pc.payload.office = Role::BidManager;
    *w.events.last_mut().unwrap() = of_another_pc;
    w.events[0].attestation = Some(fixtures::attestation());
    let temp = temp_store();
    service(temp.store.clone(), now()).receive(w.workpack_id, w.events.clone()).unwrap();
    assert_eq!(temp.store.attested_events(true, 9).unwrap(), vec![]);
}

/// ADR-0091: a change of the recovery kit needs the attested events of deleted tenders too, and tells the ones that this
/// PC checked from the ones that it only heard of.
#[test]
fn adr_0091_an_attested_event_outlives_its_tender_and_counts_as_opened_once_this_pc_opened_it() {
    let mut w = scripted_tender();
    let before = w.events.clone();
    let deletion = shred(&mut w);
    let temp = temp_store();
    let events = |opened: bool, limit: usize| temp.store.attested_events(opened, limit).unwrap();
    let pc = service(temp.store.clone(), now());
    pc.receive(w.workpack_id, before).unwrap();
    assert_eq!(events(true, 9), vec![], "nobody attested the events of a tender's daily work");

    let deletion = deletion.meta.event_id;
    let [first, second] = [21, 22].map(|n| EventId::from_bytes([n; 32]));
    for attested in [deletion, first, second] {
        temp.store.note_attested(attested, false).unwrap();
    }
    assert_eq!((events(true, 9), events(false, 1)), (vec![], vec![second]), "the newest first");

    pc.receive(w.workpack_id, vec![w.events.last().unwrap().clone()]).unwrap();
    temp.store.note_attested(deletion, false).unwrap();
    assert!(temp.store.shredded(w.workpack_id).unwrap().is_some());
    assert_eq!((events(true, 9), events(false, 9)), (vec![deletion], vec![second, first]));
}
