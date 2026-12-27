//! What a suggestion says in words rather than figures: the names it uses and the claims it
//! makes. The coverage check holds both to the cited sources, as it holds figures (FR-34, C-09).
//!
//! - A name is a run of capitalised words, such as "Okpai Phase II" or "Bank of Industry". It
//!   must appear in one cited source as consecutive words. Case, accents, spacing, hyphens, the
//!   words "and", "of" and "the", and a trailing legal suffix ("Ltd", "Plc") do not count. A
//!   capitalised word that only starts a sentence is not a name, and a run that starts a sentence
//!   also passes without its first word.
//! - A claim is a clause: the text between sentence or clause punctuation, a line break, or the
//!   words "and", "but", "while" and "whereas". At least half of its key words must appear in the
//!   cited sources. A key word has three or more letters and is not a function word. Words
//!   compare on their first six letters without a plural "s", so "certified" matches
//!   "certificate" and "completed" matches "completion".
//!
//! These rules catch a name, body or client that no cited source mentions, and a claim built from
//! words the sources do not use. They do not read meaning. A suggestion that reuses a source's
//! own words to say something the source does not say passes: "not certified" turned into
//! "certified", two facts from one source joined into a third, or an invented clause shorter
//! than the true half of its sentence when no "and" or comma divides them. A faithful paraphrase
//! in other words ("on schedule" for "on time") fails and becomes a gap, which is the safe side.

use std::collections::BTreeSet;

use crate::facts::{Kind, Token, scan, stem, tokenize};

/// Words that carry no claim. Words shorter than three letters are skipped anyway.
const FUNCTION_WORDS: &[&str] = &[
    "the",
    "and",
    "for",
    "with",
    "from",
    "our",
    "ours",
    "its",
    "their",
    "this",
    "that",
    "these",
    "those",
    "are",
    "was",
    "were",
    "been",
    "being",
    "has",
    "have",
    "had",
    "having",
    "will",
    "would",
    "shall",
    "should",
    "can",
    "could",
    "may",
    "might",
    "must",
    "not",
    "all",
    "any",
    "each",
    "every",
    "both",
    "such",
    "than",
    "then",
    "there",
    "here",
    "which",
    "who",
    "whom",
    "whose",
    "what",
    "when",
    "where",
    "while",
    "also",
    "into",
    "onto",
    "over",
    "under",
    "about",
    "above",
    "below",
    "across",
    "after",
    "before",
    "between",
    "during",
    "through",
    "throughout",
    "within",
    "without",
    "upon",
    "per",
    "since",
    "until",
    "via",
    "more",
    "most",
    "less",
    "least",
    "very",
    "well",
    "just",
    "only",
    "own",
    "other",
    "others",
    "same",
    "some",
    "many",
    "much",
    "few",
    "one",
    "they",
    "them",
    "you",
    "your",
    "his",
    "her",
    "him",
    "she",
    "out",
    "off",
    "yet",
    "nor",
    "how",
    "why",
    "does",
    "did",
    "but",
    "whereas",
    "including",
    "approximately",
    "around",
];

/// Words that join the parts of one name, as in "Bank of Industry".
const NAME_JOINERS: &[&str] = &["of", "de"];

/// Words left out when names are compared.
const IGNORED_IN_NAMES: &[&str] = &["and", "of", "the"];

/// Legal suffixes left out at the end of a name, so "Kestrel Marine Ltd" also matches "Kestrel
/// Marine Limited" and "Kestrel Marine".
const LEGAL_SUFFIXES: &[&str] = &[
    "ltd",
    "limited",
    "plc",
    "inc",
    "incorporated",
    "llc",
    "llp",
    "lp",
    "corp",
    "corporation",
    "co",
    "company",
    "gmbh",
    "ag",
    "sa",
    "nv",
    "bv",
    "spa",
    "srl",
    "sarl",
    "sas",
    "pty",
    "pte",
    "bhd",
    "nig",
];

const CLAUSE_WORDS: &[&str] = &["and", "but", "while", "whereas"];

/// Lowercase with accents removed, so "Société", "SOCIÉTÉ" and "Socie\u{301}te\u{301}" compare
/// equal.
// shortcut: maps Latin-1 and Latin Extended-A letters and drops combining marks; letters such as
// "ß" and "æ" stay as they are. Add a Unicode decomposition table if client names in other
// scripts need it.
pub(crate) fn fold(text: &str) -> String {
    const FROM: &str = "àáâãäåçèéêëìíîïñòóôõöùúûüýÿāăąćĉċčďēĕėęěĝğġģĥĩīĭįĵķĺļľńņňōŏőŕŗřśŝşšţťũūŭůűųŵŷźżžøđħıŀłŧ";
    const TO: &str = "aaaaaaceeeeiiiinooooouuuuyyaaaccccdeeeeegggghiiiijklllnnnooorrrssssttuuuuuuwyzzzodhillt";
    text.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .map(|c| {
            if c.is_ascii() {
                return c;
            }
            FROM.chars().position(|from| from == c).and_then(|at| TO.chars().nth(at)).unwrap_or(c)
        })
        .collect()
}

