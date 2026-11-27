//! The facts a suggestion may only repeat from its sources: numbers, dates, percentages, money
//! amounts and named standards. Each fact gets a canonical key, so "USD 1.2 million" and
//! "USD 1,200,000" are the same fact, and "250 million" is 250,000,000, never 250. It also gets a
//! label, the word that says what the figure counts, and a unit when that word follows the figure
//! ("250 staff", "24-inch").
//!
//! What is caught: digits in any of the forms above, including "15%", "15 per cent",
//! "10 March 2027", "March 10, 2027", "2027-03-10", "ISO 9001:2015", "BS EN 1090", "$2.5m". What is
//! missed: numbers written as words ("fifteen", "a dozen"), relative dates ("last year"), and
//! standards from bodies not in [`STANDARD_BODIES`]. Claims without digits are read by
//! [`crate::prose`].

use std::collections::BTreeSet;

/// Bodies whose name, followed by an identifier with a digit, cites a standard.
pub const STANDARD_BODIES: &[&str] =
    &["ISO", "IEC", "API", "ASME", "ASTM", "OHSAS", "NFPA", "IEEE", "NACE", "AWS", "DIN", "BS", "EN"];

const CURRENCY_SYMBOLS: &[(char, &str)] = &[('$', "USD"), ('€', "EUR"), ('£', "GBP"), ('₦', "NGN"), ('¥', "JPY")];

const CURRENCY_WORDS: &[(&str, &str)] = &[
    ("usd", "USD"),
    ("dollars", "USD"),
    ("eur", "EUR"),
    ("euros", "EUR"),
    ("gbp", "GBP"),
    ("ngn", "NGN"),
    ("naira", "NGN"),
    ("zar", "ZAR"),
    ("ghs", "GHS"),
    ("kes", "KES"),
    ("aed", "AED"),
    ("sar", "SAR"),
    ("cny", "CNY"),
    ("jpy", "JPY"),
];

const MULTIPLIERS: &[(&str, i128)] = &[
    ("thousand", 1_000),
    ("k", 1_000),
    ("million", 1_000_000),
    ("mn", 1_000_000),
    ("m", 1_000_000),
    ("billion", 1_000_000_000),
    ("bn", 1_000_000_000),
];

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

/// Words skipped when looking for a figure's label.
const LABEL_STOPWORDS: &[&str] = &[
    "a",
    "an",
    "the",
    "of",
    "in",
    "on",
    "at",
    "for",
    "to",
    "by",
    "with",
    "from",
    "and",
    "or",
    "is",
    "are",
    "was",
    "were",
    "be",
    "been",
    "our",
    "we",
    "its",
    "their",
    "this",
    "that",
    "as",
    "about",
    "over",
    "under",
    "around",
    "approximately",
    "some",
    "than",
    "more",
    "less",
    "up",
    "which",
    "has",
    "have",
    "had",
    "it",
    "per",
    "since",
];

