//! Runs one golden tender through the engine the way the product does.
//!
//! 1. The Bid Manager creates the tender with one section per department and adds its documents.
//! 2. The sectionaliser scans and extracts each main and annex document, and the extraction is
//!    applied through the domain. Each addendum is extracted and diffed against the requirements
//!    of the document it amends, and that diff is applied too.
//! 3. The Authority confirms the deadline, which opens the tender.
//! 4. For each requirement the organisation holds evidence for, the owner of the section the
//!    engine routed it to publishes a version and a manifest that claims the status with that
//!    evidence. The domain refuses a "met" without unexpired evidence, so "met" is earned here
//!    exactly as it is in the product. Evidence for a requirement the engine did not extract has
//!    nowhere to go and is not attached.
//! 5. Each golden question is asked in the asker's own words through `answer_with_embedder_cached`, on `asked_on`.

use std::collections::BTreeMap;

use jiff::tz::TimeZone;
use kotev_app::ports::{Embedder, ParsedDocument, TextGenerator};
use kotev_domain::DomainError;
use kotev_domain::event::{
    DeadlineConfirmed, DocumentAdded, EventBody, ManifestEntry, ManifestPublished, SectionSeed, TenderCreated,
};
use kotev_domain::ids::{DocId, EvidenceId, ReqId, SectionId};
use kotev_domain::org::Department;
use kotev_domain::tender::{DocKind, EvidenceForm, EvidenceRef, RequirementStatus, Sha256Hex};
use kotev_domain::time::UtcMillis;
use kotev_sectionalizer::{
    ClauseVectorCache, ExtractError, Question, answer_with_embedder_cached, diff_addendum, draft_tender_record,
    extract, scan, scan_addendum,
};
use kotev_testkit::World;
use kotev_testkit::fakes::SeqIds;
use kotev_testkit::fixtures::{sha, text};
use thiserror::Error;

use crate::golden::{Claim, GoldenDocKind, GoldenTender};
use crate::score::{Asked, Extracted, Observed, Status, assign};

