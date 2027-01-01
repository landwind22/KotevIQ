//! Text rules for tender pages: the canonical form, words, sentences and the quote verifier.
//!
//! Rule C-03 says a requirement's quote appears word for word on its cited page. "Word for word"
//! tolerates exactly two differences that PDF extraction introduces:
//!
//! 1. Whitespace. Any run of whitespace (spaces, tabs, line breaks, no-break spaces) counts as one
//!    space, and whitespace at either end of the quote is ignored.
//! 2. A hyphen at a line end between two letters, written `-`, U+00AD or U+2010. The quote may
//!    keep it or drop it, because extraction cannot tell a typesetter's break (`require-` /
//!    `ment`) from a compound word that happens to break there (`well-` / `known`).
//!
//! Nothing else is tolerated. Case, punctuation, digits, ligatures and curly quotes must match,
//! and a quote must start and end on a word boundary. A candidate that fails is dropped.

use std::collections::HashMap;

pub(crate) const LINE_END_HYPHENS: [char; 3] = ['-', '\u{00AD}', '\u{2010}'];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unit {
    Char(char),
    /// A hyphen that stood at a line end between two letters. The line break is gone.
    LineEndHyphen,
}

fn is_line_break(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{000B}' | '\u{000C}' | '\u{0085}' | '\u{2028}' | '\u{2029}')
}

fn skip_horizontal_space(chars: &[char], mut at: usize) -> usize {
    while chars.get(at).is_some_and(|c| c.is_whitespace() && !is_line_break(*c)) {
        at += 1;
    }
    at
}

/// Where the next word starts, if `chars[from..]` holds exactly one line break between spaces.
fn after_one_line_break(chars: &[char], from: usize) -> Option<usize> {
    let at = skip_horizontal_space(chars, from);
    let at = match (chars.get(at), chars.get(at + 1)) {
        (Some('\r'), Some('\n')) => at + 2,
        (Some(c), _) if is_line_break(*c) => at + 1,
        _ => return None,
    };
    Some(skip_horizontal_space(chars, at))
}

fn units_with_spans(text: &str) -> (Vec<Unit>, Vec<(usize, usize)>) {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::with_capacity(chars.len());
    let mut spans = Vec::with_capacity(chars.len());
    let mut at = 0;
    while let Some(&c) = chars.get(at) {
        let after_letter = at.checked_sub(1).and_then(|prev| chars.get(prev)).is_some_and(|p| p.is_alphabetic());
        if LINE_END_HYPHENS.contains(&c)
            && after_letter
            && let Some(next) = after_one_line_break(&chars, at + 1)
            && chars.get(next).is_some_and(|n| n.is_alphabetic())
        {
            out.push(Unit::LineEndHyphen);
            spans.push((at, next));
            at = next;
        } else if c.is_whitespace() {
            let ws_start = at;
            while chars.get(at).is_some_and(|w| w.is_whitespace()) {
                at += 1;
            }
            if !out.is_empty() && at < chars.len() {
                out.push(Unit::Char(' '));
                spans.push((ws_start, at));
            }
        } else {
            out.push(Unit::Char(c));
            spans.push((at, at + 1));
            at += 1;
        }
    }
    (out, spans)
}

/// The canonical form of extracted text: whitespace runs become one space, the ends are trimmed,
/// and a word broken by a hyphen at a line end is joined. Quotes are stored in this form.
pub fn canonical(text: &str) -> String {
    units_with_spans(text)
        .0
        .into_iter()
        .filter_map(|unit| match unit {
            Unit::Char(c) => Some(c),
            Unit::LineEndHyphen => None,
        })
        .collect()
}

/// Rule C-03: whether `quote` appears word for word in `page`, under the tolerances in the
/// module documentation. To check many quotes against one page, build a [`PageText`] once.
pub fn appears_verbatim(quote: &str, page: &str) -> bool {
    PageText::new(page).contains(quote)
}

/// A page prepared for rule C-03. Checking a quote costs about the quote's length, not the
/// page's: a long tender with no page breaks arrives as one page of thousands of clauses.
#[derive(Debug)]
pub struct PageText {
    units: Vec<Unit>,
    spans: Vec<(usize, usize)>,
    /// Where each whole word starts, keyed by its letters with any line-end hyphen removed.
    words: HashMap<String, Vec<usize>>,
}

fn is_word(unit: Option<&Unit>) -> bool {
    match unit {
        Some(Unit::Char(c)) => c.is_alphanumeric(),
        Some(Unit::LineEndHyphen) => true,
        None => false,
    }
}

impl PageText {
    pub fn new(page: &str) -> Self {
        let (units, spans) = units_with_spans(page);
        let mut words: HashMap<String, Vec<usize>> = HashMap::new();
        let mut at = 0;
        while at < units.len() {
            if !is_word(units.get(at)) {
                at += 1;
                continue;
            }
            let start = at;
            let mut word = String::new();
            while let Some(unit) = units.get(at).filter(|u| is_word(Some(u))) {
                if let Unit::Char(c) = unit {
                    word.push(*c);
                }
                at += 1;
            }
            words.entry(word).or_default().push(start);
        }
        Self { units, spans, words }
    }

