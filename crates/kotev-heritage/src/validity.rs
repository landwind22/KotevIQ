//! Validity flags (FR-13, UC-04): expired certificate, old price, superseded policy. They come
//! from dates and the organisation's freshness thresholds (`OrgPolicy::freshness_days`, FR-92),
//! which always set a limit for every kind of dated fact. A document of unknown date is stale for
//! a dated fact whatever the limit. A flagged match is shown, and blocked from automatic use
//! until the user overrides it.

use std::collections::{BTreeMap, BTreeSet};

use kotev_domain::policy::{DatedFact, OrgPolicy};
use kotev_domain::time::PlainDate;

use crate::ranking::{DocType, FileId, Ownership, SourceFile};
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
        && !f.file.still_holds
        && f.policy.freshness_days.is_stale(DatedFact::Certificates, f.file.doc_date, f.today);
    past_expiry || undated_and_old
}

fn old_price(f: &Facts<'_>) -> bool {
    mentions_price(f.text) && f.policy.freshness_days.is_stale(DatedFact::Prices, f.file.doc_date, f.today)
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

/// One indexed policy file candidate for local superseded-policy comparison (FR-13).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PolicyFile<'a> {
    pub file_id: FileId,
    pub file_name: &'a str,
    /// Opaque parent-folder hash used to scope bare titles like `Policy.pdf` (never a raw path).
    pub scope_key: &'a str,
    pub content_hash: &'a str,
    pub ownership: Ownership,
    pub stated_date: Option<PlainDate>,
}

const KNOWN_POLICY_EXTENSIONS: &[&str] = &[
    "pdf", "docx", "doc", "txt", "text", "md", "markdown", "xlsx", "pptx", "rtf", "png", "jpg", "jpeg", "tif", "tiff",
    "odt",
];
const POLICY_WORDS: &[&str] = &["policy", "policies", "politique", "politiques", "charte", "chartes"];
const STANDARDS_PREFIXES: &[&str] = &["iso", "asme", "api", "en", "nf", "astm", "iec", "bs", "din", "ieee"];
const VERSION_PREFIXES: &[&str] = &["ver", "rev", "v"];
const VERSION_WORDS: &[&str] = &["version", "ver", "rev", "revision", "rév", "révision", "ed", "edition", "édition"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PolicyDate {
    Exact(PlainDate),
    YearMonth(i16, i8),
    Year(i16),
}

impl PolicyDate {
    fn year(self) -> i16 {
        match self {
            Self::Exact(date) => date.year(),
            Self::YearMonth(year, _) | Self::Year(year) => year,
        }
    }

    fn month(self) -> Option<i8> {
        match self {
            Self::Exact(date) => Some(date.month()),
            Self::YearMonth(_, month) => Some(month),
            Self::Year(_) => None,
        }
    }

    fn is_strictly_older_than(self, other: Self) -> bool {
        if self.year() != other.year() {
            return self.year() < other.year();
        }
        match (self.month(), other.month()) {
            (Some(a), Some(b)) if a != b => a < b,
            (Some(_), Some(_)) => match (self, other) {
                (Self::Exact(a), Self::Exact(b)) => a < b,
                _ => false,
            },
            _ => false,
        }
    }
}

struct Token<'a> {
    text: &'a str,
    sep_before: Option<char>,
}

struct ParsedFileName {
    topic_key: String,
    name_date: Option<PolicyDate>,
    version: Option<(u32, u32)>,
}

fn strip_policy_extension(file_name: &str) -> Option<&str> {
    let trimmed = file_name.trim();
    if let Some((stem, ext)) = trimmed.rsplit_once('.') {
        let lower = ext.to_ascii_lowercase();
        if lower == "zip" {
            return None;
        }
        if KNOWN_POLICY_EXTENSIONS.contains(&lower.as_str()) {
            return Some(stem);
        }
    }
    Some(trimmed)
}

fn is_token_delimiter(c: char) -> bool {
    c.is_whitespace() || matches!(c, '_' | '-' | '(' | ')' | '[' | ']' | ',' | ';' | '/' | '\\')
}

