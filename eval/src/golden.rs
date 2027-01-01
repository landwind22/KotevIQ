//! The golden-tender format and its strict parser. `eval/README.md` documents the format.
//!
//! A golden file is written by hand, so every rule the README states is checked here and a
//! broken rule is an error that names the line. A case is never skipped silently: a malformed
//! golden set that ran quietly would report a score for tenders it never read.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io;
use std::ops::Range;
use std::path::Path;

use kotev_app::ports::{DocumentParser, OcrProvenance, ParsedPage, PortErrorKind};
use kotev_domain::org::Department;
use kotev_domain::tender::{PageNo, ReadabilityReport};
use kotev_domain::time::PlainDate;
use kotev_sectionalizer::AddendumScope;
use serde::Deserialize;
use thiserror::Error;
use toml::Spanned;
use toml::value::Datetime;

/// The data file inside each golden tender folder.
pub const DATA_FILE: &str = "golden.toml";

/// Which golden tenders a run reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Set {
    /// Tenders marked `smoke = true`: run on every pull request.
    Smoke,
    /// Every tender: run on every release.
    Full,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoldenTender {
    /// The folder name.
    pub id: String,
    pub synthetic: bool,
    pub smoke: bool,
    /// The departments attach their evidence on this date.
    pub received_on: PlainDate,
    /// The questions are asked on this date.
    pub asked_on: PlainDate,
    pub documents: Vec<GoldenDocument>,
    /// The team's reference list, as the tender stands after every addendum.
    pub requirements: Vec<Reference>,
    pub evidence: Vec<Holding>,
    pub questions: Vec<GoldenQuestion>,
    pub table_checks: Vec<TableCheck>,
}

/// An expected Markdown pipe-table row to verify OCR table reconstruction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableCheck {
    pub id: String,
    pub document: usize,
    pub page: PageNo,
    pub cells: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoldenDocument {
    pub id: String,
    pub kind: GoldenDocKind,
    pub from_file: bool,
    pub readability: ReadabilityReport,
    pub ocr_provenance: Option<OcrProvenance>,
    pub pages: Vec<ParsedPage>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoldenDocKind {
    Main,
    Annex,
    /// `amends` indexes an earlier main or annex document.
    Addendum {
        amends: usize,
        scope: AddendumScope,
    },
}

/// One row of the reference list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    pub id: String,
    /// Index into [`GoldenTender::documents`].
    pub document: usize,
    pub page: PageNo,
    pub clause: Option<String>,
    pub quote: String,
    pub mandatory: bool,
    pub pass_fail: bool,
    pub department: Department,
}

/// What the organisation claims for one requirement, with the evidence it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Holding {
    /// Index into [`GoldenTender::requirements`].
    pub requirement: usize,
    pub claim: Claim,
    pub expires_on: Option<PlainDate>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Claim {
    Met,
    PartlyMet,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoldenQuestion {
    pub id: String,
    /// The question in the asker's own words.
    pub ask: String,
    pub expect: Expect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expect {
    /// A decoy: the tender does not hold this requirement.
    NotFound,
    /// `requirement` indexes [`GoldenTender::requirements`].
    Found { requirement: usize, status: ExpectedStatus },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExpectedStatus {
    Met,
    PartlyMet,
    NotMet,
}

impl GoldenTender {
    /// The status the evidence earns on `asked_on`, by the scoring rule (C-04): "met" counts only
    /// with unexpired evidence, "partly met" counts as it is, no claim is "not met".
    pub fn implied_status(&self, requirement: usize) -> ExpectedStatus {
        match self.evidence.iter().find(|h| h.requirement == requirement) {
            Some(Holding { claim: Claim::Met, expires_on, .. })
                if expires_on.is_none_or(|expiry| expiry >= self.asked_on) =>
            {
                ExpectedStatus::Met
            }
            Some(Holding { claim: Claim::PartlyMet, .. }) => ExpectedStatus::PartlyMet,
            _ => ExpectedStatus::NotMet,
        }
    }
}

/// Where in a golden tender a problem is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Location {
    /// The tender folder as a whole.
    Folder,
    /// A line of `golden.toml`, counted from 1.
    Line(usize),
    /// A file or folder of one document's pages.
    Pages { document: String, entry: String },
}

impl fmt::Display for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Folder => f.write_str("folder"),
            Self::Line(line) => write!(f, "{DATA_FILE} line {line}"),
            Self::Pages { document, entry } => write!(f, "document {document}, {entry}"),
        }
    }
}