    fn find_unit_span(&self, quote: &str) -> Option<(usize, usize)> {
        let quote: Vec<char> = canonical(quote).chars().collect();
        let (Some(&first), Some(&last)) = (quote.first(), quote.last()) else {
            return None;
        };
        let match_span_from = |start: usize| {
            let end = match_at(&self.units, start, &quote)?;
            let starts_clean =
                !first.is_alphanumeric() || !is_word(start.checked_sub(1).and_then(|p| self.units.get(p)));
            let ends_clean = !last.is_alphanumeric() || !is_word(self.units.get(end));
            (starts_clean && ends_clean).then_some((start, end))
        };
        match self.anchor(&quote) {
            Anchor::Absent => None,
            Anchor::At { offset, starts } => {
                starts.iter().filter_map(|&word| self.start_before(word, &quote[..offset])).find_map(match_span_from)
            }
            Anchor::None => (0..self.units.len()).find_map(match_span_from),
        }
    }

    /// Rule C-03: whether `quote` appears word for word on this page.
    pub fn contains(&self, quote: &str) -> bool {
        self.find_unit_span(quote).is_some()
    }

    /// Returns the raw Unicode scalar range `[start, end)` matching `quote` under rule C-03.
    pub fn find_char_span(&self, quote: &str) -> Option<(usize, usize)> {
        let (u_start, u_end) = self.find_unit_span(quote)?;
        let last_idx = u_end.checked_sub(1)?;
        let start = self.spans.get(u_start)?.0;
        let end = match self.units.get(last_idx) {
            Some(Unit::LineEndHyphen) => self.spans.get(last_idx)?.0.checked_add(1)?,
            Some(Unit::Char(_)) => self.spans.get(last_idx)?.1,
            None => return None,
        };
        Some((start, end))
    }

    /// The quote's rarest word on this page, as an offset into the quote and the page positions
    /// where it starts. Any match of the quote holds each of its words as a whole word of the
    /// page, unless the word touches a hyphen in the quote: that hyphen may stand for a line-end
    /// hyphen, which splits the word on the page.
    fn anchor(&self, quote: &[char]) -> Anchor<'_> {
        let mut best: Option<(usize, &[usize])> = None;
        let mut at = 0;
        while at < quote.len() {
            if !quote[at].is_alphanumeric() {
                at += 1;
                continue;
            }
            let start = at;
            while quote.get(at).is_some_and(|c| c.is_alphanumeric()) {
                at += 1;
            }
            let touches_hyphen =
                start.checked_sub(1).and_then(|p| quote.get(p)) == Some(&'-') || quote.get(at) == Some(&'-');
            if touches_hyphen {
                continue;
            }
            let word: String = quote[start..at].iter().collect();
            let Some(starts) = self.words.get(&word) else {
                return Anchor::Absent;
            };
            if best.is_none_or(|(_, fewest)| starts.len() < fewest.len()) {
                best = Some((start, starts.as_slice()));
            }
        }
        best.map_or(Anchor::None, |(offset, starts)| Anchor::At { offset, starts })
    }

    /// Where a match must start for `before`, the part of the quote ahead of its anchor, to end
    /// at page position `anchor`. A line-end hyphen sits between two letters, so walking back
    /// meets the same choice at each one as matching forward does.
    fn start_before(&self, anchor: usize, before: &[char]) -> Option<usize> {
        let mut at = anchor;
        let mut left = before.len();
        while let Some(&want) = left.checked_sub(1).and_then(|i| before.get(i)) {
            at = at.checked_sub(1)?;
            match *self.units.get(at)? {
                Unit::Char(c) if c == want => left -= 1,
                Unit::Char(_) => return None,
                Unit::LineEndHyphen if want == '-' => left -= 1,
                Unit::LineEndHyphen => {}
            }
        }
        Some(at)
    }
}

enum Anchor<'a> {
    /// A word of the quote is nowhere on the page.
    Absent,
    /// Every word of the quote touches a hyphen: try every position.
    None,
    At {
        offset: usize,
        starts: &'a [usize],
    },
}

/// Matches `quote` against `page` from `start`, and returns where the match ends.
fn match_at(page: &[Unit], start: usize, quote: &[char]) -> Option<usize> {
    if !matches!(page.get(start), Some(Unit::Char(_))) {
        return None;
    }
    let (mut at, mut matched) = (start, 0);
    while let Some(&want) = quote.get(matched) {
        match *page.get(at)? {
            Unit::Char(c) if c == want => matched += 1,
            Unit::Char(_) => return None,
            Unit::LineEndHyphen if want == '-' => matched += 1,
            Unit::LineEndHyphen => {}
        }
        at += 1;
    }
    Some(at)
}

/// Lowercase words: maximal runs of letters and digits.
pub(crate) fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect()
}

/// Whether `phrase`, lowercase words separated by single spaces, occurs as consecutive words.
pub(crate) fn has_phrase(words: &[String], phrase: &str) -> bool {
    let target: Vec<&str> = phrase.split(' ').collect();
    words.windows(target.len()).any(|window| window.iter().zip(&target).all(|(word, want)| word == want))
}