/// The words of `text` as names are compared: folded, split at anything but a letter or digit,
/// without "and", "of" and "the".
pub(crate) fn name_words(text: &str) -> Vec<String> {
    fold(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !IGNORED_IN_NAMES.contains(w))
        .map(str::to_owned)
        .collect()
}

/// The words a name is matched on: [`name_words`] without trailing legal suffixes. A name made of
/// nothing else keeps them.
pub(crate) fn name_key(name: &str) -> Vec<String> {
    let mut key = name_words(name);
    while key.len() > 1 && key.last().is_some_and(|w| LEGAL_SUFFIXES.contains(&w.as_str())) {
        key.pop();
    }
    key
}

/// Whether two names stand for the same organisation, by the rule that [`mentions`] matches names on.
pub fn same_name(a: &str, b: &str) -> bool {
    name_key(a).concat() == name_key(b).concat()
}

/// Whether `key` appears in `words` as whole consecutive words, however the words are spaced or
/// joined: "petro nova" and "petronova" both hold the key "petronova", and the key "petro nova"
/// is held by both. "acme" does not hold "acme oil", and "acmeco" does not hold "acme".
pub(crate) fn mentions(words: &[String], key: &[String]) -> bool {
    let target = key.concat();
    !target.is_empty()
        && (0..words.len()).any(|start| {
            let mut joined = String::new();
            for word in &words[start..] {
                joined.push_str(word);
                if joined.len() >= target.len() {
                    return joined == target;
                }
            }
            false
        })
}

/// A word reduced for comparison: folded, without a plural "s", cut to six letters. "Valid" is too short to share
/// six letters with "validity", which the local model likes to write for it.
fn root(word: &str) -> String {
    let root: String = stem(&fold(word)).chars().take(6).collect();
    if root == "validi" { "valid".to_owned() } else { root }
}

/// What a cited source offers the name and claim rules.
#[derive(Debug)]
pub(crate) struct Vocabulary {
    words: Vec<String>,
    roots: BTreeSet<String>,
}

impl Vocabulary {
    pub(crate) fn of(text: &str) -> Self {
        let roots = text.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).map(root).collect();
        Self { words: name_words(text), roots }
    }
}

/// A run of capitalised words in a suggestion.
#[derive(Debug)]
pub(crate) struct Name {
    /// The name as written.
    pub(crate) text: String,
    key: Vec<String>,
    starts_sentence: bool,
}

impl Name {
    pub(crate) fn appears_in(&self, source: &Vocabulary) -> bool {
        mentions(&source.words, &self.key)
            || (self.starts_sentence && self.key.len() > 1 && mentions(&source.words, &self.key[1..]))
    }
}

/// One clause of a suggestion and its key words.
#[derive(Debug)]
pub(crate) struct Claim {
    /// The clause as written.
    pub(crate) text: String,
    keys: Vec<String>,
}

impl Claim {
    pub(crate) fn supported_by(&self, sources: &[&Vocabulary]) -> bool {
        let found = self.keys.iter().filter(|key| sources.iter().any(|s| s.roots.contains(*key))).count();
        2 * found >= self.keys.len()
    }
}

struct Reading<'t, 'a> {
    text: &'a str,
    tokens: &'t [Token<'a>],
    /// Tokens of a figure, a date or a standard, which [`crate::facts`] checks.
    in_fact: Vec<bool>,
    /// Tokens of an e-mail address, which the confidentiality check reports.
    in_email: Vec<bool>,
}

impl Reading<'_, '_> {
    fn word(&self, i: usize) -> Option<&str> {
        let token = self.tokens.get(i)?;
        let skipped = self.in_fact.get(i).copied().unwrap_or(true) || self.in_email.get(i).copied().unwrap_or(true);
        (token.kind == Kind::Word && !skipped).then_some(token.text)
    }

    fn is_sym(&self, i: usize, c: char) -> bool {
        self.tokens.get(i).is_some_and(|t| t.kind == Kind::Sym(c))
    }

    fn glued(&self, a: usize, b: usize) -> bool {
        self.tokens.get(a).zip(self.tokens.get(b)).is_some_and(|(a, b)| a.end == b.start)
    }

    fn line_break_before(&self, i: usize) -> bool {
        match (i.checked_sub(1).and_then(|p| self.tokens.get(p)), self.tokens.get(i)) {
            (Some(prev), Some(this)) => self.text[prev.end..this.start].contains('\n'),
            _ => false,
        }
    }

    fn starts_sentence(&self, i: usize) -> bool {
        i == 0
            || self.line_break_before(i)
            || self.tokens.get(i - 1).is_some_and(|t| matches!(t.kind, Kind::Sym('.' | '!' | '?' | ':')))
    }

