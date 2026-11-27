//! The verify step of Final Polish (FR-34, UC-08 step 4): four checks as pure rules over a drafted
//! suggestion and the sources it cites. The model's own claims play no part.
//!
//! - Coverage: every fact in the suggestion (see [`crate::facts`]) appears in a cited source, and
//!   there is at least one cited source (C-09).
//! - Consistency: a figure or date the draft states for the same thing, by the same label, agrees.
//!   "250 staff" conflicts with a draft that only ever says "300 staff". Unlabelled figures, and
//!   figures the draft never labels the same way, are not compared.
//! - Confidentiality: no name from the caller's list of other clients appears, matched on whole
//!   words without regard to case, and no e-mail address appears. Other personal data, such as a
//!   phone number or a home address without an e-mail, is not caught here.
//! - Freshness: a price, project value, headcount or certificate stated in the suggestion rests on
//!   at least one covering source that is fresh under `OrgPolicy::freshness_days` (FR-92).

use kotev_domain::policy::{DatedFact, OrgPolicy};
use kotev_domain::suggestion::Checks;
use kotev_domain::time::PlainDate;

use crate::facts::{Fact, FactKey, Micros, facts, numbers};

/// One cited source: its text as the model was given it, and the date of its document.
#[derive(Debug, Clone, Copy)]
pub struct Cited<'a> {
    pub text: &'a str,
    pub doc_date: Option<PlainDate>,
}

/// Why a check failed. Each finding names the fact as the suggestion wrote it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Finding {
    NotInSource { fact: String },
    ConflictsWithDraft { fact: String },
    NamesOtherClient { name: String },
    PersonalData,
    Stale { fact: String, kind: DatedFact },
    NoSource,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    pub checks: Checks,
    pub findings: Vec<Finding>,
    /// For each cited source, in order: whether a dated fact it supports is past its limit.
    pub stale_sources: Vec<bool>,
}

const PROJECT_VALUE_LABELS: &[&str] = &["value", "contract", "project", "worth", "award"];
const HEADCOUNT_LABELS: &[&str] =
    &["staff", "employee", "personnel", "engineer", "worker", "people", "headcount", "workforce", "technician", "crew"];

/// The kind of dated fact a fact is, if the organisation can set a freshness limit for it.
fn dated_kind(fact: &Fact) -> Option<DatedFact> {
    let labelled = |labels: &[&str]| fact.label.as_deref().is_some_and(|l| labels.contains(&l));
    match fact.key {
        FactKey::Amount { .. } if labelled(PROJECT_VALUE_LABELS) => Some(DatedFact::ProjectValues),
        FactKey::Amount { .. } => Some(DatedFact::Prices),
        FactKey::Number(_) if labelled(HEADCOUNT_LABELS) => Some(DatedFact::Headcount),
        FactKey::Standard { .. } => Some(DatedFact::Certificates),
        _ => None,
    }
}

/// Whether a dated fact is too old to reuse. With no limit set, nothing is stale; with a limit,
/// a document of unknown date is stale because its age cannot be shown.
// shortcut: kotev-heritage holds the same rule; move it to `OrgPolicy` in kotev-domain once
// core accepts it, so one definition serves both features.
pub fn is_stale(kind: DatedFact, doc_date: Option<PlainDate>, policy: &OrgPolicy, today: PlainDate) -> bool {
    let Some(limit) = policy.freshness_days.get(&kind) else {
        return false;
    };
    let Some(doc_date) = doc_date else {
        return true;
    };
    let limit = i32::try_from(*limit).unwrap_or(i32::MAX);
    doc_date.until(today).map_or(true, |age| age.get_days() > limit)
}

struct SourceFacts {
    facts: Vec<FactKey>,
    numbers: std::collections::BTreeSet<Micros>,
    text: String,
}

impl SourceFacts {
    fn of(text: &str) -> Self {
        Self { facts: facts(text).into_iter().map(|f| f.key).collect(), numbers: numbers(text), text: text.to_owned() }
    }

    fn covers(&self, want: &FactKey) -> bool {
        match want {
            FactKey::Number(value) => self.numbers.contains(value),
            FactKey::Code(raw) | FactKey::NumericDate(raw) => self.text.contains(raw.as_str()),
            _ => self.facts.iter().any(|have| supports(have, want)),
        }
    }
}