/// A figure scaled by one million, so decimals compare exactly.
pub type Micros = i128;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FactKey {
    Amount {
        currency: &'static str,
        value: Micros,
    },
    Percent(Micros),
    Date {
        year: i16,
        month: i8,
        day: Option<i8>,
    },
    /// A date such as `03/04/2027` that reads both ways, kept as written.
    NumericDate(String),
    Number(Micros),
    Standard {
        body: String,
        id: String,
        year: Option<String>,
    },
    /// A numeric token that is not a plain number, such as the clause number `4.2.1`.
    Code(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fact {
    pub key: FactKey,
    /// The fact as written.
    pub text: String,
    /// The word that says what the figure counts, such as "staff" in "250 staff" or "workforce"
    /// in "a workforce of 250".
    pub label: Option<String>,
    /// The label when it follows the figure, as in "250 staff" or "24-inch": the thing counted.
    /// A source supports the figure only in a sentence that also names this unit.
    pub unit: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Word,
    Num(Option<Micros>),
    Sym(char),
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Token<'a> {
    pub(crate) kind: Kind,
    pub(crate) text: &'a str,
    pub(crate) start: usize,
    pub(crate) end: usize,
}

fn parse_number(raw: &str) -> Option<Micros> {
    let (int, frac) = raw.split_once('.').unwrap_or((raw, ""));
    if frac.contains(['.', ',']) || frac.len() > 6 {
        return None;
    }
    let groups: Vec<&str> = int.split(',').collect();
    let grouped_ok = groups.len() == 1
        || (groups.first().is_some_and(|g| (1..=3).contains(&g.len())) && groups.iter().skip(1).all(|g| g.len() == 3));
    let digits = groups.concat();
    if !grouped_ok || digits.is_empty() || digits.len() > 24 {
        return None;
    }
    let whole: i128 = digits.parse().ok()?;
    let fraction: i128 = if frac.is_empty() { 0 } else { format!("{frac:0<6}").parse().ok()? };
    whole.checked_mul(1_000_000)?.checked_add(fraction)
}

pub(crate) fn tokenize(text: &str) -> Vec<Token<'_>> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let end_of = |i: usize| chars.get(i).map_or(text.len(), |(at, _)| *at);
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(&(start, c)) = chars.get(i) {
        let mut j = i + 1;
        let kind = if c.is_whitespace() {
            i = j;
            continue;
        } else if c.is_ascii_digit() {
            while let Some(&(_, d)) = chars.get(j) {
                let digit_follows = chars.get(j + 1).is_some_and(|(_, n)| n.is_ascii_digit());
                if d.is_ascii_digit() || (matches!(d, '.' | ',') && digit_follows) {
                    j += 1;
                } else {
                    break;
                }
            }
            Kind::Num(parse_number(&text[start..end_of(j)]))
        } else if c.is_alphabetic() {
            while chars.get(j).is_some_and(|(_, d)| d.is_alphabetic()) {
                j += 1;
            }
            Kind::Word
        } else {
            Kind::Sym(c)
        };
        let end = end_of(j);
        out.push(Token { kind, text: &text[start..end], start, end });
        i = j;
    }
    out
}

fn adjacent(a: &Token<'_>, b: &Token<'_>) -> bool {
    a.end == b.start
}

fn lower(token: &Token<'_>) -> String {
    token.text.to_lowercase()
}

/// A word without a plural "s": "staff" and "years" become "staff" and "year".
pub(crate) fn stem(word: &str) -> String {
    match word.strip_suffix('s') {
        Some(stem) if word.len() > 3 && !word.ends_with("ss") => stem.to_owned(),
        _ => word.to_owned(),
    }
}

fn month_of(token: &Token<'_>) -> Option<i8> {
    if token.kind != Kind::Word || !token.text.starts_with(char::is_uppercase) {
        return None;
    }
    let word = lower(token);
    let word = if word == "sept" { "sep".to_owned() } else { word };
    let at = MONTHS.iter().position(|m| *m == word || (word.len() == 3 && m.starts_with(&word)))?;
    i8::try_from(at + 1).ok()
}

fn year_of(token: &Token<'_>) -> Option<i16> {
    let year: i16 = (token.kind != Kind::Word && token.text.len() == 4).then(|| token.text.parse().ok()).flatten()?;
    (1900..=2200).contains(&year).then_some(year)
}

fn day_of(token: &Token<'_>) -> Option<i8> {
    let day: i8 =
        (token.text.len() <= 2 && matches!(token.kind, Kind::Num(_))).then(|| token.text.parse().ok()).flatten()?;
    (1..=31).contains(&day).then_some(day)
}

struct Reader<'t, 'a> {
    tokens: &'t [Token<'a>],
}