/// Why a golden tender could not be run. Either is a fault in the harness or the engine, never a
/// score: a run that stops is reported, not counted.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum RunError {
    #[error("the domain refused an event the harness wrote: {0}")]
    Refused(#[from] DomainError),
    #[error("the extraction failed: {0}")]
    Extract(#[from] ExtractError),
    #[error("a golden date is outside the range the clock holds")]
    DateOutOfRange,
}

/// Runs `golden` through the sectionaliser and the domain and records what the engine did.
///
/// `model` is the local model port. `None` is the keyword fallback the product uses when no model
/// runs, and is what CI measures until a local model runs there. A real `TextGenerator` plugs in
/// here unchanged.
pub fn run_tender(golden: &GoldenTender, model: Option<&dyn TextGenerator>) -> Result<Observed, RunError> {
    run_tender_with_embedder(golden, model, None)
}

/// Runs `golden` with an optional local embedder for gated semantic question fallback.
pub fn run_tender_with_embedder(
    golden: &GoldenTender,
    model: Option<&dyn TextGenerator>,
    embedder: Option<&dyn Embedder>,
) -> Result<Observed, RunError> {
    run_tender_with_options(golden, model, embedder, true)
}

/// Runs `golden` with explicit control over per-tender clause-embedding reuse.
pub fn run_tender_with_options(
    golden: &GoldenTender,
    model: Option<&dyn TextGenerator>,
    embedder: Option<&dyn Embedder>,
    use_embed_cache: bool,
) -> Result<Observed, RunError> {
    let mut world = World::new();
    world.now = morning_of(golden.received_on)?;
    let sections = create_tender(&mut world)?;

    let mut doc_ids: Vec<DocId> = Vec::new();
    let mut parsed: Vec<ParsedDocument> = Vec::new();
    let mut addenda = 0;
    for (n, document) in golden.documents.iter().enumerate() {
        let kind = match document.kind {
            GoldenDocKind::Main => DocKind::Main,
            GoldenDocKind::Annex => DocKind::Annex,
            GoldenDocKind::Addendum { .. } => {
                addenda += 1;
                DocKind::Addendum { addendum_no: addenda }
            }
        };
        let doc_id: DocId = world.fresh();
        let pages = u32::try_from(document.pages.len()).ok();
        world.try_write(
            world.bid_manager,
            EventBody::DocumentAdded(DocumentAdded {
                doc_id,
                file_name: text("golden document"),
                sha256: fingerprint(n),
                pages,
                kind,
                readability: document.readability,
            }),
        )?;
        doc_ids.push(doc_id);
        parsed.push(ParsedDocument {
            sha256: fingerprint(n),
            pages: document.pages.clone(),
            margins: String::new(),
            ocr_provenance: document.ocr_provenance.clone(),
        });
    }

    let mut review_by_req: BTreeMap<ReqId, Vec<String>> = BTreeMap::new();
    for (n, ((document, doc), doc_id)) in (0_u64..).zip(golden.documents.iter().zip(&parsed).zip(&doc_ids)) {
        let ids = SeqIds::from(10_000_000 + n * 1_000_000);
        let scanned = match document.kind {
            GoldenDocKind::Main | GoldenDocKind::Annex => scan(doc),
            GoldenDocKind::Addendum { .. } => scan_addendum(doc),
        };
        let extraction = extract(*doc_id, doc, &scanned, &sections, model, &ids)?;
        for (req_id, reasons) in &extraction.review {
            review_by_req.insert(*req_id, reasons.iter().map(|r| r.as_str().to_owned()).collect());
        }
        let event = match document.kind {
            GoldenDocKind::Main | GoldenDocKind::Annex => extraction.event,
            GoldenDocKind::Addendum { amends, scope } => {
                let state = world.state();
                let amended = doc_ids.get(amends).copied();
                let live = state.requirements.values().filter(|r| Some(r.doc_id) == amended);
                diff_addendum(live, &extraction, &draft_tender_record(doc), scope, None).event
            }
        };
        world.try_write(world.bid_manager, EventBody::RequirementsExtracted(event))?;
    }

    world.try_write(
        world.authority,
        EventBody::DeadlineConfirmed(DeadlineConfirmed {
            deadline: World::deadline(),
            submission_method: text("electronicSubmission"),
        }),
    )?;

    let state = world.state();
    let live = state.requirements.values().filter(|r| r.is_live());
    let department_of: BTreeMap<SectionId, Department> =
        state.sections.values().map(|s| (s.section_id, s.department)).collect();
    let (extracted, req_ids): (Vec<Extracted>, Vec<ReqId>) = live
        .filter_map(|r| {
            let extracted = Extracted {
                document: doc_ids.iter().position(|d| *d == r.doc_id)?,
                page: r.page,
                clause: r.clause_ref.clone(),
                quote: r.quote.as_str().to_owned(),
                department: *department_of.get(&r.section_id)?,
                mandatory: r.mandatory,
                pass_fail: r.pass_fail,
                review_reasons: review_by_req.remove(&r.req_id).unwrap_or_default(),
            };
            Some((extracted, r.req_id))
        })
        .unzip();

    attach_evidence(&mut world, golden, &assign(&golden.requirements, &extracted), &req_ids)?;

    let state = world.state();
    let answers = answer_questions(&state, golden, &req_ids, embedder, use_embed_cache);
    Ok(Observed { extracted, answers })
}

fn answer_questions(
    state: &kotev_domain::state::TenderState,
    golden: &GoldenTender,
    req_ids: &[ReqId],
    embedder: Option<&dyn Embedder>,
    use_embed_cache: bool,
) -> Vec<Asked> {
    let mut cache = ClauseVectorCache::new();
    golden
        .questions
        .iter()
        .map(|q| {
            let reply = answer_with_embedder_cached(
                state,
                Question::Text(&q.ask),
                golden.asked_on,
                embedder,
                use_embed_cache.then_some(&mut cache),
            );
            Asked {
                status: match reply.status {
                    kotev_sectionalizer::AnswerStatus::Met => Status::Met,
                    kotev_sectionalizer::AnswerStatus::PartlyMet => Status::PartlyMet,
                    kotev_sectionalizer::AnswerStatus::NotMet => Status::NotMet,
                    kotev_sectionalizer::AnswerStatus::NotFound => Status::NotFound,
                },
                extracted: reply.req_id.and_then(|id| req_ids.iter().position(|r| *r == id)),
                confidence: reply.confidence,
            }
        })
        .collect()
}

fn morning_of(date: kotev_domain::time::PlainDate) -> Result<UtcMillis, RunError> {
    let at = TimeZone::UTC.to_timestamp(date.at(8, 0, 0, 0)).map_err(|_| RunError::DateOutOfRange)?;
    Ok(UtcMillis::new(at.as_millisecond())?)
}

/// A distinct, well-formed fingerprint per index. The domain refuses two documents with one.
fn fingerprint(n: usize) -> Sha256Hex {
    Sha256Hex::parse(&format!("{n:064x}")).unwrap_or_else(|_| sha(0))
}

/// A tender with one section per department. The two leads of the scripted world own them all:
/// who owns a section changes no answer.
fn create_tender(world: &mut World) -> Result<BTreeMap<Department, SectionId>, DomainError> {
    let mut sections =
        BTreeMap::from([(Department::Hse, world.hse_section), (Department::Finance, world.finance_section)]);
    for department in [Department::QaQc, Department::CoreTechnical, Department::LegalHrNationalContent] {
        sections.insert(department, world.fresh());
    }
    let seeds = sections
        .iter()
        .map(|(department, section_id)| SectionSeed {
            section_id: *section_id,
            department: *department,
            owner_key_id: if matches!(department, Department::Hse | Department::QaQc) {
                world.hse_lead
            } else {
                world.finance_lead
            },
        })
        .collect();
    let org_id = world.fresh();
    world.try_write(
        world.bid_manager,
        EventBody::TenderCreated(TenderCreated {
            org_id,
            title: text("Golden tender"),
            buyer: None,
            reference_no: None,
            jurisdiction: None,
            sequencer: world.device(world.authority),
            sections: seeds,
        }),
    )?;
    Ok(sections)
}

/// Each section owner publishes one version and one manifest claiming the golden evidence for
/// the requirements in that section.
fn attach_evidence(
    world: &mut World,
    golden: &GoldenTender,
    paired: &[Option<usize>],
    req_ids: &[ReqId],
) -> Result<(), DomainError> {
    let state = world.state();
    let mut by_section: BTreeMap<SectionId, Vec<ManifestEntry>> = BTreeMap::new();
    for (n, holding) in golden.evidence.iter().enumerate() {
        let Some(req_id) = paired.get(holding.requirement).copied().flatten().and_then(|i| req_ids.get(i)) else {
            continue;
        };
        let Some(section_id) = state.requirements.get(req_id).map(|r| r.section_id) else {
            continue;
        };
        let evidence = EvidenceRef {
            evidence_id: world.fresh::<EvidenceId>(),
            form: EvidenceForm::WholeFile,
            content_hash: fingerprint(n + 1_000),
            doc_date: None,
            expires_on: holding.expires_on,
        };
        let status = match holding.claim {
            Claim::Met => RequirementStatus::Met,
            Claim::PartlyMet => RequirementStatus::PartlyMet,
        };
        by_section.entry(section_id).or_default().push(ManifestEntry {
            req_id: *req_id,
            status,
            evidence: vec![evidence],
        });
    }
    for (section_id, entries) in by_section {
        let Some(owner) = state.sections.get(&section_id).map(|s| s.owner_key_id) else {
            continue;
        };
        let version = world.version_body(section_id);
        let version_id = version.version_id;
        world.try_write(owner, EventBody::SectionVersionPublished(version))?;
        world.try_write(owner, EventBody::ManifestPublished(ManifestPublished { version_id, entries }))?;
    }
    Ok(())
}
