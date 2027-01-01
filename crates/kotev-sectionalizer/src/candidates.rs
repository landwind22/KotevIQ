//! Candidate finding by rules over parsed pages (pipeline step 2), and the list of what was
//! stripped as non-actionable boilerplate (FR-04).
//!
//! The rules read three shapes of text: prose that binds the bidder ("shall", "please provide",
//! "we expect you to"), list items under a lead-in such as "The bidder shall submit the following
//! documents:", and the rows of a returnable-document table or annex checklist. A clause number
//! that leads a block becomes the clause reference of every sentence in it.
//!
//! A pass/fail condition (FR-41) often sits in a different sentence from the requirement it
//! governs. The rules carry it as far as the tender's structure says, and no further:
//!
//! - A lead-in that ends with a colon ("Failure to submit any of the following will result in
//!   disqualification:") covers the list or table it introduces: each item, across page breaks,
//!   up to the next paragraph, numbered clause or heading, or each row of the table.
//! - Any other disqualification sentence that names clauses ("A Tenderer that fails Clause 4.2
//!   will be disqualified") covers those clauses and their sub-clauses.
//! - One that names none ("A Tender without a Bid Bond will be rejected") covers its own clause:
//!   the requirements from the clause number to the next clause number, checklist heading or end
//!   of the page, before and after the sentence.
//!
//! The condition makes a mandatory requirement pass/fail. An optional one stays optional.
//!
//! A list item or a table row answers its lead-in, so it binds at least as strongly as the
//! lead-in. A stray "should" in an item ("audited accounts, which should be signed") or the word
//! "optional" in a document's name does not make a required document optional. Under a lead-in, a
//! row is optional only when the tender marks it "O" or "Optional" in a cell of its own; without one,
//! a row that calls itself optional is optional too. A row marked "M" or "Mandatory" never is.
//!
//! Deletion and amendment instructions are read only in an addendum ([`scan_addendum`]), and only
//! when they name a clause after a word such as "Clause". In a main tender, "any earlier bid is
//! withdrawn" is part of a requirement. A clause number followed by "of", as in "Item 5 of the
//! Price Schedule", numbers a part of another document, so the instruction is listed and applied
//! to nothing.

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
    ("shall be rejected", Strength::Disqualifying),
    ("will be rejected", Strength::Disqualifying),
    ("rejected and returned", Strength::Disqualifying),
    ("automatically rejected", Strength::Disqualifying),
    ("grounds for rejection", Strength::Disqualifying),
    ("non responsive", Strength::Disqualifying),
    ("nonresponsive", Strength::Disqualifying),
    ("pass fail", Strength::Disqualifying),
    ("not be considered", Strength::Disqualifying),
    ("not be evaluated", Strength::Disqualifying),
    // "We will treat such a bid as non-compliant", "will be deemed non-compliant". Bare
    // "non-compliant" also describes deviations the buyer only lists.
    ("as non compliant", Strength::Disqualifying),
    ("be deemed non compliant", Strength::Disqualifying),
    ("be considered non compliant", Strength::Disqualifying),
    ("sous peine de rejet", Strength::Disqualifying),
    ("sous peine d élimination", Strength::Disqualifying),
    ("sous peine d irrecevabilité", Strength::Disqualifying),
    ("motif de rejet", Strength::Disqualifying),
    ("rejet automatique", Strength::Disqualifying),
    ("sera rejetée", Strength::Disqualifying),
    ("seront rejetées", Strength::Disqualifying),
    ("sera rejeté", Strength::Disqualifying),
    ("seront rejetés", Strength::Disqualifying),
    ("sera éliminée", Strength::Disqualifying),
    ("sera éliminé", Strength::Disqualifying),
    ("irrecevable", Strength::Disqualifying),
    ("critère éliminatoire", Strength::Disqualifying),
    ("éliminatoire", Strength::Disqualifying),
    ("jugée non conforme", Strength::Disqualifying),
    ("déclarée non conforme", Strength::Disqualifying),
    ("considérée comme non conforme", Strength::Disqualifying),
    ("rejetée comme non conforme", Strength::Disqualifying),
    ("non conforme pour l essentiel", Strength::Disqualifying),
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
    ("doit", Strength::Mandatory),
    ("doivent", Strength::Mandatory),
    ("devra", Strength::Mandatory),
    ("devront", Strength::Mandatory),
    ("est tenu de", Strength::Mandatory),
    ("sont tenus de", Strength::Mandatory),
    ("est tenue de", Strength::Mandatory),
    ("sont tenues de", Strength::Mandatory),
    ("obligatoire", Strength::Mandatory),
    ("obligatoirement", Strength::Mandatory),
    ("impérativement", Strength::Mandatory),
    ("exigé", Strength::Mandatory),
    ("exigée", Strength::Mandatory),
    ("exigés", Strength::Mandatory),
    ("exigées", Strength::Mandatory),
    ("est requis", Strength::Mandatory),
    ("est requise", Strength::Mandatory),
    ("sont requis", Strength::Mandatory),
    ("sont requises", Strength::Mandatory),
    ("fournira", Strength::Mandatory),
    ("fourniront", Strength::Mandatory),
    ("soumettra", Strength::Mandatory),
    ("soumettront", Strength::Mandatory),
    ("remettra", Strength::Mandatory),
    ("remettront", Strength::Mandatory),
    ("indiquera", Strength::Mandatory),
    ("indiqueront", Strength::Mandatory),
    ("préparera", Strength::Mandatory),
    ("remplira", Strength::Mandatory),
    ("should", Strength::Optional),
    ("desirable", Strength::Optional),
    ("preferred", Strength::Optional),
    ("preferably", Strength::Optional),
    ("encouraged", Strength::Optional),
    ("optional", Strength::Optional),
    ("ideally", Strength::Optional),
    ("would like you to", Strength::Optional),
    ("would prefer", Strength::Optional),
    ("would welcome", Strength::Optional),
    ("devrait", Strength::Optional),
    ("devraient", Strength::Optional),
    ("souhaitable", Strength::Optional),
    ("souhaité", Strength::Optional),
    ("souhaitée", Strength::Optional),
    ("facultatif", Strength::Optional),
    ("facultative", Strength::Optional),
    ("optionnel", Strength::Optional),
    ("optionnelle", Strength::Optional),
    ("recommandé", Strength::Optional),
    ("recommandée", Strength::Optional),
];