impl<'a> Reader<'_, 'a> {
    fn get(&self, i: usize) -> Option<&Token<'a>> {
        self.tokens.get(i)
    }

    fn is_sym(&self, i: usize, c: char) -> bool {
        self.get(i).is_some_and(|t| t.kind == Kind::Sym(c))
    }

    fn is_word(&self, i: usize, word: &str) -> bool {
        self.get(i).is_some_and(|t| t.kind == Kind::Word && t.text.eq_ignore_ascii_case(word))
    }

    fn number(&self, i: usize) -> Option<Micros> {
        match self.get(i)?.kind {
            Kind::Num(value) => value,
            _ => None,
        }
    }

    /// The day's ordinal suffix, if any, then the index after it.
    fn skip_ordinal(&self, i: usize) -> usize {
        let ordinal = self
            .get(i)
            .zip(i.checked_sub(1).and_then(|p| self.get(p)))
            .is_some_and(|(t, prev)| adjacent(prev, t) && matches!(lower(t).as_str(), "st" | "nd" | "rd" | "th"));
        if ordinal { i + 1 } else { i }
    }

    fn standard(&self, i: usize) -> Option<(FactKey, usize)> {
        let bodies =
            self.tokens[i..].iter().take_while(|t| t.kind == Kind::Word && STANDARD_BODIES.contains(&t.text)).count();
        if bodies == 0 {
            return None;
        }
        let first = i + bodies;
        let mut last = first;
        if !matches!(self.get(first).map(|t| t.kind), Some(Kind::Word | Kind::Num(_))) {
            return None;
        }
        while let (Some(here), Some(next)) = (self.get(last), self.get(last + 1)) {
            let joins = match next.kind {
                Kind::Word | Kind::Num(_) => true,
                Kind::Sym('.' | '-' | '/') => {
                    self.get(last + 2).is_some_and(|after| adjacent(next, after) && after.kind != Kind::Sym(':'))
                }
                Kind::Sym(_) => false,
            };
            if !(adjacent(here, next) && joins) {
                break;
            }
            last += 1;
        }
        let ids = &self.tokens[first..=last];
        if !ids.iter().any(|t| matches!(t.kind, Kind::Num(_))) {
            return None;
        }
        let id: String = ids.iter().map(|t| t.text).collect::<String>().to_uppercase();
        let body = self.tokens[i..first].iter().map(|t| t.text).collect::<Vec<_>>().join(" ");
        let with_year = self.is_sym(last + 1, ':') && self.get(last + 2).and_then(year_of).is_some();
        let (year, end) =
            if with_year { (self.get(last + 2).map(|t| t.text.to_owned()), last + 2) } else { (None, last) };
        Some((FactKey::Standard { body, id, year }, end))
    }

    fn currency_at(&self, i: usize) -> Option<(&'static str, usize)> {
        let token = self.get(i)?;
        if let Kind::Sym(c) = token.kind {
            return CURRENCY_SYMBOLS.iter().find(|(symbol, _)| *symbol == c).map(|(_, code)| (*code, i));
        }
        if self.is_word(i, "US") && self.is_sym(i + 1, '$') {
            return Some(("USD", i + 1));
        }
        let word = lower(token);
        CURRENCY_WORDS.iter().find(|(w, _)| *w == word).map(|(_, code)| (*code, i))
    }

    /// A multiplier after a number at `i`, and the index of the last token used. A glued "m"
    /// means million only in money ("$2.5m"); elsewhere it is usually metres ("15m").
    fn scaled(&self, i: usize, value: Micros, money: bool) -> (Micros, usize) {
        let multiplier = self.get(i + 1).filter(|t| t.kind == Kind::Word).and_then(|t| {
            let word = lower(t);
            let glued_only = matches!(word.as_str(), "k" | "m");
            let ok = (money || word != "m") && (!glued_only || self.get(i).is_some_and(|n| adjacent(n, t)));
            MULTIPLIERS.iter().find(|(w, _)| *w == word).filter(|_| ok).map(|(_, m)| *m)
        });
        match multiplier {
            Some(m) => (value.saturating_mul(m), i + 1),
            None => (value, i),
        }
    }

    fn amount(&self, i: usize) -> Option<(FactKey, usize)> {
        if let Some((currency, at)) = self.currency_at(i)
            && let Some(value) = self.number(at + 1)
        {
            let (value, end) = self.scaled(at + 1, value, true);
            return Some((FactKey::Amount { currency, value }, end));
        }
        let value = self.number(i)?;
        let (value, end) = self.scaled(i, value, true);
        let (currency, end) = self.currency_at(end + 1).filter(|(_, at)| *at == end + 1)?;
        Some((FactKey::Amount { currency, value }, end))
    }

    fn percent(&self, i: usize) -> Option<(FactKey, usize)> {
        let value = self.number(i)?;
        if self.is_sym(i + 1, '%') || self.is_word(i + 1, "percent") {
            Some((FactKey::Percent(value), i + 1))
        } else if self.is_word(i + 1, "per") && self.is_word(i + 2, "cent") {
            Some((FactKey::Percent(value), i + 2))
        } else {
            None
        }
    }

    fn date(&self, i: usize) -> Option<(FactKey, usize)> {
        let token = self.get(i)?;
        if let Some(year) = year_of(token)
            && self.is_sym(i + 1, '-')
            && self.is_sym(i + 3, '-')
            && let (Some(m), Some(d)) = (self.get(i + 2), self.get(i + 4))
            && m.text.len() == 2
            && d.text.len() == 2
        {
            let (month, day): (i8, i8) = (m.text.parse().ok()?, d.text.parse().ok()?);
            if (1..=12).contains(&month) && (1..=31).contains(&day) {
                return Some((FactKey::Date { year, month, day: Some(day) }, i + 4));
            }
        }
        if self.is_sym(i + 1, '/') && self.is_sym(i + 3, '/') && self.get(i + 4).and_then(year_of).is_some() {
            let (a, b): (i8, i8) = (token.text.parse().ok()?, self.get(i + 2)?.text.parse().ok()?);
            let year = self.get(i + 4).and_then(year_of)?;
            let key = match (a > 12, b > 12) {
                (true, false) => FactKey::Date { year, month: b, day: Some(a) },
                (false, true) => FactKey::Date { year, month: a, day: Some(b) },
                _ => FactKey::NumericDate(format!("{}/{}/{}", token.text, self.get(i + 2)?.text, year)),
            };
            return Some((key, i + 4));
        }
        if let Some(day) = day_of(token) {
            let mut at = self.skip_ordinal(i + 1);
            if self.is_word(at, "of") {
                at += 1;
            }
            if let Some(month) = self.get(at).and_then(month_of) {
                let year_at = if self.is_sym(at + 1, ',') { at + 2 } else { at + 1 };
                let year = self.get(year_at).and_then(year_of)?;
                return Some((FactKey::Date { year, month, day: Some(day) }, year_at));
            }
            return None;
        }
        let month = month_of(token)?;
        if let Some(day) = self.get(i + 1).and_then(day_of) {
            let at = self.skip_ordinal(i + 2);
            let year_at = if self.is_sym(at, ',') { at + 1 } else { at };
            let year = self.get(year_at).and_then(year_of)?;
            return Some((FactKey::Date { year, month, day: Some(day) }, year_at));
        }
        let year = self.get(i + 1).and_then(year_of)?;
        Some((FactKey::Date { year, month, day: None }, i + 1))
    }

    fn plain(&self, i: usize) -> Option<(FactKey, usize)> {
        let token = self.get(i)?;
        match token.kind {
            Kind::Num(Some(value)) => {
                let (value, end) = self.scaled(i, value, false);
                Some((FactKey::Number(value), end))
            }
            Kind::Num(None) => Some((FactKey::Code(token.text.to_owned()), i)),
            _ => None,
        }
    }

    /// The content word right after the figure ending at `last`, or after a hyphen glued to it.
    fn unit(&self, last: usize) -> Option<String> {
        let glued = |a: usize, b: usize| self.get(a).zip(self.get(b)).is_some_and(|(a, b)| adjacent(a, b));
        let at = if self.is_sym(last + 1, '-') && glued(last, last + 1) && glued(last + 1, last + 2) {
            last + 2
        } else {
            last + 1
        };
        self.get(at).filter(|t| is_content(t)).map(|t| stem(&lower(t)))
    }

    fn label(&self, first: usize, last: usize) -> Option<String> {
        if let Some(unit) = self.unit(last) {
            return Some(unit);
        }
        let mut skipped = 0;
        for token in self.tokens[..first].iter().rev() {
            match token.kind {
                Kind::Sym('.' | ';' | '!' | '?') | Kind::Num(_) => return None,
                Kind::Sym(_) => {}
                Kind::Word if is_content(token) => return Some(stem(&lower(token))),
                Kind::Word => {
                    skipped += 1;
                    if skipped > 2 {
                        return None;
                    }
                }
            }
        }
        None
    }
}

