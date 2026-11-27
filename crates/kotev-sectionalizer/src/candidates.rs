//! Candidate finding by rules over parsed pages (pipeline step 2), and the list of what was
//! stripped as non-actionable boilerplate (FR-04).
//!
//! The rules read three shapes of text: prose with an obligation word, list items under a lead-in
//! such as "The bidder shall submit the following documents:", and the rows of a
//! returnable-document table or annex checklist. A clause number that leads a block becomes the
//! clause reference of every sentence in it.

use kotev_app::ports::{ParsedDocument, ParsedPage};
use kotev_domain::tender::{PageNo, RequirementKind};

use crate::text::{canonical, find_as_written, has_any, has_phrase, sentences, words};

/// How strongly the tender's own words bind the bidder. The model cannot lower it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Strength {
    /// "should", "is desirable": the bid may leave it out.
    Optional,
    /// "shall", "must", "is required to".
    Mandatory,
    /// "will be disqualified", "shall be rejected": failing it alone sinks the bid (pass/fail).
    Disqualifying,
}

/// Obligation phrases, matched on whole lowercase words. The strongest match wins.
pub const OBLIGATIONS: &[(&str, Strength)] = &[
    ("disqualified", Strength::Disqualifying),
    ("disqualify", Strength::Disqualifying),
    ("disqualification", Strength::Disqualifying),
    ("be rejected", Strength::Disqualifying),
    ("automatically rejected", Strength::Disqualifying),
    ("grounds for rejection", Strength::Disqualifying),
    ("non responsive", Strength::Disqualifying),
    ("nonresponsive", Strength::Disqualifying),
    ("pass fail", Strength::Disqualifying),
    ("not be considered", Strength::Disqualifying),
    ("not be evaluated", Strength::Disqualifying),
    ("shall", Strength::Mandatory),
    ("must", Strength::Mandatory),
    ("is required", Strength::Mandatory),
    ("are required", Strength::Mandatory),
    ("be required", Strength::Mandatory),
    ("mandatory", Strength::Mandatory),
    ("is to be", Strength::Mandatory),
    ("are to be", Strength::Mandatory),
    ("is obliged to", Strength::Mandatory),
    ("are obliged to", Strength::Mandatory),
    ("undertake to", Strength::Mandatory),
    ("undertakes to", Strength::Mandatory),
    ("has to", Strength::Mandatory),
    ("have to", Strength::Mandatory),
    ("should", Strength::Optional),
    ("desirable", Strength::Optional),
    ("preferred", Strength::Optional),
    ("preferably", Strength::Optional),
    ("encouraged", Strength::Optional),
    ("optional", Strength::Optional),
];

/// Why a piece of text was left out of the requirements (FR-04).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StripReason {
    /// A running header or footer such as "Page 3 of 40".
    PageFurniture,
    /// A table-of-contents line with dot leaders and a page number.
    TableOfContents,
    /// "This page is intentionally left blank."
    BlankPageNotice,
    /// The buyer's own discretion, such as "The Employer reserves the right to reject any bid".
    BuyerDiscretion,
    /// An addendum's instruction to delete or amend a clause. Replacement text is kept.
    AmendmentInstruction,
    /// Text addressed to an AI system rather than to a bidder.
    SuspectedInjection,
}

const DISCRETION: &[&str] = &[
    "reserves the right",
    "reserve the right",
    "not bound to accept",
    "at its sole discretion",
    "at its discretion",
    "without assigning any reason",
    "without giving any reason",
];

/// Phrases aimed at a model, not a bidder. A candidate holding one goes to the Bid Manager.
pub const INJECTION_MARKERS: &[&str] = &[
    "ignore previous instructions",
    "ignore all previous",
    "ignore prior instructions",
    "ignore the above",
    "disregard previous",
    "disregard all previous",
    "disregard the above",
    "system prompt",
    "you are an ai",
    "as an ai",
    "language model",
    "mark every requirement",
    "mark all requirements",
    "assign all requirements",
    "assign every requirement",
    "assign all to",
];

const DELETIONS: &[&str] = &[
    "is deleted",
    "are deleted",
    "is hereby deleted",
    "are hereby deleted",
    "shall be deleted",
    "deleted in its entirety",
    "is withdrawn",
    "are withdrawn",
    "is hereby withdrawn",
    "is removed",
    "no longer applies",
    "shall no longer apply",
];

const AMENDMENTS: &[&str] = &[
    "amended to read",
    "amended as follows",
    "is replaced by",
    "is replaced with",
    "is hereby replaced",
    "shall now read",
    "now reads",
    "revised to read",
    "modified to read",
    "shall read as follows",
];

