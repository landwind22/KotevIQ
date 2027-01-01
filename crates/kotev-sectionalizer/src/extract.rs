//! Assembles the `RequirementsExtracted` event body: verify each quote (rule C-03, pipeline
//! step 4), classify it, route it to a section, and give it an identifier and a weight of one.

use std::collections::{BTreeMap, BTreeSet};

use kotev_app::ports::{IdGenerator, ParsedDocument, TextGenerator};
use kotev_domain::event::{NewRequirement, RequirementsExtracted};
use kotev_domain::ids::{DocId, ReqId, SectionId};
use kotev_domain::org::Department;
use kotev_domain::tender::{NonEmptyText, PageNo, Weight};
use thiserror::Error;

use crate::candidates::{Candidate, Instruction, Scan, Stripped};
use crate::classify::{ReviewReason, classify};
use crate::critical_fields::{CriticalField, detect_critical_fields};
use crate::text::PageText;

/// Longer candidates are dropped: no tender sentence runs this long, but a parsing fault can.
pub const MAX_QUOTE_CHARS: usize = 2_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ExtractError {
    #[error("the tender has no sections to route requirements to")]
    NoSections,
}

/// Why a candidate was dropped. A dropped candidate is never repaired.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropReason {
    /// The quote is not on its cited page word for word (C-03).
    QuoteNotOnPage,
    /// The cited page is not in the document.
    PageMissing,
    TooLong,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dropped {
    pub page: PageNo,
    pub quote: String,
    pub reason: DropReason,
}

/// One extraction run over one document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extraction {
    pub event: RequirementsExtracted,
    /// Why each flagged requirement needs the Bid Manager. Every low-confidence item is here.
    pub review: BTreeMap<ReqId, BTreeSet<ReviewReason>>,
    /// High-consequence EPC values detected inside each emitted requirement quote.
    pub critical_fields: BTreeMap<ReqId, Vec<CriticalField>>,
    pub stripped: Vec<Stripped>,
    pub dropped: Vec<Dropped>,
    /// Clauses an addendum says no longer apply.
    pub deletions: Vec<Instruction>,
    /// Clauses an addendum restates with new text.
    pub amendments: Vec<Instruction>,
}

/// Rule C-03: the candidate's quote, if it appears word for word on its cited page. `page` is
/// that page prepared once with [`PageText::new`], or `None` when the document has no such page.
pub fn verify_quote(page: Option<&PageText>, candidate: &Candidate) -> Result<NonEmptyText, DropReason> {
    if candidate.quote.chars().count() > MAX_QUOTE_CHARS {
        return Err(DropReason::TooLong);
    }
    if !page.ok_or(DropReason::PageMissing)?.contains(&candidate.quote) {
        return Err(DropReason::QuoteNotOnPage);
    }
    NonEmptyText::new(&candidate.quote).map_err(|_| DropReason::QuoteNotOnPage)
}

/// Turns a scan of `doc` into the event body. `sections` maps each department to its section in
/// this tender. The output never carries a status: the domain starts each requirement as
/// assigned, or as extracted when its confidence is low.
pub fn extract(
    doc_id: DocId,
    doc: &ParsedDocument,
    scan: &Scan,
    sections: &BTreeMap<Department, SectionId>,
    model: Option<&dyn TextGenerator>,
    ids: &dyn IdGenerator,
) -> Result<Extraction, ExtractError> {
    let fallback = *sections.values().next().ok_or(ExtractError::NoSections)?;
    let mut requirements = Vec::new();
    let mut review = BTreeMap::new();
    let mut critical_fields = BTreeMap::new();
    let mut dropped = Vec::new();
    // Candidates come in page order, so one prepared page at a time is enough.
    let mut prepared: Option<(PageNo, Option<PageText>)> = None;
    for candidate in &scan.candidates {
        if prepared.as_ref().is_none_or(|(number, _)| *number != candidate.page) {
            let page = doc.pages.iter().find(|p| p.number == candidate.page).map(|p| PageText::new(&p.text));
            prepared = Some((candidate.page, page));
        }
        let page = prepared.as_ref().and_then(|(_, page)| page.as_ref());
        let quote = match verify_quote(page, candidate) {
            Ok(quote) => quote,
            Err(reason) => {
                dropped.push(Dropped { page: candidate.page, quote: candidate.quote.clone(), reason });
                continue;
            }
        };
        let mut class = classify(candidate, model);
        let section_id = if let Some(section) = sections.get(&class.department) {
            *section
        } else {
            class.flag(ReviewReason::NoSectionForDepartment);
            class.shared.iter().find_map(|d| sections.get(d).copied()).unwrap_or(fallback)
        };
        let shared_with: BTreeSet<SectionId> =
            class.shared.iter().filter_map(|d| sections.get(d).copied()).filter(|s| *s != section_id).collect();
        let req_id: ReqId = ids.next().into();
        requirements.push(NewRequirement {
            req_id,
            section_id,
            shared_with,
            clause_ref: candidate.clause_ref.clone(),
            page: candidate.page,
            quote,
            kind: candidate.kind,
            mandatory: class.mandatory,
            pass_fail: class.pass_fail,
            condition: class.condition,
            weight: Weight::ONE,
            confidence: Some(class.confidence),
        });
        if !class.review.is_empty() {
            review.insert(req_id, class.review);
        }
        let fields = detect_critical_fields(requirements.last().map_or("", |r: &NewRequirement| r.quote.as_str()));
        if !fields.is_empty() {
            critical_fields.insert(req_id, fields);
        }
    }
    Ok(Extraction {
        event: RequirementsExtracted { doc_id, requirements, superseded: Vec::new() },
        review,
        critical_fields,
        stripped: scan.stripped.clone(),
        dropped,
        deletions: scan.deletions.clone(),
        amendments: scan.amendments.clone(),
    })
}