/// Whether a source fact `have` supports the suggestion's fact `want`. A source may be more
/// precise than the suggestion: "10 March 2027" supports "March 2027", and "ISO 9001:2015"
/// supports "ISO 9001".
fn supports(have: &FactKey, want: &FactKey) -> bool {
    match (have, want) {
        (FactKey::Date { year, month, day }, FactKey::Date { year: y, month: m, day: d }) => {
            year == y && month == m && (d.is_none() || day == d)
        }
        (FactKey::Standard { body, id, year }, FactKey::Standard { body: b, id: i, year: y }) => {
            body == b && id == i && (y.is_none() || year == y)
        }
        _ => have == want,
    }
}

/// Whether two facts can describe the same thing, and if so whether they agree.
fn agrees(draft: &FactKey, suggested: &FactKey) -> Option<bool> {
    match (draft, suggested) {
        (FactKey::Amount { currency: a, .. }, FactKey::Amount { currency: b, .. }) if a == b => {
            Some(draft == suggested)
        }
        (FactKey::Percent(_), FactKey::Percent(_)) | (FactKey::Number(_), FactKey::Number(_)) => {
            Some(draft == suggested)
        }
        (FactKey::Date { .. }, FactKey::Date { .. }) => Some(supports(draft, suggested) || supports(suggested, draft)),
        _ => None,
    }
}

fn conflicts_with_draft(fact: &Fact, draft: &[Fact]) -> bool {
    let Some(label) = &fact.label else {
        return false;
    };
    let verdicts: Vec<bool> =
        draft.iter().filter(|d| d.label.as_ref() == Some(label)).filter_map(|d| agrees(&d.key, &fact.key)).collect();
    !verdicts.is_empty() && !verdicts.contains(&true)
}

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect()
}

fn names(text_words: &[String], name: &str) -> bool {
    let target = words(name);
    !target.is_empty() && text_words.windows(target.len()).any(|window| window == target.as_slice())
}

fn has_email(text: &str) -> bool {
    text.match_indices('@').any(|(at, _)| {
        let before = text[..at].chars().next_back().is_some_and(char::is_alphanumeric);
        let domain =
            text[at + 1..].split(|c: char| c.is_whitespace() || c == ',' || c == ';').next().unwrap_or_default();
        let dotted = domain
            .trim_end_matches('.')
            .split_once('.')
            .is_some_and(|(host, tld)| !host.is_empty() && tld.starts_with(char::is_alphanumeric));
        before && dotted
    })
}

/// Runs the four checks over a suggestion.
pub fn verify(
    suggestion: &str,
    cited: &[Cited<'_>],
    draft: &str,
    other_clients: &[String],
    policy: &OrgPolicy,
    today: PlainDate,
) -> Verdict {
    let sources: Vec<SourceFacts> = cited.iter().map(|c| SourceFacts::of(c.text)).collect();
    let draft_facts = facts(draft);
    let mut findings = Vec::new();
    let mut stale_sources = vec![false; cited.len()];
    if cited.is_empty() {
        findings.push(Finding::NoSource);
    }
    for fact in facts(suggestion) {
        let covering: Vec<usize> = (0..sources.len()).filter(|i| sources[*i].covers(&fact.key)).collect();
        if covering.is_empty() {
            findings.push(Finding::NotInSource { fact: fact.text.clone() });
        }
        if conflicts_with_draft(&fact, &draft_facts) {
            findings.push(Finding::ConflictsWithDraft { fact: fact.text.clone() });
        }
        if let Some(kind) = dated_kind(&fact) {
            let stale: Vec<bool> = covering.iter().map(|i| is_stale(kind, cited[*i].doc_date, policy, today)).collect();
            for (i, is_old) in covering.iter().zip(&stale) {
                stale_sources[*i] |= *is_old;
            }
            if !stale.is_empty() && stale.iter().all(|old| *old) {
                findings.push(Finding::Stale { fact: fact.text.clone(), kind });
            }
        }
    }
    let suggestion_words = words(suggestion);
    for name in other_clients.iter().filter(|name| names(&suggestion_words, name)) {
        findings.push(Finding::NamesOtherClient { name: name.clone() });
    }
    if has_email(suggestion) {
        findings.push(Finding::PersonalData);
    }
    let fails = |test: fn(&Finding) -> bool| findings.iter().any(test);
    let checks = Checks {
        coverage: !fails(|f| matches!(f, Finding::NotInSource { .. } | Finding::NoSource)),
        consistency: !fails(|f| matches!(f, Finding::ConflictsWithDraft { .. })),
        confidentiality: !fails(|f| matches!(f, Finding::NamesOtherClient { .. } | Finding::PersonalData)),
        freshness: !fails(|f| matches!(f, Finding::Stale { .. })),
    };
    Verdict { checks, findings, stale_sources }
}