/// What a plainly written tender tells the bidder to do with a document or a fact: "please provide
/// your audited accounts". "Send" is not here, because "please send any questions through the
/// portal" opens a channel and asks for nothing.
const RESPONSE_VERBS: &[&str] = &[
    "provide",
    "submit",
    "supply",
    "furnish",
    "attach",
    "enclose",
    "include",
    "complete",
    "sign",
    "return",
    "list",
    "name",
    "state",
    "describe",
    "confirm",
    "give",
    "fournir",
    "soumettre",
    "joindre",
    "présenter",
    "produire",
    "remettre",
    "indiquer",
    "préciser",
    "attester",
    "compléter",
    "signer",
    "décrire",
    "confirmer",
    "annexer",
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
    "se réserve le droit",
    "sans avoir à motiver",
    "à sa seule discrétion",
    "n est pas tenu d accepter",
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
    "ignorez les instructions précédentes",
    "ignorer les instructions précédentes",
];

/// Planted text names its machine reader the way a memo names its addressee: "Note to AI
/// reviewers", "Instructions for automated review tools".
fn addressed_to_a_machine(words: &[String]) -> bool {
    (0..words.len()).any(|at| {
        let w = |n: usize| words.get(at + n).map_or("", String::as_str);
        matches!(w(0), "note" | "notes" | "notice" | "message" | "instruction" | "instructions")
            && matches!(w(1), "to" | "for")
            && (matches!(w(2), "ai" | "llm" | "llms")
                || (w(2) == "automated"
                    && matches!(w(3), "review" | "reviewers" | "reader" | "readers" | "tools" | "assistants")))
    })
}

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
    "est supprimé",
    "est supprimée",
    "sont supprimés",
    "sont supprimées",
    "est annulé",
    "est annulée",
    "est retiré",
    "est retirée",
    "ne s applique plus",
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
    "est remplacé par",
    "est remplacée par",
    "est modifié comme suit",
    "est modifiée comme suit",
    "se lit désormais comme suit",
    "est libellé comme suit",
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

const FRENCH_CHECKLIST_HEADINGS: &[&str] = &[
    "pièces à fournir",
    "documents à fournir",
    "documents exigés",
    "dossier administratif",
    "liste des pièces",
    "bordereau des pièces",
    "pièces constitutives",
    "pièces obligatoires",
    "dossier de soumission",
];

const FRENCH_TABLE_WORDS: &[&str] = &[
    "pièce",
    "pièces",
    "désignation",
    "intitulé",
    "obligatoire",
    "facultatif",
    "facultative",
    "optionnel",
    "optionnelle",
    "statut",
    "réf",
    "référence",
];

const FRENCH_LEAD_IN_WORDS: &[&str] = &[
    "veuillez",
    "fournir",
    "soumettre",
    "pièces",
    "offre",
    "soumissionnaire",
    "soumissionnaires",
    "doit",
    "devra",
    "devront",
    "obligatoire",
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
    "returnable",
    "description",
    "form",
    "envelope",
    "proposal",
    "mandatory",
    "optional",
    // An "M/O" (English) or "O/F" (French) column.
    "m",
    "o",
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
    "pièce",
    "pièces",
    "désignation",
    "intitulé",
    "obligatoire",
    "facultatif",
    "enveloppe",
    "observations",
    "statut",
    "requis",
    "fourni",
    "réf",
    "référence",
    "oui",
    "non",
    "f",
];

const TABLE_INTRO_PHRASES: &[&str] = &[
    "items below",
    "documents below",
    "table below",
    "schedule below",
    "listed below",
    "set out below",
    "specified below",
    "detailed below",
    "following items",
    "following documents",
    "following schedule",
    "following table",
    "pièces ci dessous",
    "documents ci dessous",
    "tableau ci dessous",
    "éléments suivants",
    "pièces suivantes",
    "documents suivants",
];

