//! The contract with the interface cannot drift: each view of a scripted tender is committed as
//! JSON in `apps/desktop/src/bindings/fixtures/`. This test rebuilds them from real `App`s and
//! fails on any difference; `src/bindings/fixtures.test.ts` parses the same files with the Zod
//! schemas. Run with `KOTEV_BLESS_FIXTURES=1` to rewrite them after a deliberate change.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{
    Pc, Team, answer, finance_section, gate, hse_section, index_files, indexed_certificate, library_file,
    library_source, make_ready, offer, open_tender, requirements_of, tender, tender_id,
};
use kotev_desktop::app::App;
use kotev_desktop::blind_test::{BlindScoreView, BlindSheetView, BlindTestState, BlindTestView};
use kotev_desktop::change_trace::TracedWhat;
use kotev_desktop::disk_encryption::DiskEncryptionStatus;
use kotev_desktop::doubts::Finding as Found;
use kotev_desktop::polish_drafts::DraftOutcome;
use kotev_desktop::reminders::{Addresses, Routes, WindowTick};
use kotev_desktop::views::{PilotMetricsView, SyncStatusView};
use kotev_desktop::{CommandError, ErrorCode};
use kotev_domain::event::{EventBody, ManifestEntry, ManifestPublished, MissingItemOpened, TenderCreated};
use kotev_domain::ids::{DoubtId, ReqId};
use kotev_domain::learning::LossReason;
use kotev_domain::policy::DatedFact;
use kotev_domain::readiness::ScoreReason;
use kotev_domain::suggestion::{Checks, Origin, Suggestion, SuggestionSource};
use kotev_domain::tender::{AiOutput, Binding, DoubtKind, NonEmptyText, PageNo, RequirementStatus, Score};
use kotev_polish::{Finding, GapReason, Verdict};
use kotev_store::{NewChunk, SourceFile};
use kotev_testkit::fixtures::{date, evidence, id, sha, text, ts};
use serde::Serialize;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../src/bindings/fixtures").join(format!("{name}.json"))
}

const ERROR_CODES: [ErrorCode; 31] = [
    ErrorCode::NotEnrolled,
    ErrorCode::NotAllowed,
    ErrorCode::NotFound,
    ErrorCode::Shredded,
    ErrorCode::Refused,
    ErrorCode::Unavailable,
    ErrorCode::Corrupt,
    ErrorCode::Denied,
    ErrorCode::Conflict,
    ErrorCode::Invalid,
    ErrorCode::CodeMistyped,
    ErrorCode::CodeMismatch,
    ErrorCode::NotListed,
    ErrorCode::AlreadyPinned,
    ErrorCode::DirectoryRefused,
    ErrorCode::NotSyncedBeforeTheLoss,
    ErrorCode::TakeOverUnsealable,
    ErrorCode::KeyNotCommitted,
    ErrorCode::CreationDoesNotOpen,
    ErrorCode::RecoveryPullFailed,
    ErrorCode::NoVendorKey,
    ErrorCode::LicenceUnreadable,
    ErrorCode::LicenceNotGenuine,
    ErrorCode::LicenceForAnotherPc,
    ErrorCode::LicenceExpired,
    ErrorCode::UpdateNotGenuine,
    ErrorCode::FileNotOpened,
    ErrorCode::FileTypeNotRead,
    ErrorCode::AlreadyAdded,
    ErrorCode::HeldBack,
    ErrorCode::ClockOff,
];

fn pretty(view: &impl Serialize) -> String {
    serde_json::to_string_pretty(view).unwrap() + "\n"
}