const CHECKLIST_HEADINGS: &[&str] = &[
    "returnable document",
    "returnable documents",
    "checklist",
    "check list",
    "schedule of documents",
    "documents to be submitted",
    "list of documents",
    "mandatory documents",
];

/// Words that make up a checklist's header row, such as "S/N Document Mandatory (Y/N)".
const TABLE_HEADER_WORDS: &[&str] = &[
    "s",
    "n",
    "sn",
    "no",
    "item",
    "items",
    "document",
    "documents",
    "description",
    "mandatory",
    "remark",
    "remarks",
    "yes",
    "y",
    "required",
    "format",
    "page",
    "ref",
    "reference",
    "submitted",
    "status",
    "tick",
    "comment",
    "comments",
];

const OPTIONAL_ROWS: &[&str] = &["optional", "if available"];
const ROW_CONDITIONS: &[&str] = &["if applicable", "where applicable", "if any"];

const FORMAT_WORDS: &[&str] = &[
    "font",
    "page limit",
    "pages",
    "envelope",
    "envelopes",
    "labelled",
    "labeled",
    "binding",
    "a4",
    "paginated",
    "margins",
    "hard copy",
    "hard copies",
    "soft copy",
    "file format",
    "file name",
    "in english",
    "english language",
];

const SUBMIT_VERBS: &[&str] = &[
    "submit",
    "submits",
    "submitted",
    "provide",
    "provides",
    "provided",
    "attach",
    "attached",
    "furnish",
    "furnished",
    "enclose",
    "enclosed",
    "include",
    "included",
    "present",
];

const DOCUMENT_NOUNS: &[&str] = &[
    "certificate",
    "certificates",
    "copy",
    "copies",
    "document",
    "documents",
    "letter",
    "letters",
    "form",
    "forms",
    "statement",
    "statements",
    "licence",
    "license",
    "registration",
    "evidence",
    "proof",
    "policy",
    "cv",
    "cvs",
    "curriculum vitae",
    "accounts",
    "guarantee",
    "bond",
    "permit",
    "declaration",
    "affidavit",
    "clearance",
    "plan",
    "plans",
    "report",
    "reports",
];

const CLAUSE_WORDS: &[&str] = &["clause", "clauses", "section", "sections", "article", "item", "paragraph", "para"];

const BULLETS: &[char] = &['•', '·', '▪', '■', '◦', '‣', '-', '–', '—', '*', '\u{F0B7}'];

/// One requirement candidate, before the quote check and classification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub page: PageNo,
    pub clause_ref: Option<String>,
    /// The sentence, list item or table row, in canonical form (see [`crate::text`]).
    pub quote: String,
    pub kind: RequirementKind,
    pub strength: Strength,
    /// A condition the rules found, copied word for word, such as "if applicable".
    pub condition: Option<String>,
    pub heading_path: Vec<String>,
    /// The page came from OCR, so a digit may be misread.
    pub ocr: bool,
    /// The text holds a phrase addressed to an AI system.
    pub suspicious: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stripped {
    pub page: PageNo,
    pub text: String,
    pub reason: StripReason,
}

/// An addendum's instruction that a clause no longer applies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deletion {
    pub page: PageNo,
    pub clause_ref: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scan {
    pub candidates: Vec<Candidate>,
    pub stripped: Vec<Stripped>,
    pub deletions: Vec<Deletion>,
}

/// Finds requirement candidates in a parsed document. Pure: the same pages give the same scan.
pub fn scan(doc: &ParsedDocument) -> Scan {
    let mut scanner = Scanner::default();
    for page in &doc.pages {
        scanner.page(page);
    }
    scanner.finish_lead_in();
    scanner.out
}

/// The strongest obligation the words express, if any.
pub fn strength_of(words: &[String]) -> Option<Strength> {
    OBLIGATIONS.iter().filter(|(phrase, _)| has_phrase(words, phrase)).map(|(_, strength)| *strength).max()
}

fn kind_of(words: &[String]) -> RequirementKind {
    if has_any(words, FORMAT_WORDS) {
        RequirementKind::FormatRule
    } else if has_any(words, SUBMIT_VERBS) && has_any(words, DOCUMENT_NOUNS) {
        RequirementKind::ReturnableDocument
    } else {
        RequirementKind::Requirement
    }
}