fn tokenize_stem(stem: &str) -> Vec<Token<'_>> {
    let mut tokens = Vec::new();
    let mut start: Option<usize> = None;
    let mut sep_before: Option<char> = None;
    for (idx, ch) in stem.char_indices() {
        if is_token_delimiter(ch) {
            if let Some(s) = start.take() {
                tokens.push(Token { text: &stem[s..idx], sep_before });
            }
            if matches!(ch, '-' | '_') || sep_before.is_none() || ch.is_whitespace() {
                sep_before = Some(ch);
            }
        } else if start.is_none() {
            start = Some(idx);
        }
    }
    if let Some(s) = start {
        tokens.push(Token { text: &stem[s..], sep_before });
    }
    tokens
}

fn parse_digits_in_range(text: &str, min_len: usize, max_len: usize) -> Option<u32> {
    let len = text.len();
    if len < min_len || len > max_len || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

fn parse_year(text: &str) -> Option<i16> {
    let value = parse_digits_in_range(text, 4, 4)?;
    i16::try_from(value).ok().filter(|year| (1990..=2100).contains(year))
}

fn parse_month(text: &str) -> Option<i8> {
    let value = parse_digits_in_range(text, 2, 2)?;
    i8::try_from(value).ok().filter(|month| (1..=12).contains(month))
}

fn parse_day(text: &str) -> Option<i8> {
    let value = parse_digits_in_range(text, 2, 2)?;
    i8::try_from(value).ok().filter(|day| (1..=31).contains(day))
}

fn parse_dotted_date(token: &str) -> Option<PolicyDate> {
    let parts: Vec<&str> = token.split('.').collect();
    match parts.as_slice() {
        [y, m, d] => {
            let date = PlainDate::new(parse_year(y)?, parse_month(m)?, parse_day(d)?).ok()?;
            Some(PolicyDate::Exact(date))
        }
        [y, m] => Some(PolicyDate::YearMonth(parse_year(y)?, parse_month(m)?)),
        _ => None,
    }
}

fn parse_version_number(text: &str) -> Option<(u32, u32)> {
    match text.split('.').collect::<Vec<_>>().as_slice() {
        [maj] => Some((parse_digits_in_range(maj, 1, 4)?, 0)),
        [maj, min] => Some((parse_digits_in_range(maj, 1, 4)?, parse_digits_in_range(min, 1, 4)?)),
        _ => None,
    }
}

fn parse_prefixed_version(token: &str) -> Option<(u32, u32)> {
    let lower = token.to_ascii_lowercase();
    VERSION_PREFIXES.iter().find_map(|prefix| lower.strip_prefix(prefix).and_then(parse_version_number))
}

fn match_adjacent_date(tokens: &[Token<'_>], i: usize) -> Option<(PolicyDate, usize)> {
    if let (Some(y_tok), Some(m_tok), Some(d_tok)) = (tokens.get(i), tokens.get(i + 1), tokens.get(i + 2))
        && matches!(m_tok.sep_before, Some('-' | '_'))
        && m_tok.sep_before == d_tok.sep_before
        && let (Some(y), Some(m), Some(d)) = (parse_year(y_tok.text), parse_month(m_tok.text), parse_day(d_tok.text))
        && let Ok(date) = PlainDate::new(y, m, d)
    {
        return Some((PolicyDate::Exact(date), 3));
    }
    if let (Some(y_tok), Some(m_tok)) = (tokens.get(i), tokens.get(i + 1))
        && matches!(m_tok.sep_before, Some('-' | '_'))
        && let (Some(y), Some(m)) = (parse_year(y_tok.text), parse_month(m_tok.text))
    {
        return Some((PolicyDate::YearMonth(y, m), 2));
    }
    None
}

fn is_standard_token(token: &str) -> bool {
    let lower = token.to_lowercase();
    if lower == "en" {
        return token == "EN";
    }
    STANDARDS_PREFIXES.contains(&lower.as_str())
}

fn is_standards_prefix(tokens: &[Token<'_>], i: usize) -> bool {
    let direct = i > 0 && tokens.get(i - 1).is_some_and(|prev| is_standard_token(prev.text));
    let after_code = i >= 2
        && tokens.get(i - 1).is_some_and(|code| code.text.bytes().any(|b| b.is_ascii_digit()))
        && tokens.get(i - 2).is_some_and(|prev| is_standard_token(prev.text));
    direct || after_code
}

fn parse_policy_file_name(file_name: &str, scope_key: &str) -> Option<ParsedFileName> {
    let stem = strip_policy_extension(file_name)?;
    let tokens = tokenize_stem(stem);
    let mut name_date: Option<PolicyDate> = None;
    let mut version: Option<(u32, u32)> = None;
    let mut topic_words: Vec<String> = Vec::new();
    let mut i = 0;
    while let Some(tok) = tokens.get(i) {
        let standard_year = is_standards_prefix(&tokens, i);
        if !standard_year && let Some((date, consumed)) = match_adjacent_date(&tokens, i) {
            name_date = Some(date);
            i += consumed;
            continue;
        }
        if !standard_year && let Some(date) = parse_dotted_date(tok.text) {
            name_date = Some(date);
            i += 1;
            continue;
        }
        if !standard_year && let Some(year) = parse_year(tok.text) {
            name_date = Some(PolicyDate::Year(year));
            i += 1;
            continue;
        }
        if let Some(ver) = parse_prefixed_version(tok.text) {
            version = Some(ver);
            i += 1;
            continue;
        }
        let version_word = tok.text.trim_end_matches('.').to_lowercase();
        if VERSION_WORDS.contains(&version_word.as_str())
            && let Some(next) = tokens.get(i + 1)
        {
            if parse_year(next.text).is_some() || parse_dotted_date(next.text).is_some() {
                i += 1;
                continue;
            }
            if let Some(ver) = parse_version_number(next.text) {
                version = Some(ver);
                i += 2;
                continue;
            }
        }
        topic_words.extend(words(tok.text));
        i += 1;
    }
    if !topic_words.iter().any(|word| POLICY_WORDS.contains(&word.as_str())) {
        return None;
    }
    let topic_key =
        if topic_words.len() >= 2 { topic_words.join(" ") } else { format!("{scope_key}\0{}", topic_words[0]) };
    Some(ParsedFileName { topic_key, name_date, version })
}

/// Returns true when `file_name` refers to a non-ZIP policy document (FR-13).
pub fn is_policy_file_name(file_name: &str) -> bool {
    parse_policy_file_name(file_name, "").is_some()
}

/// Returns the normalized grouping key for a policy file, or `None` for non-policy files and ZIPs.
pub fn policy_topic_key(file_name: &str, scope_key: &str) -> Option<String> {
    parse_policy_file_name(file_name, scope_key).map(|parsed| parsed.topic_key)
}

struct ParsedPolicy<'a> {
    file: &'a PolicyFile<'a>,
    effective_date: Option<PolicyDate>,
    version: Option<(u32, u32)>,
}

fn supersedes(a: &ParsedPolicy<'_>, b: &ParsedPolicy<'_>) -> bool {
    if a.file.content_hash == b.file.content_hash {
        return false;
    }
    match (a.effective_date, b.effective_date) {
        (Some(ad), Some(bd)) if ad.is_strictly_older_than(bd) => return true,
        (Some(ad), Some(bd)) if bd.is_strictly_older_than(ad) => return false,
        _ => {}
    }
    matches!((a.version, b.version), (Some(av), Some(bv)) if av < bv)
}

/// Identifies policy files superseded by a newer file sharing the same ownership and normalized
/// topic key (FR-13). Cross-folder comparisons apply only to `Ownership::Ours`; `NotOurs` and
/// `Unknown` stay scoped by `scope_key`. Identical content hashes and indeterminate same-year dates
/// without comparable versions never mark a file superseded.
pub fn superseded_policy_files(files: &[PolicyFile<'_>]) -> BTreeSet<FileId> {
    let mut groups: BTreeMap<(Ownership, &str, String), Vec<ParsedPolicy<'_>>> = BTreeMap::new();
    for file in files {
        let Some(parsed) = parse_policy_file_name(file.file_name, file.scope_key) else {
            continue;
        };
        let scope = if file.ownership == Ownership::Ours { "" } else { file.scope_key };
        let effective_date = file.stated_date.map(PolicyDate::Exact).or(parsed.name_date);
        groups.entry((file.ownership, scope, parsed.topic_key)).or_default().push(ParsedPolicy {
            file,
            effective_date,
            version: parsed.version,
        });
    }
    let mut superseded = BTreeSet::new();
    for group in groups.values() {
        for candidate in group {
            if group.iter().any(|other| candidate.file.file_id != other.file.file_id && supersedes(candidate, other)) {
                superseded.insert(candidate.file.file_id);
            }
        }
    }
    superseded
}