fn is_content(t: &Token<'_>) -> bool {
    t.kind == Kind::Word && t.text.chars().count() >= 2 && !LABEL_STOPWORDS.contains(&lower(t).as_str())
}

/// Every fact in the tokens of `text`, in order, with the indexes of its first and last token.
pub(crate) fn scan(text: &str, tokens: &[Token<'_>]) -> Vec<(Fact, usize, usize)> {
    let reader = Reader { tokens };
    // Order matters: a standard or a date holds numbers that would otherwise read as plain numbers.
    let readers = [Reader::standard, Reader::amount, Reader::percent, Reader::date, Reader::plain];
    let mut out = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let Some((key, last)) = readers.iter().find_map(|read| read(&reader, i)) else {
            i += 1;
            continue;
        };
        let (label, unit) = match key {
            FactKey::Standard { .. } | FactKey::Code(_) => (None, None),
            _ => (reader.label(i, last), reader.unit(last)),
        };
        let span =
            tokens.get(i).zip(tokens.get(last)).map(|(a, b)| text[a.start..b.end].to_owned()).unwrap_or_default();
        out.push((Fact { key, text: span, label, unit }, i, last));
        i = last + 1;
    }
    out
}

/// Every fact in `text`, in order.
pub fn facts(text: &str) -> Vec<Fact> {
    scan(text, &tokenize(text)).into_iter().map(|(fact, ..)| fact).collect()
}