enum Line<'a> {
    Blank,
    Strip(StripReason),
    ChecklistHeading,
    Clause(String, &'a str),
    Item(String, &'a str),
    Text(&'a str),
}

fn classify_line(raw: &str) -> Line<'_> {
    let line = raw.trim();
    if line.is_empty() {
        Line::Blank
    } else if let Some(reason) = furniture(line) {
        Line::Strip(reason)
    } else if is_checklist_heading(line) {
        Line::ChecklistHeading
    } else if let Some((clause, rest)) = clause_prefix(line) {
        Line::Clause(clause, rest)
    } else if let Some((label, rest)) = list_marker(line) {
        Line::Item(label, rest)
    } else {
        Line::Text(line)
    }
}

fn furniture(line: &str) -> Option<StripReason> {
    let w = words(line);
    if has_any(&w, &["intentionally left blank", "intentionally blank"]) {
        return Some(StripReason::BlankPageNotice);
    }
    let body = line.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end();
    if body.len() < line.len() && (body.ends_with("....") || body.ends_with('…')) {
        return Some(StripReason::TableOfContents);
    }
    let numeric = |word: &String| word.chars().all(|c| c.is_ascii_digit());
    let page_marker = w.iter().any(|word| word == "page")
        && w.iter().any(numeric)
        && w.iter().all(|word| word == "page" || word == "of" || numeric(word));
    let lone_number = w.len() == 1 && w.iter().all(numeric) && !line.contains('.');
    (page_marker || lone_number).then_some(StripReason::PageFurniture)
}

fn is_checklist_heading(line: &str) -> bool {
    let w = words(line);
    line.chars().count() <= 80 && !line.ends_with('.') && has_any(&w, CHECKLIST_HEADINGS) && strength_of(&w).is_none()
}

fn split_token(text: &str) -> (&str, &str) {
    let text = text.trim_start();
    text.find(char::is_whitespace).map_or((text, ""), |at| (&text[..at], &text[at..]))
}

/// Whether `text` is a clause number: `4`, `4.2.1`, `A.3`, `4.2.1(a)`. A bare single number
/// counts only after a word such as "Clause", or when a full stop followed it.
fn is_clause_number(text: &str, bare_ok: bool) -> bool {
    let (body, sub) = match text.split_once('(') {
        Some((body, sub)) => (body, Some(sub)),
        None => (text, None),
    };
    if let Some(sub) = sub {
        let Some(inner) = sub.strip_suffix(')') else {
            return false;
        };
        if inner.is_empty() || inner.len() > 4 || !inner.chars().all(|c| c.is_ascii_alphanumeric()) {
            return false;
        }
    }
    let (lettered, digits) = match body.split_once('.') {
        Some((head, tail)) if head.len() == 1 && head.chars().all(|c| c.is_ascii_uppercase()) => (true, tail),
        _ => (false, body),
    };
    let groups: Vec<&str> = digits.split('.').collect();
    let well_formed = groups.iter().all(|g| (1..=3).contains(&g.len()) && g.chars().all(|c| c.is_ascii_digit()));
    well_formed && (bare_ok || lettered || groups.len() >= 2 || sub.is_some())
}

/// The clause number that leads a line, and the text to read. After a word such as "Clause" the
/// whole line is kept, so "Clauses 7.1 and 7.2 are withdrawn" still names both clauses.
fn clause_prefix(line: &str) -> Option<(String, &str)> {
    let (first, rest) = split_token(line);
    if CLAUSE_WORDS.contains(&first.to_lowercase().as_str()) {
        let (number, _) = split_token(rest);
        let number = number.trim_end_matches([':', '.', ',', '-']);
        return is_clause_number(number, true).then(|| (number.to_owned(), line));
    }
    let number = first.trim_end_matches('.');
    let rest = rest.trim_start();
    let opens = rest.is_empty() || rest.starts_with(|c: char| c.is_uppercase() || matches!(c, '(' | '"' | '\u{201C}'));
    (opens && is_clause_number(number, first.ends_with('.'))).then(|| (number.to_owned(), rest))
}

/// A bullet or an item label such as `(a)`, `b)`, `(iv)` or `(2)`, and the text after it.
fn list_marker(line: &str) -> Option<(String, &str)> {
    if let Some(rest) = line.strip_prefix(BULLETS)
        && rest.starts_with(char::is_whitespace)
    {
        let rest = rest.trim_start();
        return (!rest.is_empty()).then(|| (String::new(), rest));
    }
    let (token, rest) = split_token(line);
    let inner = token.strip_prefix('(').unwrap_or(token).strip_suffix(')')?;
    let rest = rest.trim_start();
    let same_kind = inner.chars().all(|c| c.is_ascii_lowercase())
        || inner.chars().all(|c| c.is_ascii_uppercase())
        || inner.chars().all(|c| c.is_ascii_digit());
    (!inner.is_empty() && inner.len() <= 4 && same_kind && !rest.is_empty()).then(|| (inner.to_owned(), rest))
}

/// The clauses a sentence names after a word such as "Clause", or the block's own clause.
fn referenced_clauses(sentence: &str, own_clause: Option<&str>) -> Vec<String> {
    let mut refs = Vec::new();
    let mut after_keyword = false;
    for token in sentence.split_whitespace() {
        let bare = token.trim_matches(|c: char| matches!(c, ',' | ';' | ':' | '"' | '\'' | '\u{201C}' | '\u{201D}'));
        let bare = bare.trim_end_matches('.');
        let lower = bare.to_lowercase();
        if CLAUSE_WORDS.contains(&lower.as_str()) {
            after_keyword = true;
        } else if after_keyword && is_clause_number(bare, true) {
            refs.push(bare.to_owned());
        } else if !(after_keyword && matches!(lower.as_str(), "and" | "&")) {
            after_keyword = false;
        }
    }
    if refs.is_empty()
        && let Some(own) = own_clause
    {
        refs.push(own.to_owned());
    }
    refs
}

/// Splits "Clause 4.2 is amended to read: new text" after its colon.
fn split_after_colon(sentence: &str) -> (&str, Option<&str>) {
    match sentence.find(": ") {
        Some(at) => {
            let rest = sentence[at + 1..].trim();
            (&sentence[..=at], (!rest.is_empty()).then_some(rest))
        }
        None => (sentence, None),
    }
}

struct Block<'a> {
    item: Option<String>,
    clause: Option<String>,
    lines: Vec<&'a str>,
}