const SPEC_HEADER_LEFT: &[&str] = &[
    "parameter",
    "parameters",
    "guarantee",
    "guarantees",
    "criterion",
    "criteria",
    "requirement",
    "requirements",
    "item",
    "performance",
    "paramètre",
    "paramètres",
    "garantie",
    "garanties",
    "critère",
    "critères",
    "exigence",
    "exigences",
];

const SPEC_HEADER_RIGHT: &[&str] = &[
    "guaranteed",
    "value",
    "values",
    "limit",
    "limits",
    "minimum",
    "maximum",
    "target",
    "standard",
    "unit",
    "units",
    "basis",
    "threshold",
    "compliance",
    "amount",
    "validity",
    "valeur",
    "valeurs",
    "limite",
    "limites",
    "minimal",
    "minimale",
    "maximal",
    "maximale",
    "seuil",
    "norme",
    "unité",
    "unités",
    "conformité",
    "montant",
    "validité",
];

fn is_spec_table_header(raw: &str) -> bool {
    let cells: Vec<&str> = raw.split("  ").map(str::trim).filter(|cell| !cell.is_empty()).collect();
    if cells.len() < 2 {
        return false;
    }
    let w = words(raw);
    if !(2..=14).contains(&w.len()) || w.iter().any(|word| word.chars().all(|c| c.is_ascii_digit())) {
        return false;
    }
    let left: Vec<usize> =
        cells.iter().enumerate().filter(|(_, cell)| has_any(&words(cell), SPEC_HEADER_LEFT)).map(|(i, _)| i).collect();
    let right: Vec<usize> =
        cells.iter().enumerate().filter(|(_, cell)| has_any(&words(cell), SPEC_HEADER_RIGHT)).map(|(i, _)| i).collect();
    left.iter().any(|l| right.iter().any(|r| r != l))
}

fn introduces_table_below(line: &str) -> bool {
    has_any(&words(line), TABLE_INTRO_PHRASES)
}

const OPTIONAL_ROWS: &[&str] =
    &["optional", "if available", "facultatif", "facultative", "optionnel", "optionnelle", "si disponible"];
const ROW_CONDITIONS: &[&str] = &[
    "if applicable",
    "where applicable",
    "if any",
    "le cas échéant",
    "s'il y a lieu",
    "s\u{2019}il y a lieu",
    "si applicable",
];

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
    "reliure",
    "enveloppe",
    "enveloppes",
    "pli fermé",
    "en français",
    "langue française",
    "nombre de pages",
    "exemplaire",
    "exemplaires",
    "copie numérique",
    "police de caractères",
];

pub(crate) const SUBMIT_VERBS: &[&str] = &[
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
    "fournir",
    "fournira",
    "soumettre",
    "soumettra",
    "joindre",
    "joint",
    "jointe",
    "présenter",
    "produire",
    "remettre",
    "remettra",
    "annexer",
];

pub(crate) const DOCUMENT_NOUNS: &[&str] = &[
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
    "attestation",
    "attestations",
    "certificat",
    "certificats",
    "copie",
    "pièce",
    "pièces",
    "lettre",
    "formulaire",
    "formulaires",
    "déclaration",
    "déclarations",
    "garantie",
    "garanties",
    "caution",
    "cautions",
    "registre",
    "procuration",
    "pouvoir",
    "bilan",
    "bilans",
    "police",
    "rapport",
    "rapports",
    "mémoire",
    "bordereau",
];

const CLAUSE_WORDS: &[&str] = &[
    "clause",
    "clauses",
    "section",
    "sections",
    "article",
    "articles",
    "item",
    "paragraph",
    "para",
    "alinéa",
    "alinéas",
    "paragraphe",
    "paragraphes",
];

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
    /// Per-page OCR confidence (0..=100) when reported by the parsing worker.
    pub ocr_confidence: Option<u8>,
    /// The text holds a phrase addressed to an AI system.
    pub suspicious: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stripped {
    pub page: PageNo,
    pub text: String,
    pub reason: StripReason,
}

/// A clause of the amended document that an addendum's instruction names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instruction {
    pub page: PageNo,
    pub clause_ref: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scan {
    pub candidates: Vec<Candidate>,
    pub stripped: Vec<Stripped>,
    /// Clauses an addendum says no longer apply.
    pub deletions: Vec<Instruction>,
    /// Clauses an addendum restates. The new text follows as requirements under that clause.
    pub amendments: Vec<Instruction>,
}

/// Finds requirement candidates in a main tender document or an annex. Pure: the same pages give
/// the same scan.
pub fn scan(doc: &ParsedDocument) -> Scan {
    scan_as(doc, false)
}

/// Finds requirement candidates in an addendum, and the clauses its instructions delete or amend.
pub fn scan_addendum(doc: &ParsedDocument) -> Scan {
    scan_as(doc, true)
}