/// One sentence of a source: the numbers it states, each with its multiplier applied, wherever
/// it stands (alone, in a date, an amount or a standard), and its words without a plural "s".
#[derive(Debug, Default)]
pub(crate) struct Sentence {
    pub(crate) numbers: BTreeSet<Micros>,
    pub(crate) words: BTreeSet<String>,
}

/// The sentences of `text`, split at `.`, `!`, `?`, `;` and line breaks.
pub(crate) fn sentences(text: &str) -> Vec<Sentence> {
    let tokens = tokenize(text);
    let reader = Reader { tokens: &tokens };
    let mut out = vec![Sentence::default()];
    for (i, token) in tokens.iter().enumerate() {
        let line_break = i.checked_sub(1).is_some_and(|p| text[tokens[p].end..token.start].contains('\n'));
        if line_break && out.last().is_some_and(|s| !s.numbers.is_empty() || !s.words.is_empty()) {
            out.push(Sentence::default());
        }
        let Some(sentence) = out.last_mut() else { continue };
        match token.kind {
            Kind::Num(Some(value)) => {
                sentence.numbers.insert(reader.scaled(i, value, false).0);
            }
            Kind::Word => {
                sentence.words.insert(stem(&lower(token)));
            }
            Kind::Sym('.' | '!' | '?' | ';') => out.push(Sentence::default()),
            Kind::Num(None) | Kind::Sym(_) => {}
        }
    }
    out
}
