//! The missing-document brief (FR-15, UC-05): what the document is, its format, the governing
//! standard and where the real document comes from.
//!
//! The brief is built from the requirement's own words and a fixed rule table. The standard and
//! the format are copied from the requirement as written. The source comes from [`SOURCES`],
//! a table of where each kind of document is issued. When nothing in the table applies, the
//! field stays empty: nothing is invented to fill the gap.

use kotev_domain::tender::{NonEmptyText, Requirement};

use crate::text::{find_as_written, has_any, words};

/// The fields of a `MissingItemOpened` event that come from the requirement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingBrief {
    pub brief: NonEmptyText,
    pub required_format: Option<String>,
    pub standard_ref: Option<String>,
    pub source_hint: Option<String>,
}

/// Bodies whose name, followed by a number, cites a standard.
const STANDARD_BODIES: &[&str] =
    &["ISO", "IEC", "API", "ASME", "ASTM", "OHSAS", "NFPA", "IEEE", "NACE", "AWS", "DIN", "BS", "EN"];

/// Where each kind of document comes from, by phrases in the requirement. The first row that
/// applies wins, so specific rows come before general ones.
pub const SOURCES: &[(&[&str], &str)] = &[
    (&["iso", "ohsas"], "The accredited certification body that audits the management system the standard names."),
    (&["api"], "The American Petroleum Institute, which licenses API monograms and certifies API specifications."),
    (&["ncdmb", "nigerian content", "ncec"], "The Nigerian Content Development and Monitoring Board."),
    (&["tax clearance"], "The tax authority of the jurisdiction that taxes the organisation."),
    (
        &["certificate of incorporation", "incorporation"],
        "The company registry where the organisation is incorporated.",
    ),
    (
        &["audited financial", "audited accounts", "financial statements"],
        "The organisation's finance team, signed off by its external auditor.",
    ),
    (
        &["bid bond", "bid security", "bank guarantee", "performance bond", "performance guarantee"],
        "The organisation's bank or insurer, in the form the tender prescribes.",
    ),
    (&["insurance"], "The organisation's insurer or broker."),
    (&["power of attorney"], "The organisation's board, notarised where the tender asks for it."),
    (&["reference letter", "letter of reference", "client reference"], "The past client, on its own letterhead."),
    (&["cv", "cvs", "curriculum vitae"], "The named person, signed by them."),
];

/// Format phrases copied from the requirement when present.
const FORMATS: &[&str] = &[
    "certified true copy",
    "certified copy",
    "notarised",
    "notarized",
    "original copy",
    "in original",
    "scanned copy",
    "pdf",
    "signed and stamped",
    "on company letterhead",
    "on letterhead",
    "sealed envelope",
];

fn trim_token(token: &str) -> &str {
    token.trim_matches(|c: char| matches!(c, ',' | ';' | ':' | '(' | ')' | '"')).trim_end_matches('.')
}

/// Standards cited in the text, as written: "ISO 14001", "ISO 9001:2015", "BS EN 1090", "API Q1".
fn standards(text: &str) -> Vec<String> {
    let tokens: Vec<&str> = text.split_whitespace().map(trim_token).collect();
    let mut found: Vec<String> = Vec::new();
    let mut at = 0;
    while at < tokens.len() {
        let bodies = tokens[at..].iter().take_while(|t| STANDARD_BODIES.contains(t)).count();
        let id = tokens.get(at + bodies).filter(|t| bodies > 0 && t.chars().any(|c| c.is_ascii_digit()));
        match id {
            Some(id) => {
                let standard = format!("{} {id}", tokens[at..at + bodies].join(" "));
                if !found.contains(&standard) {
                    found.push(standard);
                }
                at += bodies + 1;
            }
            None => at += 1,
        }
    }
    found
}

fn joined(parts: &[String]) -> Option<String> {
    (!parts.is_empty()).then(|| parts.join("; "))
}

/// Drafts the brief for a requirement that nothing matched.
pub fn missing_brief(req: &Requirement) -> MissingBrief {
    let place = match &req.clause_ref {
        Some(clause) => format!("Clause {clause}, page {}", req.page),
        None => format!("Page {}", req.page),
    };
    let quote = req.quote.as_str();
    let w = words(quote);
    let formats: Vec<String> = FORMATS.iter().filter_map(|f| find_as_written(quote, f)).map(str::to_owned).collect();
    MissingBrief {
        brief: NonEmptyText::new(&format!("{place}: {quote}")).unwrap_or_else(|_| req.quote.clone()),
        required_format: joined(&formats),
        standard_ref: joined(&standards(quote)),
        source_hint: SOURCES.iter().find(|(phrases, _)| has_any(&w, phrases)).map(|(_, source)| (*source).to_owned()),
    }
}