/// A golden tender that cannot be read as written.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("golden tender {tender}: {at}: {problem}")]
pub struct GoldenError {
    pub tender: String,
    pub at: Location,
    pub problem: Problem,
}

/// Every rule `eval/README.md` lists, as the error for breaking it.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum Problem {
    #[error("cannot be read ({0})")]
    Io(io::ErrorKind),
    #[error("{0}")]
    Syntax(String),
    #[error("a date must be a plain date such as 2027-01-11")]
    NotADate,
    #[error("asked_on is before received_on")]
    AskedBeforeReceived,
    #[error("there is no main document")]
    NoMainDocument,
    #[error("the id {0} is used twice")]
    DuplicateId(String),
    #[error("no document has the id {0}")]
    UnknownDocument(String),
    #[error("no requirement has the id {0}")]
    UnknownRequirement(String),
    #[error("an addendum needs amends and scope")]
    AddendumIncomplete,
    #[error("only an addendum takes amends and scope")]
    NotAnAddendum,
    #[error("an addendum amends an earlier main or annex document")]
    AmendsNotEarlierDocument,
    #[error("page {page} is listed in ocr_pages or cited, but the document has {pages} pages")]
    PageOutOfRange { page: u32, pages: usize },
    #[error("a page file is named by its page number, such as 3.txt")]
    PageFileName,
    #[error("page {0} is missing")]
    PageMissing(u32),
    #[error("page {0} appears twice")]
    PageTwice(u32),
    #[error("the document has no pages")]
    NoPages,
    #[error("the text is empty")]
    EmptyText,
    #[error("the quote is not on its page word for word")]
    QuoteNotOnPage,
    #[error("pass_fail = true needs mandatory = true")]
    PassFailNotMandatory,
    #[error("the requirement already has evidence")]
    EvidenceTwice,
    #[error("the evidence expired before received_on, so the domain refuses the claim")]
    ExpiredOnReceipt,
    #[error("a decoy (no requirement) must expect not_found")]
    DecoyNotNotFound,
    #[error("a question with a requirement cannot expect not_found")]
    FoundExpectsNotFound,
    #[error("expect is {expected:?} but the evidence on asked_on earns {implied:?}")]
    ExpectDisagreesWithEvidence { expected: ExpectedStatus, implied: ExpectedStatus },
    #[error("the tender needs at least one mandatory requirement, one decoy and one other question")]
    TooFewCases,
    #[error("document file path must be a relative path inside the tender folder")]
    InvalidDocumentPath,
    #[error("a document with file cannot also list ocr_pages")]
    OcrPagesWithFile,
    #[error("a document with file requires --worker or --worker-bin")]
    WorkerRequired,
    #[error("worker failed to parse document ({0:?})")]
    WorkerParse(PortErrorKind),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    tender: Spanned<RawTender>,
    #[serde(default)]
    document: Vec<Spanned<RawDocument>>,
    #[serde(default)]
    requirement: Vec<Spanned<RawRequirement>>,
    #[serde(default)]
    evidence: Vec<Spanned<RawEvidence>>,
    #[serde(default)]
    question: Vec<Spanned<RawQuestion>>,
    #[serde(default)]
    table_check: Vec<Spanned<RawTableCheck>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTableCheck {
    id: String,
    document: String,
    page: u32,
    cells: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTender {
    synthetic: bool,
    smoke: bool,
    received_on: Spanned<Datetime>,
    asked_on: Spanned<Datetime>,
    #[serde(default)]
    #[allow(dead_code, reason = "free text for the reader of the golden file")]
    note: Option<String>,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum RawKind {
    Main,
    Annex,
    Addendum,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum RawScope {
    Partial,
    Reissue,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawDocument {
    id: String,
    kind: RawKind,
    #[serde(default)]
    file: Option<String>,
    #[serde(default)]
    ocr_pages: Vec<u32>,
    amends: Option<String>,
    scope: Option<RawScope>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRequirement {
    id: String,
    document: String,
    page: u32,
    clause: Option<String>,
    quote: String,
    mandatory: bool,
    pass_fail: bool,
    department: Department,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawEvidence {
    requirement: String,
    claim: Claim,
    expires_on: Option<Spanned<Datetime>>,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum RawExpect {
    Met,
    PartlyMet,
    NotMet,
    NotFound,
}

impl RawExpect {
    const fn status(self) -> Option<ExpectedStatus> {
        match self {
            Self::Met => Some(ExpectedStatus::Met),
            Self::PartlyMet => Some(ExpectedStatus::PartlyMet),
            Self::NotMet => Some(ExpectedStatus::NotMet),
            Self::NotFound => None,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawQuestion {
    id: String,
    ask: String,
    requirement: Option<String>,
    expect: RawExpect,
}

/// Reads one document's page texts, in page order, given the document id.
pub type PageReader<'a> = dyn Fn(&str) -> Result<Vec<String>, (String, Problem)> + 'a;

/// Reads every golden tender in `dir` that belongs to `set`, sorted by folder name. Each
/// sub-folder of `dir` is a tender; plain files beside them are ignored.
pub fn load_set(dir: &Path, set: Set) -> Result<Vec<GoldenTender>, GoldenError> {
    load_set_with_parser(dir, set, None)
}

/// Variant of [`load_set`] that parses `file = "..."` documents through `parser`.
pub fn load_set_with_parser(
    dir: &Path,
    set: Set,
    parser: Option<&dyn DocumentParser>,
) -> Result<Vec<GoldenTender>, GoldenError> {
    let unreadable = |problem| GoldenError { tender: String::from("(golden folder)"), at: Location::Folder, problem };
    let entries = std::fs::read_dir(dir).map_err(|e| unreadable(Problem::Io(e.kind())))?;
    let mut folders = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| unreadable(Problem::Io(e.kind())))?;
        if entry.file_type().map_err(|e| unreadable(Problem::Io(e.kind())))?.is_dir() {
            folders.push(entry.path());
        }
    }
    folders.sort();
    let mut tenders = Vec::new();
    for folder in folders {
        let tender = load_tender_with_parser(&folder, parser)?;
        if set == Set::Full || tender.smoke {
            tenders.push(tender);
        }
    }
    Ok(tenders)
}

/// Reads one golden tender folder.
pub fn load_tender(folder: &Path) -> Result<GoldenTender, GoldenError> {
    load_tender_with_parser(folder, None)
}

/// Reads one golden tender folder, parsing `file = "..."` documents through `parser`.
pub fn load_tender_with_parser(
    folder: &Path,
    parser: Option<&dyn DocumentParser>,
) -> Result<GoldenTender, GoldenError> {
    let id = folder.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let source = std::fs::read_to_string(folder.join(DATA_FILE)).map_err(|e| GoldenError {
        tender: id.clone(),
        at: Location::Line(1),
        problem: Problem::Io(e.kind()),
    })?;
    parse_with_context(&id, &source, &|document| read_pages(&folder.join(document)), Some(folder), parser)
}

fn read_pages(dir: &Path) -> Result<Vec<String>, (String, Problem)> {
    let folder_error = |e: io::Error| (String::from("folder"), Problem::Io(e.kind()));
    let mut pages: BTreeMap<u32, String> = BTreeMap::new();
    for entry in std::fs::read_dir(dir).map_err(folder_error)? {
        let entry = entry.map_err(folder_error)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let number = name
            .strip_suffix(".txt")
            .filter(|stem| !stem.is_empty() && stem.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|stem| stem.parse::<u32>().ok())
            .filter(|n| *n > 0)
            .ok_or_else(|| (name.clone(), Problem::PageFileName))?;
        let text = std::fs::read_to_string(entry.path()).map_err(|e| (name.clone(), Problem::Io(e.kind())))?;
        if pages.insert(number, text).is_some() {
            return Err((name, Problem::PageTwice(number)));
        }
    }
    if pages.is_empty() {
        return Err((String::from("folder"), Problem::NoPages));
    }
    for (expected, number) in (1..).zip(pages.keys()) {
        if *number != expected {
            return Err((format!("{expected}.txt"), Problem::PageMissing(expected)));
        }
    }
    Ok(pages.into_values().collect())
}

/// Parses `golden.toml` source for the tender `id`, reading each document's pages through `pages`.
pub fn parse(id: &str, source: &str, pages: &PageReader<'_>) -> Result<GoldenTender, GoldenError> {
    parse_with_context(id, source, pages, None, None)
}

fn parse_with_context(
    id: &str,
    source: &str,
    pages: &PageReader<'_>,
    folder: Option<&Path>,
    parser: Option<&dyn DocumentParser>,
) -> Result<GoldenTender, GoldenError> {
    let p = Parser { id, source };
    let raw: RawFile = toml::from_str(source).map_err(|e| {
        let line = e.span().map_or(1, |span| p.line_of(&span));
        p.fail_at(Location::Line(line), Problem::Syntax(e.message().trim().to_owned()))
    })?;
    let tender_span = raw.tender.span();
    let tender = raw.tender.into_inner();
    let received_on = p.date(&tender.received_on)?;
    let asked_on = p.date(&tender.asked_on)?;
    if asked_on < received_on {
        return Err(p.fail(&tender.asked_on.span(), Problem::AskedBeforeReceived));
    }

    let mut documents = Vec::new();
    for spanned in raw.document {
        let document = p.document(&spanned, &documents, pages, folder, parser)?;
        documents.push(document);
    }
    if !documents.iter().any(|d| d.kind == GoldenDocKind::Main) {
        return Err(p.fail(&tender_span, Problem::NoMainDocument));
    }
    let mut requirements = Vec::new();
    for spanned in raw.requirement {
        let requirement = p.requirement(&spanned, &requirements, &documents)?;
        requirements.push(requirement);
    }
    let mut golden = GoldenTender {
        id: id.to_owned(),
        synthetic: tender.synthetic,
        smoke: tender.smoke,
        received_on,
        asked_on,
        documents,
        requirements,
        evidence: Vec::new(),
        questions: Vec::new(),
        table_checks: Vec::new(),
    };
    for spanned in raw.evidence {
        let holding = p.holding(&spanned, &golden)?;
        golden.evidence.push(holding);
    }
    for spanned in raw.question {
        let question = p.question(&spanned, &golden)?;
        golden.questions.push(question);
    }
    for spanned in raw.table_check {
        let check = p.table_check(&spanned, &golden)?;
        golden.table_checks.push(check);
    }

    let has_mandatory = golden.requirements.iter().any(|r| r.mandatory);
    let has_decoy = golden.questions.iter().any(|q| q.expect == Expect::NotFound);
    let has_found = golden.questions.iter().any(|q| q.expect != Expect::NotFound);
    if !(has_mandatory && has_decoy && has_found) {
        return Err(p.fail(&tender_span, Problem::TooFewCases));
    }
    Ok(golden)
}

struct Parser<'a> {
    id: &'a str,
    source: &'a str,
}

impl Parser<'_> {
    fn line_of(&self, span: &Range<usize>) -> usize {
        self.source.get(..span.start).map_or(1, |head| head.matches('\n').count() + 1)
    }

    fn fail_at(&self, at: Location, problem: Problem) -> GoldenError {
        GoldenError { tender: self.id.to_owned(), at, problem }
    }

    fn fail(&self, span: &Range<usize>, problem: Problem) -> GoldenError {
        self.fail_at(Location::Line(self.line_of(span)), problem)
    }

    fn date(&self, value: &Spanned<Datetime>) -> Result<PlainDate, GoldenError> {
        plain_date(value.get_ref()).ok_or_else(|| self.fail(&value.span(), Problem::NotADate))
    }

    fn document(
        &self,
        spanned: &Spanned<RawDocument>,
        earlier: &[GoldenDocument],
        pages: &PageReader<'_>,
        folder: Option<&Path>,
        parser: Option<&dyn DocumentParser>,
    ) -> Result<GoldenDocument, GoldenError> {
        let (span, doc) = (spanned.span(), spanned.get_ref());
        if earlier.iter().any(|d| d.id == doc.id) {
            return Err(self.fail(&span, Problem::DuplicateId(doc.id.clone())));
        }
        let kind = match (doc.kind, &doc.amends, doc.scope) {
            (RawKind::Main, None, None) => GoldenDocKind::Main,
            (RawKind::Annex, None, None) => GoldenDocKind::Annex,
            (RawKind::Main | RawKind::Annex, _, _) => return Err(self.fail(&span, Problem::NotAnAddendum)),
            (RawKind::Addendum, Some(target), Some(scope)) => GoldenDocKind::Addendum {
                amends: earlier
                    .iter()
                    .position(|d| d.id == *target && !matches!(d.kind, GoldenDocKind::Addendum { .. }))
                    .ok_or_else(|| self.fail(&span, Problem::AmendsNotEarlierDocument))?,
                scope: match scope {
                    RawScope::Partial => AddendumScope::Partial,
                    RawScope::Reissue => AddendumScope::Reissue,
                },
            },
            (RawKind::Addendum, _, _) => return Err(self.fail(&span, Problem::AddendumIncomplete)),
        };
        if let Some(rel) = doc.file.as_deref() {
            return self.document_from_file(&span, doc, kind, rel, folder, parser);
        }
        let texts = pages(&doc.id)
            .map_err(|(entry, problem)| self.fail_at(Location::Pages { document: doc.id.clone(), entry }, problem))?;
        let ocr: BTreeSet<u32> = doc.ocr_pages.iter().copied().collect();
        if let Some(page) = ocr.iter().find(|p| **p == 0 || usize::try_from(**p).map_or(true, |n| n > texts.len())) {
            return Err(self.fail(&span, Problem::PageOutOfRange { page: *page, pages: texts.len() }));
        }
        let pages = (1..)
            .zip(texts)
            .filter_map(|(n, text)| {
                PageNo::new(n).map(|number| ParsedPage {
                    number,
                    text,
                    heading_path: Vec::new(),
                    ocr_used: ocr.contains(&n),
                    ocr_confidence: None,
                    page_kind: if ocr.contains(&n) {
                        kotev_app::ports::PageKind::Scan
                    } else {
                        kotev_app::ports::PageKind::Native
                    },
                    blocks: Vec::new(),
                })
            })
            .collect();
        Ok(GoldenDocument {
            id: doc.id.clone(),
            kind,
            from_file: false,
            readability: ReadabilityReport::default(),
            ocr_provenance: None,
            pages,
        })
    }

    fn document_from_file(
        &self,
        span: &Range<usize>,
        doc: &RawDocument,
        kind: GoldenDocKind,
        rel: &str,
        folder: Option<&Path>,
        parser: Option<&dyn DocumentParser>,
    ) -> Result<GoldenDocument, GoldenError> {
        if !doc.ocr_pages.is_empty() {
            return Err(self.fail(span, Problem::OcrPagesWithFile));
        }
        let rel_path = Path::new(rel);
        let rel_ok = !rel.trim().is_empty()
            && !rel_path.is_absolute()
            && rel_path
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_) | std::path::Component::CurDir));
        if !rel_ok {
            return Err(self.fail(span, Problem::InvalidDocumentPath));
        }
        let Some(base_folder) = folder else {
            return Err(self.fail(span, Problem::InvalidDocumentPath));
        };
        let canon_folder =
            std::fs::canonicalize(base_folder).map_err(|_| self.fail(span, Problem::InvalidDocumentPath))?;
        let canon_file = std::fs::canonicalize(base_folder.join(rel_path))
            .map_err(|_| self.fail(span, Problem::InvalidDocumentPath))?;
        if !canon_file.starts_with(&canon_folder) || !canon_file.is_file() {
            return Err(self.fail(span, Problem::InvalidDocumentPath));
        }
        let Some(worker) = parser else {
            return Err(self.fail(span, Problem::WorkerRequired));
        };
        let readability =
            worker.preflight(&canon_file).map_err(|err| self.fail(span, Problem::WorkerParse(err.kind)))?;
        if readability.password_protected {
            return Err(self.fail(span, Problem::WorkerParse(PortErrorKind::Denied)));
        }
        let parsed = worker.parse(&canon_file).map_err(|err| self.fail(span, Problem::WorkerParse(err.kind)))?;
        if parsed.pages.is_empty() {
            return Err(self
                .fail_at(Location::Pages { document: doc.id.clone(), entry: String::from("file") }, Problem::NoPages));
        }
        Ok(GoldenDocument {
            id: doc.id.clone(),
            kind,
            from_file: true,
            readability,
            ocr_provenance: parsed.ocr_provenance,
            pages: parsed.pages,
        })
    }

    fn requirement(
        &self,
        spanned: &Spanned<RawRequirement>,
        earlier: &[Reference],
        documents: &[GoldenDocument],
    ) -> Result<Reference, GoldenError> {
        let (span, req) = (spanned.span(), spanned.get_ref());
        if earlier.iter().any(|r| r.id == req.id) {
            return Err(self.fail(&span, Problem::DuplicateId(req.id.clone())));
        }
        let (document, doc) = documents
            .iter()
            .enumerate()
            .find(|(_, d)| d.id == req.document)
            .ok_or_else(|| self.fail(&span, Problem::UnknownDocument(req.document.clone())))?;
        let page = doc
            .pages
            .iter()
            .find(|p| p.number.get() == req.page)
            .ok_or_else(|| self.fail(&span, Problem::PageOutOfRange { page: req.page, pages: doc.pages.len() }))?;
        if req.quote.trim().is_empty() {
            return Err(self.fail(&span, Problem::EmptyText));
        }
        if !doc.from_file && !on_page(&req.quote, &page.text) {
            return Err(self.fail(&span, Problem::QuoteNotOnPage));
        }
        if req.pass_fail && !req.mandatory {
            return Err(self.fail(&span, Problem::PassFailNotMandatory));
        }
        Ok(Reference {
            id: req.id.clone(),
            document,
            page: page.number,
            clause: req.clause.clone(),
            quote: req.quote.clone(),
            mandatory: req.mandatory,
            pass_fail: req.pass_fail,
            department: req.department,
        })
    }

    fn requirement_index(&self, golden: &GoldenTender, id: &str, span: &Range<usize>) -> Result<usize, GoldenError> {
        golden
            .requirements
            .iter()
            .position(|r| r.id == id)
            .ok_or_else(|| self.fail(span, Problem::UnknownRequirement(id.to_owned())))
    }

    fn holding(&self, spanned: &Spanned<RawEvidence>, golden: &GoldenTender) -> Result<Holding, GoldenError> {
        let (span, held) = (spanned.span(), spanned.get_ref());
        let requirement = self.requirement_index(golden, &held.requirement, &span)?;
        if golden.evidence.iter().any(|h| h.requirement == requirement) {
            return Err(self.fail(&span, Problem::EvidenceTwice));
        }
        let expires_on = held.expires_on.as_ref().map(|value| self.date(value)).transpose()?;
        if expires_on.is_some_and(|expiry| expiry < golden.received_on) {
            return Err(self.fail(&span, Problem::ExpiredOnReceipt));
        }
        Ok(Holding { requirement, claim: held.claim, expires_on })
    }

    fn question(&self, spanned: &Spanned<RawQuestion>, golden: &GoldenTender) -> Result<GoldenQuestion, GoldenError> {
        let (span, q) = (spanned.span(), spanned.get_ref());
        if golden.questions.iter().any(|existing| existing.id == q.id) {
            return Err(self.fail(&span, Problem::DuplicateId(q.id.clone())));
        }
        if q.ask.trim().is_empty() {
            return Err(self.fail(&span, Problem::EmptyText));
        }
        let expect = match (&q.requirement, q.expect.status()) {
            (None, None) => Expect::NotFound,
            (None, Some(_)) => return Err(self.fail(&span, Problem::DecoyNotNotFound)),
            (Some(_), None) => return Err(self.fail(&span, Problem::FoundExpectsNotFound)),
            (Some(id), Some(status)) => {
                let requirement = self.requirement_index(golden, id, &span)?;
                let implied = golden.implied_status(requirement);
                if implied != status {
                    return Err(self.fail(&span, Problem::ExpectDisagreesWithEvidence { expected: status, implied }));
                }
                Expect::Found { requirement, status }
            }
        };
        Ok(GoldenQuestion { id: q.id.clone(), ask: q.ask.clone(), expect })
    }

    fn table_check(&self, spanned: &Spanned<RawTableCheck>, golden: &GoldenTender) -> Result<TableCheck, GoldenError> {
        let (span, check) = (spanned.span(), spanned.get_ref());
        if golden.table_checks.iter().any(|existing| existing.id == check.id) {
            return Err(self.fail(&span, Problem::DuplicateId(check.id.clone())));
        }
        let (document, doc) = golden
            .documents
            .iter()
            .enumerate()
            .find(|(_, d)| d.id == check.document)
            .ok_or_else(|| self.fail(&span, Problem::UnknownDocument(check.document.clone())))?;
        let page =
            doc.pages.iter().find(|p| p.number.get() == check.page).ok_or_else(|| {
                self.fail(&span, Problem::PageOutOfRange { page: check.page, pages: doc.pages.len() })
            })?;
        if check.id.trim().is_empty() || check.cells.is_empty() || check.cells.iter().any(|cell| cell.trim().is_empty())
        {
            return Err(self.fail(&span, Problem::EmptyText));
        }
        Ok(TableCheck { id: check.id.clone(), document, page: page.number, cells: check.cells.clone() })
    }
}

fn plain_date(value: &Datetime) -> Option<PlainDate> {
    let date = value.date.filter(|_| value.time.is_none() && value.offset.is_none())?;
    PlainDate::new(i16::try_from(date.year).ok()?, i8::try_from(date.month).ok()?, i8::try_from(date.day).ok()?).ok()
}

/// Whether a hand-written quote is on its page: whitespace runs count as one space, and a word
/// broken by a hyphen at a line end may be written whole or with its hyphen.
///
/// This check is written apart from the sectionaliser's own verifier on purpose, so a fault in the
/// engine's tolerance cannot make a bad golden quote look valid.
pub fn on_page(quote: &str, page: &str) -> bool {
    let quote = quote.split_whitespace().collect::<Vec<_>>().join(" ");
    !quote.is_empty() && [false, true].into_iter().any(|keep_hyphen| flatten(page, keep_hyphen).contains(&quote))
}

fn flatten(page: &str, keep_hyphen: bool) -> String {
    let mut out = String::new();
    let mut after_blank = true;
    for line in page.lines().map(str::trim) {
        if line.is_empty() {
            after_blank = true;
            continue;
        }
        let mut tail = out.chars().rev();
        let broken_word = !after_blank
            && tail.next() == Some('-')
            && tail.next().is_some_and(char::is_alphabetic)
            && line.starts_with(char::is_alphabetic);
        if broken_word {
            if !keep_hyphen {
                out.pop();
            }
        } else if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(line);
        after_blank = false;
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}
