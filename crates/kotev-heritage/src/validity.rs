//! Validity flags (FR-13, UC-04): expired certificate, old price, superseded policy. They come
//! from dates and the organisation's freshness thresholds (`OrgPolicy::freshness_days`, FR-92).
//! A flagged match is shown, and blocked from automatic use until the user overrides it.

use std::collections::{BTreeMap, BTreeSet};

use kotev_domain::policy::{DatedFact, OrgPolicy};
use kotev_domain::time::PlainDate;

use crate::ranking::{DocType, FileId, SourceFile};
use crate::text::words;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ValidityFlag {
    /// Past its expiry date, or a certificate with no expiry date older than the certificate limit.
    ExpiredCertificate,
    /// The text quotes a price and the document is older than the price limit.
    OldPrice,
    /// A newer version of the same policy is on this PC.
    SupersededPolicy,
}

/// Whether a dated fact is too old to reuse. With no limit set for the kind of fact, nothing is
/// stale. With a limit set, a document of unknown date is stale: its age cannot be shown.
pub fn is_stale(fact: DatedFact, doc_date: Option<PlainDate>, policy: &OrgPolicy, today: PlainDate) -> bool {
    let Some(limit) = policy.freshness_days.get(&fact) else {
        return false;
    };
    let Some(doc_date) = doc_date else {
        return true;
    };
    let limit = i32::try_from(*limit).unwrap_or(i32::MAX);
    doc_date.until(today).map_or(true, |age| age.get_days() > limit)
}

const CURRENCY_SYMBOLS: &[char] = &['$', '€', '£', '₦', '¥'];
const CURRENCY_WORDS: &[&str] = &["usd", "ngn", "eur", "gbp", "naira", "dollars", "euros"];

/// Whether the text quotes a money amount: a currency symbol or code next to a number.
pub fn mentions_price(text: &str) -> bool {
    let symbol_amount = text.char_indices().any(|(at, c)| {
        CURRENCY_SYMBOLS.contains(&c)
            && text[at + c.len_utf8()..].trim_start().starts_with(|next: char| next.is_ascii_digit())
    });
    let w = words(text);
    let numeric = |word: &String| word.chars().any(|c| c.is_ascii_digit());
    let coded_amount = w.windows(2).any(|pair| {
        let (a, b) = (&pair[0], &pair[1]);
        (CURRENCY_WORDS.contains(&a.as_str()) && numeric(b)) || (numeric(a) && CURRENCY_WORDS.contains(&b.as_str()))
    });
    let digit = |c: char| c.is_ascii_digit();
    let glued = |word: &String| {
        CURRENCY_WORDS.iter().any(|code| {
            word.strip_prefix(code).is_some_and(|rest| rest.starts_with(digit))
                || word.strip_suffix(code).is_some_and(|rest| rest.ends_with(digit))
        })
    };
    symbol_amount || coded_amount || w.iter().any(glued)
}

struct Facts<'a> {
    file: &'a SourceFile,
    text: &'a str,
    policy: &'a OrgPolicy,
    today: PlainDate,
}

fn expired_certificate(f: &Facts<'_>) -> bool {
    let past_expiry = f.file.expires_on.is_some_and(|expires_on| expires_on < f.today);
    let undated_and_old = f.file.doc_type == DocType::Certificate
        && f.file.expires_on.is_none()
        && is_stale(DatedFact::Certificates, f.file.doc_date, f.policy, f.today);
    past_expiry || undated_and_old
}

fn old_price(f: &Facts<'_>) -> bool {
    mentions_price(f.text) && is_stale(DatedFact::Prices, f.file.doc_date, f.policy, f.today)
}

fn superseded_policy(f: &Facts<'_>) -> bool {
    f.file.superseded
}

type Rule = fn(&Facts<'_>) -> bool;

const RULES: [(ValidityFlag, Rule); 3] = [
    (ValidityFlag::ExpiredCertificate, expired_certificate),
    (ValidityFlag::OldPrice, old_price),
    (ValidityFlag::SupersededPolicy, superseded_policy),
];

/// The validity flags of one matched chunk of a file, on `today`.
pub fn validity_flags(
    file: &SourceFile,
    chunk_text: &str,
    policy: &OrgPolicy,
    today: PlainDate,
) -> BTreeSet<ValidityFlag> {
    let facts = Facts { file, text: chunk_text, policy, today };
    RULES.iter().filter(|(_, applies)| applies(&facts)).map(|(flag, _)| *flag).collect()
}

/// One dated version of a policy document, keyed by its title.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PolicyVersion<'a> {
    pub file_id: FileId,
    pub title: &'a str,
    pub doc_date: PlainDate,
}

/// The policies that a newer policy with the same title replaces. Titles match on their words,
/// ignoring case and punctuation. An undated or untitled policy cannot be compared and is never
/// marked superseded.
pub fn superseded_policies(policies: &[PolicyVersion<'_>]) -> BTreeSet<FileId> {
    let mut newest: BTreeMap<String, PlainDate> = BTreeMap::new();
    for policy in policies {
        let key = words(policy.title).join(" ");
        if key.is_empty() {
            continue;
        }
        let latest = newest.entry(key).or_insert(policy.doc_date);
        *latest = (*latest).max(policy.doc_date);
    }
    policies
        .iter()
        .filter(|p| newest.get(&words(p.title).join(" ")).is_some_and(|latest| p.doc_date < *latest))
        .map(|p| p.file_id)
        .collect()
}
