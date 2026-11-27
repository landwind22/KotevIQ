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

const LINE_END_HYPHENS: [char; 3] = ['-', '\u{00AD}', '\u{2010}'];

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

fn units(text: &str) -> Vec<Unit> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::with_capacity(chars.len());
    let mut at = 0;
    while let Some(&c) = chars.get(at) {
        let after_letter = at.checked_sub(1).and_then(|prev| chars.get(prev)).is_some_and(|p| p.is_alphabetic());
        if LINE_END_HYPHENS.contains(&c)
            && after_letter
            && let Some(next) = after_one_line_break(&chars, at + 1)
            && chars.get(next).is_some_and(|n| n.is_alphabetic())
        {
            out.push(Unit::LineEndHyphen);
            at = next;
        } else if c.is_whitespace() {
            while chars.get(at).is_some_and(|w| w.is_whitespace()) {
                at += 1;
            }
            if !out.is_empty() && at < chars.len() {
                out.push(Unit::Char(' '));
            }
        } else {
            out.push(Unit::Char(c));
            at += 1;
        }
    }
    out
}

/// The canonical form of extracted text: whitespace runs become one space, the ends are trimmed,
/// and a word broken by a hyphen at a line end is joined. Quotes are stored in this form.
pub fn canonical(text: &str) -> String {
    units(text)
        .into_iter()
        .filter_map(|unit| match unit {
            Unit::Char(c) => Some(c),
            Unit::LineEndHyphen => None,
        })
        .collect()
}

/// Rule C-03: whether `quote` appears word for word in `page`, under the tolerances in the
/// module documentation.
pub fn appears_verbatim(quote: &str, page: &str) -> bool {
    let quote: Vec<char> = canonical(quote).chars().collect();
    let (Some(&first), Some(&last)) = (quote.first(), quote.last()) else {
        return false;
    };
    let page = units(page);
    let is_word = |unit: Option<&Unit>| match unit {
        Some(Unit::Char(c)) => c.is_alphanumeric(),
        Some(Unit::LineEndHyphen) => true,
        None => false,
    };
    (0..page.len()).any(|start| {
        let Some(end) = match_at(&page, start, &quote) else {
            return false;
        };
        let starts_clean = !first.is_alphanumeric() || !is_word(start.checked_sub(1).and_then(|p| page.get(p)));
        let ends_clean = !last.is_alphanumeric() || !is_word(page.get(end));
        starts_clean && ends_clean
    })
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
    "rev",
];

fn ends_with_abbreviation(before: &str) -> bool {
    let last = before.rsplit(' ').next().unwrap_or_default();
    let last = last.trim_start_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    let initial = last.chars().count() == 1 && last.chars().all(char::is_alphabetic);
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

/// The text of `phrase` as it is written in `text`, found without regard to ASCII case.
pub(crate) fn find_as_written<'a>(text: &'a str, phrase: &str) -> Option<&'a str> {
    let at = text.to_ascii_lowercase().find(phrase)?;
    text.get(at..at + phrase.len())
}