pub(crate) fn has_any(words: &[String], phrases: &[&str]) -> bool {
    phrases.iter().any(|phrase| has_phrase(words, phrase))
}

/// Words that end with a full stop without ending a sentence.
const ABBREVIATIONS: &[&str] = &[
    "e.g", "i.e", "etc", "no", "nos", "cl", "art", "sec", "para", "paras", "approx", "ltd", "co", "inc", "plc", "mr",
    "mrs", "ms", "dr", "st", "vs", "fig", "ref", "incl", "min", "max", "dept", "vol", "a.m", "p.m",
    // A document revision, as in "Document DB-001, Rev. 2".
    "rev", "al", "cf", "env", "sarl", "sas", "tél", "éd",
];

const LABEL_NOUNS: &[&str] = &[
    "form",
    "annex",
    "appendix",
    "schedule",
    "section",
    "part",
    "volume",
    "lot",
    "class",
    "grade",
    "option",
    "category",
    "envelope",
    "table",
    "exhibit",
    "figure",
    "item",
    "formulaire",
    "annexe",
    "bordereau",
    "chapitre",
    "article",
    "pièce",
    "tableau",
];

fn ends_with_abbreviation(before: &str) -> bool {
    let mut parts = before.rsplit(' ');
    let last = parts.next().unwrap_or_default();
    let prev = parts.next().unwrap_or_default().trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    let last = last.trim_start_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    let initial =
        last.chars().count() == 1 && last.chars().all(char::is_alphabetic) && !LABEL_NOUNS.contains(&prev.as_str());
    initial || ABBREVIATIONS.contains(&last.as_str())
}

/// Splits canonical text into sentences. A sentence ends at `.`, `?` or `!` followed by a space
/// and a capital letter, a digit or an opening bracket or quote, unless the full stop closes an
/// abbreviation or an initial.
pub(crate) fn sentences(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    for (at, c) in text.char_indices() {
        if !matches!(c, '.' | '?' | '!') {
            continue;
        }
        let end = at + c.len_utf8();
        let Some(next) = text[end..].strip_prefix(' ').and_then(|rest| rest.chars().next()) else {
            continue;
        };
        let opens =
            next.is_uppercase() || next.is_ascii_digit() || matches!(next, '(' | '"' | '\'' | '\u{201C}' | '\u{2018}');
        if !opens || (c == '.' && ends_with_abbreviation(&text[start..at])) {
            continue;
        }
        push_trimmed(&mut out, &text[start..end]);
        start = end;
    }
    push_trimmed(&mut out, &text[start..]);
    out
}

fn push_trimmed<'a>(out: &mut Vec<&'a str>, sentence: &'a str) {
    let sentence = sentence.trim();
    if !sentence.is_empty() {
        out.push(sentence);
    }
}

/// The text of `phrase` as it is written in `text`, matched case-insensitively on char boundaries.
pub(crate) fn find_as_written<'a>(text: &'a str, phrase: &str) -> Option<&'a str> {
    let target: Vec<char> = phrase.to_lowercase().chars().collect();
    if target.is_empty() {
        return None;
    }
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let last_start = chars.len().checked_sub(target.len())?;
    for start in 0..=last_start {
        let matched = chars[start..start + target.len()].iter().zip(&target).all(|(&(_, c), &want)| {
            let mut lower = c.to_lowercase();
            lower.next() == Some(want) && lower.next().is_none()
        });
        if matched {
            let from = chars[start].0;
            let to = chars.get(start + target.len()).map_or(text.len(), |&(idx, _)| idx);
            return text.get(from..to);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::PageText;

    fn slice(raw: &str, range: (usize, usize)) -> String {
        raw.chars().skip(range.0).take(range.1 - range.0).collect()
    }

    #[test]
    fn find_char_span_maps_canonical_quotes_back_to_raw_multiline_and_hyphenated_offsets() {
        let multiline = "Intro.\r\n\r\nThe Contractor shall  meet\r\nrequire-\nments for safety.";
        let page = PageText::new(multiline);
        let span = page.find_char_span("The Contractor shall meet requirements");
        assert_eq!(span.map(|r| slice(multiline, r)).as_deref(), Some("The Contractor shall  meet\r\nrequire-\nments"));
        assert_eq!(page.find_char_span("missing clause"), None);

        let soft = "Soft require\u{00AD}\nment check.";
        let soft_span = PageText::new(soft).find_char_span("requirement");
        assert_eq!(soft_span.map(|r| slice(soft, r)).as_deref(), Some("require\u{00AD}\nment"));

        let unicode_hyphen = "Dash require\u{2010}\nment check.";
        let unicode_span = PageText::new(unicode_hyphen).find_char_span("requirement");
        assert_eq!(unicode_span.map(|r| slice(unicode_hyphen, r)).as_deref(), Some("require\u{2010}\nment"));

        let trailing_hyphen = "A well-\nknown clause.";
        let hyphen_span = PageText::new(trailing_hyphen).find_char_span("well-");
        assert_eq!(hyphen_span.map(|r| slice(trailing_hyphen, r)).as_deref(), Some("well-"));
    }
}