    fn ends_clause(&self, i: usize) -> bool {
        let Some(token) = self.tokens.get(i) else {
            return true;
        };
        if self.in_fact.get(i).copied().unwrap_or(false) {
            return false;
        }
        match token.kind {
            Kind::Sym('.' | '-') => !(i > 0 && self.glued(i - 1, i) && self.glued(i, i + 1)),
            Kind::Sym(',' | ';' | ':' | '!' | '?' | '(' | ')' | '"' | '“' | '”' | '–' | '—' | '•') => true,
            Kind::Word => CLAUSE_WORDS.contains(&token.text.to_lowercase().as_str()),
            Kind::Num(_) | Kind::Sym(_) => false,
        }
    }

    fn span(&self, first: usize, last: usize) -> String {
        self.text[self.tokens[first].start..self.tokens[last].end].to_owned()
    }

    fn claims(&self) -> Vec<Claim> {
        let mut out = Vec::new();
        let mut first = None;
        for i in 0..=self.tokens.len() {
            let boundary = self.ends_clause(i) || self.line_break_before(i);
            if boundary && let Some(start) = first.take() {
                let keys: Vec<String> = (start..i)
                    .filter_map(|j| self.word(j))
                    .filter(|w| w.chars().count() >= 3 && !FUNCTION_WORDS.contains(&w.to_lowercase().as_str()))
                    .map(root)
                    .collect();
                if !keys.is_empty() {
                    out.push(Claim { text: self.span(start, i - 1), keys });
                }
            }
            if !self.ends_clause(i) && first.is_none() {
                first = Some(i);
            }
        }
        out
    }

    fn capitalised(&self, i: usize) -> bool {
        self.word(i).is_some_and(|w| w.starts_with(char::is_uppercase))
    }

    /// The index of the next capitalised word that continues the name ending at `last`.
    fn continues(&self, last: usize) -> Option<usize> {
        let next = last + 1;
        if self.line_break_before(next) {
            return None;
        }
        if self.capitalised(next) {
            return Some(next);
        }
        let joiner = self.word(next).is_some_and(|w| NAME_JOINERS.contains(&w))
            || self.is_sym(next, '&')
            || (self.is_sym(next, '-') && self.glued(last, next) && self.glued(next, next + 1));
        (joiner && !self.line_break_before(next + 1) && self.capitalised(next + 1)).then_some(next + 1)
    }

    fn names(&self) -> Vec<Name> {
        let filler = |w: &str| w.chars().count() < 2 || FUNCTION_WORDS.contains(&w.to_lowercase().as_str());
        let mut out = Vec::new();
        let mut i = 0;
        while i < self.tokens.len() {
            if !self.capitalised(i) {
                i += 1;
                continue;
            }
            let mut run = vec![i];
            while let Some(next) = run.last().and_then(|last| self.continues(*last)) {
                run.push(next);
            }
            let last = run.last().copied().unwrap_or(i);
            i = last + 1;
            let kept: Vec<usize> = run.into_iter().skip_while(|j| self.word(*j).is_some_and(filler)).collect();
            let Some(&first) = kept.first() else { continue };
            let starts_sentence = self.starts_sentence(first);
            if kept.len() == 1 && starts_sentence {
                continue;
            }
            let text = self.span(first, last);
            let key = name_key(&text);
            if !key.is_empty() {
                out.push(Name { text, key, starts_sentence });
            }
        }
        out
    }
}

/// The names and the claims in a suggestion.
pub(crate) fn read(text: &str) -> (Vec<Name>, Vec<Claim>) {
    let tokens = tokenize(text);
    let in_email = tokens.iter().map(|t| in_email(text, t)).collect();
    let mut in_fact = vec![false; tokens.len()];
    for (_, first, last) in scan(text, &tokens) {
        for flag in in_fact.iter_mut().take(last + 1).skip(first) {
            *flag = true;
        }
    }
    let reading = Reading { text, tokens: &tokens, in_fact, in_email };
    (reading.names(), reading.claims())
}

fn in_email(text: &str, token: &Token<'_>) -> bool {
    let before = text[..token.start].rsplit(char::is_whitespace).next().unwrap_or_default();
    let after = text[token.end..].split(char::is_whitespace).next().unwrap_or_default();
    before.contains('@') || after.contains('@') || token.text.contains('@')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fold_tables_line_up() {
        let from = "àáâãäåçèéêëìíîïñòóôõöùúûüýÿāăąćĉċčďēĕėęěĝğġģĥĩīĭįĵķĺļľńņňōŏőŕŗřśŝşšţťũūŭůűųŵŷźżžøđħıŀłŧ";
        let to = "aaaaaaceeeeiiiinooooouuuuyyaaaccccdeeeeegggghiiiijklllnnnooorrrssssttuuuuuuwyzzzodhillt";
        assert_eq!(from.chars().count(), to.chars().count());
        assert_eq!(fold("Société GÉNÉRALE Łódź İzmir"), "societe generale lodz izmir");
        assert_eq!(fold("Socie\u{301}te\u{301}"), "societe");
    }
}