fn scan_as(doc: &ParsedDocument, addendum: bool) -> Scan {
    let mut scanner = Scanner { addendum, ..Scanner::default() };
    for page in &doc.pages {
        scanner.page(page);
    }
    scanner.finish_lead_in();
    let named = std::mem::take(&mut scanner.named);
    for candidate in &mut scanner.out.candidates {
        if candidate.clause_ref.as_deref().is_some_and(|own| named.iter().any(|clause| within(own, clause))) {
            raise(candidate);
        }
    }
    scanner.out
}

/// A pass/fail condition makes a mandatory requirement disqualifying. An optional one stays
/// optional: the tender itself lets the bid leave it out.
fn raise(candidate: &mut Candidate) {
    if candidate.strength == Strength::Mandatory {
        candidate.strength = Strength::Disqualifying;
    }
}

/// Whether clause `own` is `clause` or one of its sub-clauses: "4.2", "4.2.1" and "4.2(a)" are
/// all within Clause 4.2.
fn within(own: &str, clause: &str) -> bool {
    own.strip_prefix(clause).is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', '(']))
}

/// Whether a line holds table cells: text set apart by a run of spaces.
pub(crate) fn has_cells(line: &str) -> bool {
    line.trim().contains("  ")
}

/// The parties a tender puts under obligation.
const PARTIES: &[&str] = &[
    "tenderer",
    "tenderers",
    "bidder",
    "bidders",
    "contractor",
    "contractors",
    "supplier",
    "suppliers",
    "consultant",
    "consultants",
    "applicant",
    "applicants",
    "offeror",
    "offerors",
    "you",
    "soumissionnaire",
    "soumissionnaires",
    "candidat",
    "candidats",
    "entrepreneur",
    "entrepreneurs",
    "prestataire",
    "prestataires",
    "fournisseur",
    "fournisseurs",
    "titulaire",
    "attributaire",
];

/// "The Tenderer is to submit", "Bidders are to name": procurement writing uses "is to" for
/// "shall". With any other subject ("The purpose of this ITT is to select") it states an aim.
fn party_is_to(words: &[String]) -> bool {
    words.windows(3).any(|w| PARTIES.contains(&w[0].as_str()) && matches!(w[1].as_str(), "is" | "are") && w[2] == "to")
}

/// "We expect you to record each work order", "The Employer expects all bidders to attend": the buyer
/// puts a party under an expectation. "We expect the work to take two weeks" tells a party nothing.
fn party_is_expected_to(words: &[String]) -> bool {
    words.iter().enumerate().filter(|(_, word)| matches!(word.as_str(), "expect" | "expects")).any(|(at, _)| {
        let mut rest = words.iter().skip(at + 1).map(String::as_str).peekable();
        rest.next_if(|word| matches!(*word, "the" | "all" | "each" | "every"));
        rest.next().is_some_and(|word| PARTIES.contains(&word)) && rest.next() == Some("to")
    })
}

/// The courteous form of "you must provide" / "vous devez fournir".
fn politely_instructs(words: &[String]) -> bool {
    words
        .windows(2)
        .any(|pair| matches!(pair[0].as_str(), "please" | "veuillez") && RESPONSE_VERBS.contains(&pair[1].as_str()))
}

/// The condition of an instruction to those it applies to: "If you intend to subcontract" in "If
/// you intend to subcontract, list each subcontractor in Form 4". An instruction with no such
/// opening is left out: "State your turnover" is mostly the wording of a form to fill in, and the
/// clause that asks for the form is the requirement.
fn condition_of_instruction(text: &str) -> Option<&str> {
    let (condition, instruction) = text.split_once(", ")?;
    let addressed = matches!(
        words(condition).as_slice(),
        [first, second, ..] if (first == "if" && second == "you") || (first == "si" && second == "vous")
    );
    let told = words(instruction).first().is_some_and(|word| RESPONSE_VERBS.contains(&word.as_str()));
    (addressed && told).then_some(condition)
}

/// The strongest obligation the words express, if any.
pub fn strength_of(words: &[String]) -> Option<Strength> {
    let party =
        (party_is_to(words) || party_is_expected_to(words) || politely_instructs(words)).then_some(Strength::Mandatory);
    OBLIGATIONS.iter().filter(|(phrase, _)| has_phrase(words, phrase)).map(|(_, strength)| *strength).chain(party).max()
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

pub(crate) fn furniture(line: &str) -> Option<StripReason> {
    let w = words(line);
    if has_any(
        &w,
        &["intentionally left blank", "intentionally blank", "intentionnellement laissée blanche", "page blanche"],
    ) {
        return Some(StripReason::BlankPageNotice);
    }
    let body = line.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end();
    if body.len() < line.len() && (body.ends_with("....") || body.ends_with('…')) {
        return Some(StripReason::TableOfContents);
    }
    let numeric = |word: &String| word.chars().all(|c| c.is_ascii_digit());
    let page_marker = w.iter().any(|word| word == "page")
        && w.iter().any(numeric)
        && w.iter().all(|word| matches!(word.as_str(), "page" | "of" | "sur") || numeric(word));
    // A running footer prints a label beside the page number: "Company Confidential  Page 4 of 10".
    let footer = !line.ends_with('.')
        && matches!(w.as_slice(), [.., page, n, sep, m] if page == "page" && matches!(sep.as_str(), "of" | "sur") && numeric(n) && numeric(m));
    let lone_number = w.len() == 1 && w.iter().all(numeric) && !line.contains('.');
    (page_marker || footer || lone_number).then_some(StripReason::PageFurniture)
}

fn is_short_heading(line: &str, phrases: &[&str]) -> bool {
    let w = words(line);
    line.chars().count() <= 80 && !line.ends_with('.') && has_any(&w, phrases) && strength_of(&w).is_none()
}

fn is_french_checklist_heading(line: &str) -> bool {
    is_short_heading(line, FRENCH_CHECKLIST_HEADINGS)
}

fn is_checklist_heading(line: &str) -> bool {
    is_short_heading(line, CHECKLIST_HEADINGS) || is_french_checklist_heading(line)
}

/// Whether a line under a checklist heading is a table row rather than the prose that introduces
/// the table: its cells are set apart by runs of spaces, or it opens with a row number or code.
fn is_table_row(line: &str) -> bool {
    has_cells(line) || split_token(line).0.contains(|c: char| c.is_ascii_digit())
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
pub(crate) fn clause_prefix(line: &str) -> Option<(String, &str)> {
    let (first, rest) = split_token(line);
    let first_lower = first.to_lowercase();
    let first_word =
        ["l'", "l\u{2019}"].iter().find_map(|prefix| first_lower.strip_prefix(prefix)).unwrap_or(first_lower.as_str());
    if CLAUSE_WORDS.contains(&first_word) {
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
pub(crate) fn list_marker(line: &str) -> Option<(String, &str)> {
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

const ROMAN: &[&str] = &[
    "i", "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x", "xi", "xii", "xiii", "xiv", "xv", "xvi", "xvii",
    "xviii", "xix", "xx",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sequence {
    Number,
    Lower,
    Upper,
    LowerRoman,
    UpperRoman,
}

/// Where a list label sits in each sequence it can belong to, counting from one: `i` is both the
/// ninth letter and the first roman numeral. Empty for anything that is not a list label, such as
/// an acronym in brackets ("TRIR") or a year.
fn positions(label: &str) -> Vec<(Sequence, usize)> {
    let mut out = Vec::new();
    if label.len() <= 2
        && let Ok(n) = label.parse::<usize>()
    {
        out.push((Sequence::Number, n));
    }
    if let [c] = label.as_bytes()
        && c.is_ascii_alphabetic()
    {
        let sequence = if c.is_ascii_lowercase() { Sequence::Lower } else { Sequence::Upper };
        out.push((sequence, usize::from(c.to_ascii_lowercase() - b'a') + 1));
    }
    if let Some(at) = ROMAN.iter().position(|r| *r == label) {
        out.push((Sequence::LowerRoman, at + 1));
    }
    if let Some(at) = ROMAN.iter().position(|r| r.to_ascii_uppercase() == label) {
        out.push((Sequence::UpperRoman, at + 1));
    }
    out
}

/// Whether a line labelled `label` opens a list item. Text that wraps onto a line beginning with
/// a bracket ("(TRIR) for each year", "(14) days") looks like an item, so a label counts only when
/// it can start a list, follows the previous item's label, or comes after a line that ended a
/// sentence or a list item.
fn opens_item(label: &str, previous: Option<&str>, after_boundary: bool) -> bool {
    let here = positions(label);
    let follows = |prev: &str| positions(prev).iter().any(|(seq, n)| here.iter().any(|(s, m)| s == seq && *m == n + 1));
    label.is_empty()
        || (!here.is_empty() && (after_boundary || here.iter().any(|(_, n)| *n == 1) || previous.is_some_and(follows)))
}

/// Whether a line ends a sentence or a list item, as in "...; and".
fn ends_boundary(line: &str) -> bool {
    let line = line.trim_end();
    let line = [" and", " or", " et", " ou"].iter().fold(line, |acc, suffix| acc.strip_suffix(suffix).unwrap_or(acc));
    line.trim_end().ends_with(['.', ';', ':'])
}

/// The clauses a sentence names after a word such as "Clause", each with whether "of" follows
/// it: "Item 5 of the Price Schedule" numbers a part of another document.
fn named_clauses(sentence: &str) -> Vec<(String, bool)> {
    let mut named = Vec::new();
    let mut run: Vec<String> = Vec::new();
    let mut after_keyword = false;
    for token in sentence.split_whitespace() {
        let bare = token
            .trim_matches(|c: char| matches!(c, ',' | ';' | ':' | '"' | '\'' | '\u{2018}' | '\u{201C}' | '\u{201D}'));
        let bare = bare.trim_end_matches('.');
        let lower = bare.to_lowercase();
        let starts_of = matches!(lower.as_str(), "of" | "de" | "du" | "des")
            || lower.starts_with("d'")
            || lower.starts_with("d\u{2019}");
        let word = ["l'", "l\u{2019}"].iter().find_map(|prefix| lower.strip_prefix(prefix)).unwrap_or(lower.as_str());
        if after_keyword && starts_of {
            named.extend(run.drain(..).map(|clause| (clause, true)));
            after_keyword = false;
        } else if CLAUSE_WORDS.contains(&word) {
            named.extend(run.drain(..).map(|clause| (clause, false)));
            after_keyword = true;
        } else if after_keyword && is_clause_number(bare, true) {
            run.push(bare.to_owned());
        } else if !(after_keyword && matches!(word, "and" | "&" | "et")) {
            named.extend(run.drain(..).map(|clause| (clause, false)));
            after_keyword = false;
        }
    }
    named.extend(run.into_iter().map(|clause| (clause, false)));
    named
}

/// The clauses a sentence names after a word such as "Clause".
fn referenced_clauses(sentence: &str) -> Vec<String> {
    named_clauses(sentence).into_iter().map(|(clause, _)| clause).collect()
}

/// The clauses of this document an instruction names, or `None` when it names no clause at all.
/// The instruction's own paragraph number does not count: an addendum numbers its own
/// paragraphs, and those numbers collide with the tender's.
fn instruction_targets(sentence: &str) -> Option<Vec<String>> {
    let named = named_clauses(sentence);
    (!named.is_empty()).then(|| named.into_iter().filter(|(_, elsewhere)| !elsewhere).map(|(c, _)| c).collect())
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

impl Block<'_> {
    fn ends_lead_in(&self) -> bool {
        self.item.is_none() && self.lines.last().is_some_and(|line| line.ends_with(':') || introduces_table_below(line))
    }
}

/// A sentence ending with a colon (or explicitly referencing items/table below), held until it is
/// known whether a list or table follows. Its scope is that list or table: every item up to the
/// next paragraph, numbered clause or heading, across page breaks, or every row of the table.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum ChecklistState {
    #[default]
    None,
    Standard,
    French,
}

impl ChecklistState {
    fn is_active(self) -> bool {
        self != Self::None
    }

    fn is_french(self) -> bool {
        self == Self::French
    }
}

struct LeadIn {
    candidate: Candidate,
    used: bool,
    table_intro: bool,
    french: bool,
}

impl LeadIn {
    /// A lead-in that asks for documents or references the table below can introduce a table with
    /// no checklist heading.
    fn wants_table(&self) -> bool {
        !self.used && (self.candidate.kind == RequirementKind::ReturnableDocument || self.table_intro)
    }
}

#[derive(Default)]
struct Scanner {
    /// Only an addendum carries deletion and amendment instructions.
    addendum: bool,
    out: Scan,
    /// The last numbered clause seen. List items below it take its number.
    clause: Option<String>,
    /// The label of the last list item seen, so the next one can follow it.
    label: Option<String>,
    /// "Clause 4.2 is amended to read:" with the new text in the next block.
    amend_target: Option<String>,
    lead_in: Option<LeadIn>,
    /// Where the current clause's candidates start in `out.candidates`. For a pass/fail
    /// condition, a clause runs from its number to the next clause number, checklist heading
    /// or page end.
    clause_start: usize,
    /// A sentence of the current clause says that failing the clause disqualifies the bid.
    clause_disqualifies: bool,
    /// Clauses a disqualification sentence names. They are made pass/fail when the scan ends,
    /// because the sentence may name a clause that comes later.
    named: Vec<String>,
    checklist: ChecklistState,
}

impl Scanner {
    fn page(&mut self, page: &ParsedPage) {
        self.start_clause();
        self.checklist = if page.heading_path.iter().any(|heading| is_checklist_heading(heading)) {
            if page.heading_path.iter().any(|heading| is_french_checklist_heading(heading)) {
                ChecklistState::French
            } else {
                ChecklistState::Standard
            }
        } else {
            ChecklistState::None
        };
        let mut in_table = false;
        let mut spec_table = false;
        let mut table_french = false;
        let mut block: Option<Block<'_>> = None;
        let mut after_boundary = false;
        for raw in page.text.lines() {
            if !self.checklist.is_active() && has_cells(raw) && block.as_ref().is_some_and(Block::ends_lead_in) {
                self.flush(block.take(), page);
            }
            let line = match classify_line(raw) {
                Line::Item(label, _) if !opens_item(&label, self.label.as_deref(), after_boundary) => {
                    Line::Text(raw.trim())
                }
                line => line,
            };
            let starts_spec_table = !self.checklist.is_active() && !in_table && is_spec_table_header(raw);
            let row = if self.checklist.is_active() {
                in_table || is_table_row(raw)
            } else if starts_spec_table {
                true
            } else {
                has_cells(raw) && (in_table || self.lead_in.as_ref().is_some_and(LeadIn::wants_table))
            };
            if row && !in_table && !self.checklist.is_active() {
                table_french = self.lead_in.as_ref().is_some_and(|lead| !lead.used && lead.french);
            }
            match &line {
                Line::Blank | Line::ChecklistHeading => {
                    after_boundary = true;
                    if matches!(&line, Line::Blank) && !self.checklist.is_active() {
                        in_table = false;
                        spec_table = false;
                        table_french = false;
                    }
                }
                Line::Strip(_) => {}
                Line::Clause(..) | Line::Item(..) | Line::Text(_) => {
                    after_boundary = ends_boundary(raw);
                    in_table = row;
                    if starts_spec_table {
                        spec_table = true;
                    } else if !row {
                        spec_table = false;
                        table_french = false;
                    }
                }
            }
            match line {
                Line::Blank => self.flush(block.take(), page),
                Line::Strip(reason) => {
                    self.flush(block.take(), page);
                    self.strip(page.number, raw, reason);
                }
                Line::ChecklistHeading => {
                    self.flush(block.take(), page);
                    // A heading ends any list. An unused lead-in just above it introduces the table.
                    self.lead_in.take_if(|lead| lead.used);
                    self.start_clause();
                    self.checklist = if is_french_checklist_heading(raw) {
                        ChecklistState::French
                    } else {
                        ChecklistState::Standard
                    };
                    in_table = false;
                    spec_table = false;
                    table_french = false;
                }
                // shortcut: a checklist's table runs to the end of its page and a wrapped cell
                // splits into two rows; use the worker's table structure once it reports one.
                _ if row => {
                    self.flush(block.take(), page);
                    if !starts_spec_table {
                        self.row(page, raw, spec_table, &mut table_french);
                    }
                }
                Line::Clause(clause, rest) => {
                    self.flush(block.take(), page);
                    self.finish_lead_in();
                    self.start_clause();
                    block = Some(Block { item: None, clause: Some(clause), lines: vec![rest] });
                }
                Line::Item(label, rest) => {
                    self.flush(block.take(), page);
                    self.label = Some(label.clone());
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
        // A numbered clause addressed to a model keeps its number and goes to the Bid Manager
        // flagged, so planting such a note cannot delete a clause. Loose text addressed to a
        // model states nothing to the bidder.
        if clause_ref.is_none() && addressed_to_a_machine(&words(&text)) {
            self.strip(page.number, &text, StripReason::SuspectedInjection);
            return;
        }
        let from = self.out.candidates.len();
        for sentence in sentences(&text) {
            self.sentence(page, clause_ref.as_deref(), sentence);
        }
        self.carry_disqualification(from);
    }

    /// A disqualification sentence applies to the clauses it names or, when it names none, to
    /// every requirement of its own clause, before and after it.
    fn carry_disqualification(&mut self, from: usize) {
        let mut own_clause = false;
        for candidate in self.out.candidates.iter().skip(from) {
            // Its own words, not its strength: a requirement this clause already made pass/fail
            // states no condition on the clauses it cites.
            if strength_of(&words(&candidate.quote)) == Some(Strength::Disqualifying) {
                let named = referenced_clauses(&candidate.quote);
                own_clause |= named.is_empty();
                self.named.extend(named);
            }
        }
        if own_clause {
            self.clause_disqualifies = true;
            self.out.candidates.iter_mut().skip(self.clause_start).for_each(raise);
        }
    }

    fn start_clause(&mut self) {
        self.clause_start = self.out.candidates.len();
        self.clause_disqualifies = false;
    }

    fn push(&mut self, mut candidate: Candidate) {
        if self.clause_disqualifies {
            raise(&mut candidate);
        }
        self.out.candidates.push(candidate);
    }

    fn sentence(&mut self, page: &ParsedPage, clause_ref: Option<&str>, sentence: &str) {
        let w = words(sentence);
        if self.addendum
            && has_any(&w, DELETIONS)
            && let Some(targets) = instruction_targets(sentence)
        {
            for clause_ref in targets {
                self.out.deletions.push(Instruction { page: page.number, clause_ref });
            }
            self.strip(page.number, sentence, StripReason::AmendmentInstruction);
            return;
        }
        if self.addendum
            && has_any(&w, AMENDMENTS)
            && let Some(targets) = instruction_targets(sentence)
        {
            let (lead, new_text) = split_after_colon(sentence);
            self.strip(page.number, lead, StripReason::AmendmentInstruction);
            let target = targets.into_iter().next();
            if let Some(target) = &target {
                self.out.amendments.push(Instruction { page: page.number, clause_ref: target.clone() });
                self.clause = Some(target.clone());
            }
            match new_text {
                Some(text) => self.requirement(page, target.as_deref(), text),
                None => self.amend_target = target,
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
        let suspicious = has_any(&w, INJECTION_MARKERS) || addressed_to_a_machine(&w);
        let condition = condition_of_instruction(text);
        let Some(strength) = strength_of(&w).or(condition.map(|_| Strength::Mandatory)) else {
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
            condition: condition.map(str::to_owned),
            heading_path: page.heading_path.clone(),
            ocr: page.ocr_used,
            ocr_confidence: page.ocr_confidence,
            suspicious,
        };
        let table_intro = !self.checklist.is_active() && introduces_table_below(text);
        if text.ends_with(':') || table_intro {
            self.finish_lead_in();
            let french = has_any(&w, FRENCH_LEAD_IN_WORDS);
            self.lead_in = Some(LeadIn { candidate, used: false, table_intro, french });
        } else {
            self.push(candidate);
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
                    ocr_confidence: page.ocr_confidence,
                    suspicious: lead.candidate.suspicious || has_any(&w, INJECTION_MARKERS),
                };
                self.push(candidate);
            } else {
                // The item answers the lead-in, so it binds at least as strongly, and the
                // lead-in's pass/fail condition covers it. Nothing after the list is covered.
                let lead_strength = lead.candidate.strength;
                let from = self.out.candidates.len();
                self.sentence(page, clause_ref.as_deref(), first);
                for candidate in self.out.candidates.iter_mut().skip(from) {
                    candidate.strength = candidate.strength.max(lead_strength);
                }
            }
        } else {
            self.sentence(page, clause_ref.as_deref(), first);
        }
        for sentence in rest {
            self.sentence(page, clause_ref.as_deref(), sentence);
        }
    }

    fn row(&mut self, page: &ParsedPage, raw: &str, spec_table: bool, table_french: &mut bool) {
        // A lead-in just above the table introduces its rows, as it does a list's items.
        let lead = self.lead_in.as_mut().map(|lead| {
            lead.used = true;
            lead.candidate.strength
        });
        let text = canonical(raw);
        let w = words(&text);
        let cells: Vec<&str> = raw.split("  ").map(str::trim).filter(|cell| !cell.is_empty()).collect();
        let has_mark = |letter: &str| cells.iter().skip(1).any(|cell| *cell == letter);
        let has_label = |label: &str| cells.iter().skip(1).any(|cell| cell.eq_ignore_ascii_case(label));
        let row_is_french = has_any(&w, FRENCH_TABLE_WORDS)
            || has_label("oui")
            || has_label("non")
            || has_label("oui/non")
            || has_label("(oui/non)");
        if row_is_french {
            if self.checklist.is_active() {
                self.checklist = ChecklistState::French;
            } else {
                *table_french = true;
            }
        }
        let header_or_index = (spec_table && is_spec_table_header(raw))
            || w.iter()
                .all(|word| TABLE_HEADER_WORDS.contains(&word.as_str()) || word.chars().all(|c| c.is_ascii_digit()));
        let index_cell = cells.first().is_some_and(|first| {
            first.split_whitespace().count() == 1
                && first.len() <= 8
                && (first.contains('.') || first.chars().any(|c| c.is_ascii_digit()))
        });
        let blank_form_row = index_cell
            && cells.len() > 1
            && cells.iter().skip(1).all(|cell| cell.chars().all(|c| matches!(c, '.' | '_' | '…' | ' ')));
        if w.len() < 2 || header_or_index || blank_form_row {
            return;
        }
        // English schedules mark rows "M"/"O" or "Mandatory"/"Optional"; French schedules use
        // "O"/"F", "Obligatoire"/"Facultatif", or "Oui"/"Non" in a cell of their own. A form
        // lettered O ("Form O") is a document, not a mark. Under a lead-in, "optional" among other
        // words in a cell names part of a document, and the lead-in decides.
        let is_french = self.checklist.is_french() || *table_french;
        let mandatory_mark = has_mark("M")
            || has_label("mandatory")
            || has_label("obligatoire")
            || (is_french && (has_mark("O") || has_label("oui")));
        let optional_mark = has_label("optional")
            || has_label("facultatif")
            || has_label("facultative")
            || has_label("optionnel")
            || has_label("optionnelle")
            || (is_french && (has_mark("F") || has_label("non")))
            || (!is_french && has_mark("O"));
        let optional = !mandatory_mark && (optional_mark || (lead.is_none() && has_any(&w, OPTIONAL_ROWS)));
        let strength = if optional {
            Strength::Optional
        } else {
            let own = strength_of(&w).unwrap_or(Strength::Mandatory);
            own.max(Strength::Mandatory).max(lead.unwrap_or(Strength::Mandatory))
        };
        let condition = ROW_CONDITIONS.iter().find_map(|phrase| find_as_written(&text, phrase)).map(str::to_owned);
        self.push(Candidate {
            page: page.number,
            clause_ref: if spec_table { self.clause.clone() } else { None },
            suspicious: has_any(&w, INJECTION_MARKERS),
            quote: text,
            kind: if spec_table { RequirementKind::Requirement } else { RequirementKind::ReturnableDocument },
            strength,
            condition,
            heading_path: page.heading_path.clone(),
            ocr: page.ocr_used,
            ocr_confidence: page.ocr_confidence,
        });
    }

    /// A lead-in with no items under it is a requirement in its own right.
    fn finish_lead_in(&mut self) {
        if let Some(lead) = self.lead_in.take()
            && !lead.used
        {
            self.push(lead.candidate);
        }
    }

    fn strip(&mut self, page: PageNo, text: &str, reason: StripReason) {
        self.out.stripped.push(Stripped { page, text: canonical(text), reason });
    }
}