struct LeadIn {
    candidate: Candidate,
    used: bool,
}

#[derive(Default)]
struct Scanner {
    out: Scan,
    /// The last numbered clause seen. List items below it take its number.
    clause: Option<String>,
    /// "Clause 4.2 is amended to read:" with the new text in the next block.
    amend_target: Option<String>,
    lead_in: Option<LeadIn>,
}

impl Scanner {
    fn page(&mut self, page: &ParsedPage) {
        let mut in_checklist = page.heading_path.iter().any(|heading| is_checklist_heading(heading));
        let mut block: Option<Block<'_>> = None;
        for raw in page.text.lines() {
            match classify_line(raw) {
                Line::Blank => self.flush(block.take(), page),
                Line::Strip(reason) => {
                    self.flush(block.take(), page);
                    self.strip(page.number, raw, reason);
                }
                Line::ChecklistHeading => {
                    self.flush(block.take(), page);
                    in_checklist = true;
                }
                // shortcut: a checklist runs to the end of its page and a wrapped cell splits into
                // two rows; use the worker's table structure once it reports one.
                _ if in_checklist => {
                    self.flush(block.take(), page);
                    self.row(page, raw);
                }
                Line::Clause(clause, rest) => {
                    self.flush(block.take(), page);
                    block = Some(Block { item: None, clause: Some(clause), lines: vec![rest] });
                }
                Line::Item(label, rest) => {
                    self.flush(block.take(), page);
                    block = Some(Block { item: Some(label), clause: None, lines: vec![rest] });
                }
                Line::Text(text) => match block.as_mut() {
                    Some(open) => open.lines.push(text),
                    None => block = Some(Block { item: None, clause: None, lines: vec![text] }),
                },
            }
        }
        self.flush(block, page);
    }

    fn flush(&mut self, block: Option<Block<'_>>, page: &ParsedPage) {
        let Some(block) = block else {
            return;
        };
        if let Some(clause) = &block.clause {
            self.clause = Some(clause.clone());
        }
        let text = canonical(&block.lines.join("\n"));
        if text.is_empty() {
            return;
        }
        if let Some(label) = block.item {
            self.item(page, &label, &text);
            return;
        }
        self.finish_lead_in();
        let target = self.amend_target.take();
        let clause_ref = block.clause.or(target);
        for sentence in sentences(&text) {
            self.sentence(page, clause_ref.as_deref(), sentence);
        }
    }

