//! The verify step of Final Polish (FR-34, UC-08 step 4): four checks as pure rules over a drafted
//! suggestion and the sources it cites. The model's own claims play no part.
//!
//! - Coverage: there is at least one cited source (C-09), and every fact in the suggestion
//!   appears in one. A figure, date, amount or standard (see [`crate::facts`]) appears as the same
//!   value; a figure with a unit ("250 staff") appears in a source sentence that names the same
//!   unit, so a year or a count of something else does not support it. Every name appears, and
//!   every claim is made of words the sources use (see [`crate::prose`]).
//! - Consistency: a figure or date the draft states for the same thing, by the same label, agrees.
//!   "250 staff" conflicts with a draft that only ever says "300 staff". Unlabelled figures, and
//!   figures the draft never labels the same way, are not compared.
//! - Confidentiality: no name from the caller's list of other clients appears, and no e-mail
//!   address appears. Names match as whole words, ignoring case, accents, spacing, hyphens and
//!   other punctuation, "and", "of", "the" and a trailing legal suffix: "Total Energies",
//!   "TOTALENERGIES" and "Total-Energies" all match `TotalEnergies`, and "Kestrel Marine" matches
//!   "Kestrel Marine Ltd". An abbreviation or former name matches only when the caller lists it
//!   ("NNPC" beside "Nigerian National Petroleum Corporation"). Other personal data, such as a
//!   phone number or a home address without an e-mail, is not caught here.
//! - Freshness: a price, project value, headcount or certificate stated in the suggestion rests on
//!   at least one covering source that is fresh under `OrgPolicy::freshness_days` (FR-92). A
//!   source with no date is never fresh. A certificate that states its last day is held to that day. A source
//!   that states a past last day proves nothing, whatever the suggestion says, because a tax clearance or an
//!   insurance holds no fact that these checks read.

use kotev_domain::names::{mentions, name_key, name_words};
use kotev_domain::policy::{DatedFact, OrgPolicy};
use kotev_domain::suggestion::Checks;
use kotev_domain::time::PlainDate;

use crate::facts::{Fact, FactKey, Sentence, StatedDates, facts, sentences, stated_dates};
use crate::prose::{Vocabulary, read};

/// One cited source: its text as the model was given it, and the date of its document.
#[derive(Debug, Clone, Copy)]
pub struct Cited<'a> {
    pub text: &'a str,
    pub doc_date: Option<PlainDate>,
}

/// Why a check failed. Each finding names the fact as the suggestion wrote it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Finding {
    NotInSource {
        fact: String,
    },
    ConflictsWithDraft {
        fact: String,
    },
    NamesOtherClient {
        name: String,
    },
    PersonalData,
    Stale {
        fact: String,
        kind: DatedFact,
    },
    /// A source states a last day that is past, or that cannot be read. It proves nothing about today.
    Ended {
        until: String,
    },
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

struct SourceFacts {
    doc_date: Option<PlainDate>,
    dates: StatedDates,
    facts: Vec<FactKey>,
    sentences: Vec<Sentence>,
    vocabulary: Vocabulary,
    text: String,
}

impl SourceFacts {
    fn of(cited: &Cited<'_>, today: PlainDate) -> Self {
        let text = cited.text;
        Self {
            doc_date: cited.doc_date,
            dates: stated_dates(text, today),
            facts: facts(text).into_iter().map(|f| f.key).collect(),
            sentences: sentences(text),
            vocabulary: Vocabulary::of(text),
            text: text.to_owned(),
        }
    }

    /// Everything goes by the age of its document, except a certificate that says it still holds.
    fn is_stale(&self, fact: &Fact, kind: DatedFact, policy: &OrgPolicy, today: PlainDate) -> bool {
        let holds = self.dates.current.iter().any(|have| supports(have, &fact.key));
        !holds && policy.freshness_days.is_stale(kind, self.doc_date, today)
    }

    fn covers(&self, want: &Fact) -> bool {
        match &want.key {
            FactKey::Number(value) => self.sentences.iter().any(|sentence| {
                sentence.numbers.contains(value) && want.unit.as_ref().is_none_or(|unit| sentence.words.contains(unit))
            }),
            FactKey::Code(raw) | FactKey::NumericDate(raw) => self.text.contains(raw.as_str()),
            key => self.facts.iter().any(|have| supports(have, key)),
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
    let sources: Vec<SourceFacts> = cited.iter().map(|c| SourceFacts::of(c, today)).collect();
    let draft_facts = facts(draft);
    let mut findings = Vec::new();
    let mut stale_sources: Vec<bool> = sources.iter().map(|s| s.dates.ended.is_some()).collect();
    findings.extend(sources.iter().filter_map(|s| s.dates.ended.clone()).map(|until| Finding::Ended { until }));
    // With no source at all, `NoSource` stands for every unsupported fact.
    if cited.is_empty() {
        findings.push(Finding::NoSource);
    }
    for fact in facts(suggestion) {
        let covering: Vec<usize> = (0..sources.len()).filter(|i| sources[*i].covers(&fact)).collect();
        if covering.is_empty() && !cited.is_empty() {
            findings.push(Finding::NotInSource { fact: fact.text.clone() });
        }
        if conflicts_with_draft(&fact, &draft_facts) {
            findings.push(Finding::ConflictsWithDraft { fact: fact.text.clone() });
        }
        if let Some(kind) = dated_kind(&fact) {
            let stale: Vec<bool> = covering.iter().map(|i| sources[*i].is_stale(&fact, kind, policy, today)).collect();
            for (i, is_old) in covering.iter().zip(&stale) {
                stale_sources[*i] |= *is_old;
            }
            if !stale.is_empty() && stale.iter().all(|old| *old) {
                findings.push(Finding::Stale { fact: fact.text.clone(), kind });
            }
        }
    }
    if !cited.is_empty() {
        let (names, claims) = read(suggestion);
        for name in names.iter().filter(|name| !sources.iter().any(|s| name.appears_in(&s.vocabulary))) {
            findings.push(Finding::NotInSource { fact: name.text.clone() });
        }
        let vocabularies: Vec<&Vocabulary> = sources.iter().map(|s| &s.vocabulary).collect();
        for claim in claims.iter().filter(|claim| !claim.supported_by(&vocabularies)) {
            findings.push(Finding::NotInSource { fact: claim.text.clone() });
        }
    }
    let suggestion_words = name_words(suggestion);
    for name in other_clients.iter().filter(|name| mentions(&suggestion_words, &name_key(name))) {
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
        freshness: !fails(|f| matches!(f, Finding::Stale { .. } | Finding::Ended { .. })),
    };
    Verdict { checks, findings, stale_sources }
}