fn after_one_window_pass(pc: &mut Pc) -> SyncStatusView {
    let app = pc.app.take().unwrap();
    let window = WindowTick::start(app.clone(), Duration::from_hours(1), Routes::new(), Addresses::new()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while app.sync_status().unwrap().last_pass.is_none() {
        assert!(Instant::now() < deadline, "the window never ran its first pass");
        std::thread::sleep(Duration::from_millis(10));
    }
    let status = app.sync_status().unwrap();
    window.stop();
    assert!(Arc::try_unwrap(app).is_ok(), "the tick still holds the app");
    pc.restart();
    status
}

fn plain_chunk<'a>(heading_path: &'a [String], text: &'a str) -> NewChunk<'a> {
    NewChunk {
        page: Some(PageNo::MIN),
        heading_path,
        text,
        goes_on: false,
        ocr_used: false,
        ocr_confidence: None,
        embedding: None,
    }
}

/// The tender once the HSE lead has answered all but the pass/fail requirement, and the Bid
/// Manager has opened a missing item for Finance's.
fn scripted_views() -> Vec<(&'static str, String)> {
    let mut team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let hse_gate = gate(&team.hse_lead, hse_section());
    let others: Vec<ReqId> = common::requirements_of(&team.hse_lead, hse_section())
        .iter()
        .map(|r| r.req_id)
        .filter(|r| *r != hse_gate)
        .collect();
    team.set_clocks("2027-02-02T09:00:00Z");
    answer(&team.hse_lead, workpack_id, hse_section(), "HSE plan, version 1", &others);
    let missing = MissingItemOpened {
        item_id: id(800),
        req_id: gate(&team.finance_lead, finance_section()),
        brief: text("Bank-issued bid security, 2% of the tender price"),
        required_format: Some("PDF".into()),
        standard_ref: None,
        source_hint: Some("Ask the bank's trade finance desk".into()),
        owner_key_id: team.finance_lead.key_id,
        due_date: Some(date("2027-03-01")),
    };
    team.bid_manager.app().execute(workpack_id, EventBody::MissingItemOpened(missing)).unwrap();
    team.sync_all();
    team.set_clocks("2027-02-02T12:00:00Z");
    let sync_status = after_one_window_pass(&mut team.hse_lead);
    let lead = team.hse_lead.app();
    let authority = team.authority.app();
    let mut views = vec![
        ("session", pretty(&lead.session().unwrap())),
        ("sync_status", pretty(&sync_status)),
        ("authority_desk", pretty(&authority.authority_desk(tender_id()).unwrap())),
        ("my_section", pretty(&lead.my_section(tender_id(), None).unwrap())),
        ("this_pc", pretty(&lead.this_pc().unwrap())),
        ("errors", pretty(&ERROR_CODES.map(CommandError::new))),
    ];
    let hse_req =
        lead.my_section(tender_id(), None).unwrap().requirements.into_iter().find(|r| r.req_id == hse_gate).unwrap();
    let source_hash = sha(77);
    let local_file = SourceFile {
        file_id: id(901),
        folder_id: id(902),
        path: std::path::Path::new("/home/lead/PastBids/ISO-45001-2027-Certificate.pdf"),
        sha256: &source_hash,
        size: 4096,
        modified_at: ts("2027-02-01T08:00:00Z"),
        margins: "",
    };
    let safety_heading = ["Safety Certification".to_owned()];
    lead.index_local_file(
        &local_file,
        &[plain_chunk(
            &safety_heading,
            "Valid ISO 45001 occupational health and safety certificate for pipeline construction.",
        )],
    )
    .unwrap();
    authority
        .save_suggestion(tender_id(), &checked_suggestion(hse_gate, indexed_certificate(&team.authority)))
        .unwrap();
    lead.save_proven_set_item_view("yard-hse-plan.pdf", "Use the 2025 yard plan").unwrap();
    lead.hand_over_proven_set_view().unwrap();
    views.extend([
        ("proven_set_archive", pretty(&authority.proven_set_archive_view().unwrap())),
        ("source_page", pretty(&lead.source_page(hse_req.doc_id, hse_req.page).unwrap())),
        ("readiness_detail", pretty(&authority.readiness_detail(tender_id()).unwrap())),
        ("final_polish", pretty(&authority.final_polish(tender_id()).unwrap())),
        ("draft_outcomes", pretty(&every_draft_outcome())),
        ("alerts_delivery", pretty(&authority.alerts_delivery(tender_id()).unwrap())),
        ("heritage_search", pretty(&lead.heritage_search(tender_id(), "ISO 45001").unwrap())),
    ]);
    views.extend(pilot_views(authority));
    // The certificate names nobody, so nobody could accept it once the organisation has names.
    authority.decide_suggestion(tender_id(), id(910), true, "The draft leaves the date of expiry open").unwrap();
    let names = authority.set_organisation_names_view(vec!["Kestrel Marine".to_owned()], Vec::new()).unwrap();
    views.push(("organisation_names", pretty(&names)));
    make_ready(&team, workpack_id);
    authority.release_bid(tender_id()).unwrap();
    team.sync_all();
    let released = team.bid_manager.app().change_trace(tender_id()).unwrap().changes;
    let accepted_at = released.iter().find(|c| matches!(c.what, TracedWhat::TextDecided { .. })).unwrap().at;
    let about = AiOutput::InsertedText { accepted_at };
    let old_date = doubt(&team, hse_gate, about, DoubtKind::WeakSource, "The register has another date");
    let release = lead.my_section(tender_id(), None).unwrap().release.unwrap();
    let mine = lead.review_release(tender_id(), hse_section(), release.approval_id, false).unwrap();
    team.sync_all();
    views.extend([
        ("my_section_released", pretty(&mine)),
        ("authority_desk_released", pretty(&authority.authority_desk(tender_id()).unwrap())),
    ]);
    // The next round goes without the text, and a clause has moved.
    settle(&team, old_date, Found::Struck, "The register is right");
    authority.move_requirement(tender_id(), hse_req.req_id, finance_section()).unwrap();
    make_ready(&team, workpack_id);
    authority.release_bid(tender_id()).unwrap();
    team.sync_all();
    views.push(("my_section_without_a_text", pretty(&lead.my_section(tender_id(), None).unwrap())));
    views.extend(views_of_doubts(&team));
    views.push(("offered_passages", offered_passages()));
    views.extend(views_of_the_library());
    views.extend(views_of_operations());
    views
}

/// The Bid Manager searches and checks the layout with a library that has a rule for the place of the tender.
fn views_of_the_library() -> [(&'static str, String); 3] {
    let team = Team::enrolled();
    let app = team.bid_manager.app();
    let here =
        TenderCreated { jurisdiction: Some("Exampleland".to_owned()), ..tender(team.authority.app().device_id()) };
    let workpack_id = app.open_work_pack(here).unwrap();
    let sources = vec![
        library_source("Procurement Act", Some("Exampleland"), "The bidder shall submit the Form of Declaration."),
        library_source("Other Act", Some("Otherland"), "The bidder shall submit the Form of Oath."),
        library_source("Open standard", None, "Each CV shall not exceed 2 pages."),
    ];
    let folder = team.root.path().join("library");
    std::fs::create_dir(&folder).unwrap();
    let (path, vendor) = library_file(&folder, 3, sources);
    let format = folder.join("format.md");
    std::fs::write(&format, "9.1 The bid shall not exceed 40 pages.\n9.2 The file name shall be LOT2-BID.docx.\n")
        .unwrap();
    app.ingest_tender_file_view(workpack_id, &format, None).unwrap();
    [
        ("installed_library", pretty(&app.install_library_file_view(&path, &vendor).unwrap())),
        ("heritage_search_in_the_library", pretty(&app.heritage_search(workpack_id, "declaration").unwrap())),
        ("layout_check", pretty(&app.layout_check_view(workpack_id).unwrap())),
    ]
}

/// A lead chooses the folders of their own PC, and the Authority closes the tender.
fn views_of_operations() -> [(&'static str, String); 2] {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let lead = team.hse_lead.app();
    for (name, allow) in [("Past bids", true), ("Drafts", false)] {
        let folder = team.root.path().join(name);
        std::fs::create_dir(&folder).unwrap();
        lead.save_heritage_folder_view(folder.to_str().unwrap(), allow).unwrap();
    }
    let closed = team.authority.app();
    let closed = closed.record_outcome_detailed_view(
        workpack_id,
        "no_bid",
        "Too dear",
        80,
        60,
        None,
        None,
        Some(LossReason::Price),
    );
    let mut overview = closed.unwrap();
    // It says how the disk of this PC is encrypted.
    overview.disk_encryption =
        DiskEncryptionStatus { encrypted: true, method: "BitLocker".to_owned(), enforced: false };
    [("heritage_folders", pretty(&lead.heritage_folders_view().unwrap())), ("operations_overview", pretty(&overview))]
}

/// The Bid Manager offers a certificate that names the organisation.
fn offered_passages() -> String {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    team.authority.app().set_organisation_names_view(vec!["Kestrel Marine".to_owned()], Vec::new()).unwrap();
    team.sync_all();
    let certificate = [("iso-45001.txt", "ISO 45001 certificate HS-4471 of Kestrel Marine, issued by Bureau Veritas.")];
    index_files(&team.bid_manager, &team.root.path().join("bid-manager"), &certificate);
    offer(&team, workpack_id, gate(&team.hse_lead, hse_section()), "ISO 45001 certificate").unwrap();
    pretty(&team.authority.app().offers(workpack_id).unwrap())
}

/// The Bid Manager calls something wrong.
fn doubt(team: &Team, req_id: ReqId, about: AiOutput, kind: DoubtKind, note: &str) -> DoubtId {
    team.bid_manager.app().raise_doubt(tender_id(), req_id, about, kind, text(note)).unwrap();
    team.sync_all();
    team.authority.app().authority_desk(tender_id()).unwrap().doubts.last().unwrap().doubt_id
}

fn settle(team: &Team, doubt_id: DoubtId, found: Found, reason: &str) {
    team.authority.app().settle_doubt(tender_id(), doubt_id, found, &text(reason)).unwrap();
}

/// One requirement is corrected, one is struck, and one doubt is still open.
fn views_of_doubts(team: &Team) -> [(&'static str, String); 4] {
    let hse = requirements_of(&team.hse_lead, hse_section());
    let prices = requirements_of(&team.finance_lead, finance_section()).last().unwrap().req_id;
    let reading = |req_id, kind, note| doubt(team, req_id, AiOutput::Reading, kind, note);
    let years = reading(hse[1].req_id, DoubtKind::WrongWords, "The page says three years");
    let quote = text("The bidder shall state lost time injury statistics for the last three years.");
    settle(team, years, Found::Corrected { quote, binding: Binding::Required }, "Read on the page");
    let currency = reading(prices, DoubtKind::NotInSource, "The page names no currency");
    settle(team, currency, Found::Struck, "It is an example");
    reading(hse[0].req_id, DoubtKind::WrongMeaning, "The page asks for an outline only");
    let authority = team.authority.app();
    [
        ("authority_desk_doubted", pretty(&authority.authority_desk(tender_id()).unwrap())),
        ("my_section_doubted", pretty(&team.hse_lead.app().my_section(tender_id(), None).unwrap())),
        ("change_trace", pretty(&authority.change_trace(tender_id()).unwrap())),
        ("change_trace_bid_manager", pretty(&team.bid_manager.app().change_trace(tender_id()).unwrap())),
    ]
}

/// A suggestion from the certificate that the HSE lead holds, past every check.
fn checked_suggestion(req_id: ReqId, source_ref: NonEmptyText) -> Suggestion {
    let mut suggestion = Suggestion::propose(
        id(910),
        req_id,
        1,
        text("Our ISO 45001 occupational health and safety certificate is valid through 2030."),
        text("Section 6.2 — Safety Certification"),
        Origin::OwnRecord,
        vec![SuggestionSource {
            source_ref,
            page: Some(PageNo::MIN),
            doc_date: Some(date("2027-02-01")),
            stale: false,
            title: Some(text("ISO-45001-2027-Certificate.pdf")),
            passage: Some(text(
                "Valid ISO 45001 occupational health and safety certificate for pipeline construction.",
            )),
            offered_by: None,
        }],
    );
    suggestion
        .record_checks(Checks { freshness: true, confidentiality: true, consistency: true, coverage: true })
        .unwrap();
    suggestion
}

/// Every answer that the interface can get when it asks for a suggestion, and every finding.
fn every_draft_outcome() -> Vec<DraftOutcome> {
    let fact = || "250 staff".to_owned();
    let stale = [DatedFact::Prices, DatedFact::Headcount, DatedFact::Certificates, DatedFact::ProjectValues];
    let mut findings = vec![
        Finding::NotInSource { fact: fact() },
        Finding::ConflictsWithDraft { fact: fact() },
        Finding::NamesOtherClient { name: "Harbour Authority".to_owned() },
        Finding::PersonalData,
        Finding::Ended { until: "31 December 2025".to_owned() },
        Finding::NoSource,
    ];
    findings.extend(stale.map(|kind| Finding::Stale { fact: fact(), kind }));
    let checks = Checks { freshness: false, confidentiality: false, consistency: false, coverage: false };
    let failed = GapReason::FailedChecks(Verdict { checks, findings, stale_sources: Vec::new() });
    let gaps = [GapReason::NoProvenContent, GapReason::NoAnswerInSources, GapReason::ReplyRejected, failed];
    let mut outcomes = vec![DraftOutcome::Suggested { suggestion_id: id(910) }];
    outcomes.extend(gaps.map(DraftOutcome::from));
    outcomes.push(DraftOutcome::Gap { reason: "only_files_of_others", findings: Vec::new() });
    outcomes
}

/// The screen after both evaluators sent their sheets back.
fn with_scores(metrics: PilotMetricsView) -> PilotMetricsView {
    let score = |evaluator, polished_bp, is_within_gap| BlindScoreView {
        tender_id: tender_id(),
        title: "Gas Pipeline EPC, Lot 2".to_owned(),
        round: 1,
        evaluator,
        original_bp: 7_150,
        polished_bp,
        rail_bp: 9_210,
        agreed_gap_bp: 1_000,
        is_within_gap,
        no_answer_found: u32::from(!is_within_gap),
    };
    PilotMetricsView {
        blind_test: BlindTestView {
            state: BlindTestState::Ready,
            agreed_gap_bp: Some(1_000),
            scored: vec![1, 2],
            has_packs: true,
        },
        blind_scores: vec![score(1, 8_800, true), score(2, 8_050, false)],
        ..metrics
    }
}

fn pilot_views(authority: &App) -> [(&'static str, String); 3] {
    let metrics = authority.pilot_metrics(tender_id()).unwrap();
    let sheets = [
        BlindSheetView::Recorded { evaluator: 1 },
        BlindSheetView::NotOurs,
        BlindSheetView::Unfinished { rows: vec![3, 7] },
    ];
    [
        ("pilot_metrics", pretty(&metrics)),
        ("blind_sheets", pretty(&sheets)),
        ("pilot_metrics_scored", pretty(&with_scores(metrics))),
    ]
}

#[test]
fn the_committed_fixtures_are_exactly_what_the_core_replies() {
    let bless = std::env::var_os("KOTEV_BLESS_FIXTURES").is_some();
    for (name, json) in scripted_views() {
        let path = fixture(name);
        if bless {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &json).unwrap();
        } else {
            let committed = std::fs::read_to_string(&path).unwrap_or_default();
            assert!(committed == json, "{name}.json drifted from the core's reply; rerun with KOTEV_BLESS_FIXTURES=1");
        }
    }
}

#[test]
fn c_05_a_lead_sees_their_section_scored_exactly_as_the_desk_scores_it() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let hse_gate = gate(&team.hse_lead, hse_section());
    let lead = team.hse_lead.app();
    team.set_clocks("2027-02-02T09:00:00Z");
    lead.set_section_publishable(hse_section(), true).unwrap();
    let version_id = lead.publish_version(workpack_id, hse_section(), b"HSE plan").unwrap();
    let certificate = ManifestEntry {
        req_id: hse_gate,
        status: RequirementStatus::Met,
        evidence: vec![evidence(1, Some("2027-02-10"))],
    };
    let manifest = ManifestPublished { version_id, entries: vec![certificate] };
    lead.execute(workpack_id, EventBody::ManifestPublished(manifest)).unwrap();
    team.sync_all();
    team.set_clocks("2027-02-26T09:00:00Z");

    let desk = team.authority.app().authority_desk(tender_id()).unwrap();
    let mine = lead.my_section(tender_id(), None).unwrap();
    let on_desk = desk.readiness.sections.iter().find(|s| s.section_id == hse_section()).unwrap();
    assert_eq!(&mine.readiness, on_desk);
    assert_eq!(mine.rule, desk.readiness.rule);
    let line = mine.readiness.lines.iter().find(|l| l.req_id == hse_gate).unwrap();
    assert_eq!((line.reason, line.blocks_gate), (ScoreReason::MetButEvidenceExpired, true));
}

#[test]
fn the_scripted_views_are_the_same_on_every_run() {
    assert_eq!(scripted_views(), scripted_views());
}

#[test]
fn extended_desktop_commands_enforce_authority_scope_c_04_c_10_c_11_c_19_and_fr_41() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let authority = team.authority.app();
    let lead = team.hse_lead.app();

    // Readiness detail, Final Polish, Alerts, and Pilot Metrics succeed for Authority and fail for Department Lead.
    let detail = authority.readiness_detail(workpack_id).unwrap();
    assert_ne!(detail.documents.len(), 0);
    assert!(
        detail.documents.iter().all(|d| !d.file_name.as_str().contains('/') && !d.file_name.as_str().contains('\\'))
    );
    assert_eq!(lead.readiness_detail(workpack_id).unwrap_err().code, ErrorCode::NotAllowed);

    let polish = authority.final_polish(workpack_id).unwrap();
    assert!(polish.blocked && polish.open_gates > 0);
    assert_eq!(authority.release_bid(workpack_id).unwrap_err().code, ErrorCode::Refused);
    assert_eq!(lead.final_polish(workpack_id).unwrap_err().code, ErrorCode::NotAllowed);
    assert_eq!(lead.release_bid(workpack_id).unwrap_err().code, ErrorCode::NotAllowed);

    let alerts = authority.alerts_delivery(workpack_id).unwrap();
    assert_ne!(alerts.schedule.len(), 0);
    assert_eq!(lead.alerts_delivery(workpack_id).unwrap_err().code, ErrorCode::NotAllowed);

    let pilot = authority.pilot_metrics(workpack_id).unwrap();
    assert_eq!(pilot.dataset_kind, "synthetic");
    assert!(pilot.models.iter().any(|m| m.name.as_str() == "bge-m3-q8_0.gguf" && m.pin_state == "pinned"));
    assert_eq!(lead.pilot_metrics(workpack_id).unwrap_err().code, ErrorCode::NotAllowed);

    // Source page returns display name only (C-19), clauses on the requested page, and blocks
    // another department's page from a department lead (C-11).
    let hse_gate = gate(&team.hse_lead, hse_section());
    let finance_gate = gate(&team.finance_lead, finance_section());
    let mine = lead.my_section(workpack_id, None).unwrap();
    let gate_req = mine.requirements.iter().find(|r| r.req_id == hse_gate).unwrap();
    let finance_ws = team.finance_lead.app().my_section(workpack_id, None).unwrap();
    let finance_req = finance_ws.requirements.iter().find(|r| r.req_id == finance_gate).unwrap();
    let page = lead.source_page(gate_req.doc_id, gate_req.page).unwrap();
    assert!(!page.file_name.as_str().contains('/') && !page.file_name.as_str().contains('\\'));
    assert!(page.clauses.iter().any(|c| c.req_id == hse_gate));
    assert!(page.clauses.iter().all(|c| c.req_id != finance_gate));
    assert_ne!(finance_req.page, gate_req.page);
    assert_eq!(lead.source_page(finance_req.doc_id, finance_req.page).unwrap_err().code, ErrorCode::NotAllowed);

    // FR-86 publish switch publishes a section version. Met without a document in date counts half and closes no gate
    // (C-04), while attach_evidence with unexpired evidence marks it Met and resolves the missing item.
    let published = lead.set_section_publishable_view(workpack_id, hse_section(), true).unwrap();
    assert_eq!(published.section.status, kotev_domain::tender::SectionStatus::Published);
    let search = lead.heritage_search(workpack_id, "ISO 45001").unwrap();
    assert_eq!(search.query, "ISO 45001");
    let claimed = lead.update_requirement_status(workpack_id, hse_gate, RequirementStatus::Met).unwrap();
    let line = claimed.readiness.lines.iter().find(|line| line.req_id == hse_gate).unwrap();
    assert_eq!((line.score, line.blocks_gate, claimed.readiness.gate_open), (Score::Half, true, 1));
    lead.log_missing_item(workpack_id, hse_gate, text("Renewed ISO 45001 PDF")).unwrap();
    let after_attach = lead
        .attach_evidence(kotev_desktop::views::AttachEvidenceInput {
            tender_id: workpack_id,
            req_id: hse_gate,
            content_hash: kotev_testkit::fixtures::sha(42),
            form: kotev_domain::tender::EvidenceForm::WholeFile,
            doc_date: Some(date("2027-02-15")),
            expires_on: Some(date("2030-02-14")),
        })
        .unwrap();
    assert_eq!(after_attach.readiness.gate_open, 0);
    // Sync to Authority and verify the logged missing item was resolved.
    team.sync_all();
    let desk_after = authority.authority_desk(workpack_id).unwrap();
    assert!(desk_after.missing_items.iter().all(|m| m.req_id != hse_gate || !m.status.is_open()));
    let toggled_private = lead.set_section_publishable_view(workpack_id, hse_section(), false).unwrap();
    assert_eq!(toggled_private.section.status, kotev_domain::tender::SectionStatus::Drafting);
    assert_eq!(
        lead.my_section(workpack_id, None).unwrap().section.status,
        kotev_domain::tender::SectionStatus::Drafting
    );
    assert_eq!(
        lead.update_requirement_status(workpack_id, hse_gate, RequirementStatus::PartlyMet).unwrap_err().code,
        ErrorCode::NotAllowed
    );
    assert_eq!(
        lead.log_missing_item(workpack_id, hse_gate, text("Private missing item")).unwrap_err().code,
        ErrorCode::NotAllowed
    );
    assert_eq!(
        lead.attach_evidence(kotev_desktop::views::AttachEvidenceInput {
            tender_id: workpack_id,
            req_id: hse_gate,
            content_hash: kotev_testkit::fixtures::sha(43),
            form: kotev_domain::tender::EvidenceForm::WholeFile,
            doc_date: Some(date("2027-02-15")),
            expires_on: None,
        })
        .unwrap_err()
        .code,
        ErrorCode::NotAllowed
    );
}

#[test]
fn c_19_heritage_search_strips_paths_and_returns_fts_hits() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let lead = team.hse_lead.app();

    let hash = sha(88);
    let file = SourceFile {
        file_id: id(920),
        folder_id: id(921),
        path: std::path::Path::new("C:\\Users\\tunde\\Secret\\Renewed_ISO_45001.pdf"),
        sha256: &hash,
        size: 2048,
        modified_at: ts("2027-02-10T08:00:00Z"),
        margins: "",
    };
    lead.index_local_file(
        &file,
        &[NewChunk {
            page: Some(PageNo::MIN),
            heading_path: &[],
            text: "Renewed ISO 45001 certificate valid for onshore gas pipeline works.",
            goes_on: false,
            ocr_used: false,
            ocr_confidence: None,
            embedding: None,
        }],
    )
    .unwrap();
    let found = lead.heritage_search(workpack_id, "ISO 45001").unwrap();
    assert_eq!(found.hits.len(), 1);
    assert_eq!(found.hits[0].title.as_str(), "Renewed_ISO_45001.pdf");
    assert_eq!(found.hits[0].content_hash, hash);
}

#[test]
fn c_09_persisted_suggestions_enforce_sources_checks_deduplication_and_finality() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let authority = team.authority.app();
    let hse_gate = gate(&team.hse_lead, hse_section());

    let certificate = indexed_certificate(&team.authority);
    let mut good = Suggestion::propose(
        id(930),
        hse_gate,
        1,
        text("Renewed ISO 45001 certificate enclosed."),
        text("Section 6.2"),
        Origin::OwnRecord,
        vec![
            SuggestionSource {
                source_ref: certificate.clone(),
                page: Some(PageNo::MIN),
                doc_date: None,
                stale: false,
                title: None,
                passage: None,
                offered_by: None,
            },
            SuggestionSource {
                source_ref: certificate,
                page: Some(PageNo::MIN),
                doc_date: None,
                stale: false,
                title: None,
                passage: None,
                offered_by: None,
            },
        ],
    );
    good.record_checks(Checks { freshness: true, confidentiality: true, consistency: true, coverage: true }).unwrap();
    authority.save_suggestion(workpack_id, &good).unwrap();

    let mut unsourced = Suggestion::propose(
        id(931),
        hse_gate,
        1,
        text("Zero incidents claimed without source."),
        text("Section 6.3"),
        Origin::OwnRecord,
        vec![],
    );
    unsourced
        .record_checks(Checks { freshness: true, confidentiality: true, consistency: true, coverage: true })
        .unwrap();
    authority.save_suggestion(workpack_id, &unsourced).unwrap();

    assert_eq!(
        authority.decide_suggestion(workpack_id, id(931), true, "The draft names no certificate").unwrap_err().code,
        ErrorCode::Refused
    );
    let after_accept =
        authority.decide_suggestion(workpack_id, id(930), true, "The draft names no certificate").unwrap();
    let accepted = after_accept.suggestions.iter().find(|s| s.suggestion_id == id(930)).unwrap();
    assert_eq!(accepted.state, "accepted");
    assert_eq!(accepted.sources.len(), 1);
    assert_eq!(authority.decide_suggestion(workpack_id, id(930), false, "").unwrap_err().code, ErrorCode::Refused);
}

#[test]
fn c_12_alerts_delivery_reads_persisted_sqlite_reminders_and_logs() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let authority = team.authority.app();

    let _ = authority.deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:00:00Z")).unwrap();
    team.set_clocks("2027-03-03T15:01:00Z");
    let _ = authority.deliver_due(&[], &Addresses::new(), ts("2027-03-03T15:01:00Z")).unwrap();
    let alerts = authority.alerts_delivery(workpack_id).unwrap();
    assert_ne!(alerts.schedule.len(), 0);
    assert_ne!(alerts.deliveries.len(), 0);
    assert!(alerts.deliveries.iter().any(|d| {
        d.outcome == "escalated_desk"
            && d.error_code.as_ref().map(kotev_domain::tender::NonEmptyText::as_str) == Some("NO_ROUTE")
    }));
    assert!(
        alerts
            .schedule
            .iter()
            .any(|s| s.error_code.as_ref().map(kotev_domain::tender::NonEmptyText::as_str) == Some("NO_ROUTE"))
    );
}