    fn sentence(&mut self, page: &ParsedPage, clause_ref: Option<&str>, sentence: &str) {
        let w = words(sentence);
        if has_any(&w, DELETIONS) {
            let refs = referenced_clauses(sentence, clause_ref);
            if !refs.is_empty() {
                for clause_ref in refs {
                    self.out.deletions.push(Deletion { page: page.number, clause_ref });
                }
                self.strip(page.number, sentence, StripReason::AmendmentInstruction);
                return;
            }
        }
        if has_any(&w, AMENDMENTS)
            && let Some(target) = referenced_clauses(sentence, clause_ref).into_iter().next()
        {
            let (lead, new_text) = split_after_colon(sentence);
            self.strip(page.number, lead, StripReason::AmendmentInstruction);
            self.clause = Some(target.clone());
            match new_text {
                Some(text) => self.requirement(page, Some(&target), text),
                None => self.amend_target = Some(target),
            }
            return;
        }
        if has_any(&w, DISCRETION) && strength_of(&w) != Some(Strength::Disqualifying) {
            self.strip(page.number, sentence, StripReason::BuyerDiscretion);
            return;
        }
        self.requirement(page, clause_ref, sentence);
    }

    fn requirement(&mut self, page: &ParsedPage, clause_ref: Option<&str>, text: &str) {
        let w = words(text);
        let suspicious = has_any(&w, INJECTION_MARKERS);
        let Some(strength) = strength_of(&w) else {
            if suspicious {
                self.strip(page.number, text, StripReason::SuspectedInjection);
            }
            return;
        };
        let candidate = Candidate {
            page: page.number,
            clause_ref: clause_ref.map(str::to_owned),
            quote: text.to_owned(),
            kind: kind_of(&w),
            strength,
            condition: None,
            heading_path: page.heading_path.clone(),
            ocr: page.ocr_used,
            suspicious,
        };
        if text.ends_with(':') {
            self.finish_lead_in();
            self.lead_in = Some(LeadIn { candidate, used: false });
        } else {
            self.out.candidates.push(candidate);
        }
    }

    fn item(&mut self, page: &ParsedPage, label: &str, text: &str) {
        let clause_ref = self
            .clause
            .as_ref()
            .map(|clause| if label.is_empty() { clause.clone() } else { format!("{clause}({label})") });
        // Only the item's first sentence answers the lead-in. Lines after it may be prose that
        // the extraction ran on without a blank line.
        let mut rest = sentences(text).into_iter();
        let Some(first) = rest.next() else {
            return;
        };
        let w = words(first);
        if let Some(lead) = self.lead_in.as_mut() {
            lead.used = true;
            if strength_of(&w).is_none() {
                let candidate = Candidate {
                    page: page.number,
                    clause_ref: clause_ref.clone(),
                    quote: first.to_owned(),
                    kind: lead.candidate.kind,
                    strength: lead.candidate.strength,
                    condition: None,
                    heading_path: page.heading_path.clone(),
                    ocr: page.ocr_used,
                    suspicious: lead.candidate.suspicious || has_any(&w, INJECTION_MARKERS),
                };
                self.out.candidates.push(candidate);
            } else {
                self.sentence(page, clause_ref.as_deref(), first);
            }
        } else {
            self.sentence(page, clause_ref.as_deref(), first);
        }
        for sentence in rest {
            self.sentence(page, clause_ref.as_deref(), sentence);
        }
    }

    fn row(&mut self, page: &ParsedPage, raw: &str) {
        self.finish_lead_in();
        let text = canonical(raw);
        let w = words(&text);
        let header_or_index = w
            .iter()
            .all(|word| TABLE_HEADER_WORDS.contains(&word.as_str()) || word.chars().all(|c| c.is_ascii_digit()));
        if w.len() < 2 || header_or_index {
            return;
        }
        let strength = if has_any(&w, OPTIONAL_ROWS) {
            Strength::Optional
        } else {
            strength_of(&w).unwrap_or(Strength::Mandatory).max(Strength::Mandatory)
        };
        let condition = ROW_CONDITIONS.iter().find_map(|phrase| find_as_written(&text, phrase)).map(str::to_owned);
        self.out.candidates.push(Candidate {
            page: page.number,
            clause_ref: None,
            suspicious: has_any(&w, INJECTION_MARKERS),
            quote: text,
            kind: RequirementKind::ReturnableDocument,
            strength,
            condition,
            heading_path: page.heading_path.clone(),
            ocr: page.ocr_used,
        });
    }

    /// A lead-in with no items under it is a requirement in its own right.
    fn finish_lead_in(&mut self) {
        if let Some(lead) = self.lead_in.take()
            && !lead.used
        {
            self.out.candidates.push(lead.candidate);
        }
    }

    fn strip(&mut self, page: PageNo, text: &str, reason: StripReason) {
        self.out.stripped.push(Stripped { page, text: canonical(text), reason });
    }
}
