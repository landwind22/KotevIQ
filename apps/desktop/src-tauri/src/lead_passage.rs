//! Finds in a lead's draft the part that is closest to a clause, so that the trace can quote it (ADR-0075).
//!
//! It compares words and nothing else. A person judges whether the part answers the clause.

use std::collections::{BTreeMap, BTreeSet};

use kotev_domain::tender::NonEmptyText;

/// Longer passages are cut: the draft itself holds the rest.
const MAX_PASSAGE_CHARS: usize = 700;
/// A longer line is a whole section without line breaks, so it is read sentence by sentence.
const LONG_LINE_CHARS: usize = 400;
/// A shorter line without a full stop is a heading, and what the lead says comes after it.
const HEADING_CHARS: usize = 80;
/// What a part that opens with the number of the clause is worth, in shared words.
const NAMED: u32 = 3;
/// Fewer shared words prove nothing.
const LEAST_SHARED: u32 = 3;

/// What tells a clause number from any other number in a sentence.
const BEFORE_A_CLAUSE: [&str; 13] = [
    "clause",
    "clauses",
    "section",
    "article",
    "articles",
    "item",
    "point",
    "paragraph",
    "para",
    "paragraphe",
    "requirement",
    "exigence",
    "annex",
];

/// Words that stand in nearly every clause, so that sharing one says nothing.
const COMMON: [&str; 28] = [
    "shall",
    "must",
    "should",
    "will",
    "with",
    "that",
    "this",
    "from",
    "have",
    "their",
    "which",
    "bidder",
    "tenderer",
    "tender",
    "contractor",
    "provide",
    "submit",
    "soumissionnaire",
    "doit",
    "devra",
    "avec",
    "dans",
    "pour",
    "cette",
    "leur",
    "offre",
    "fournir",
    "candidat",
];

struct Part {
    text: String,
    /// Sentences of one line stay together.
    line: usize,
    words: BTreeSet<String>,
    /// The rows of a form that stand directly below. They are quoted with the part and say nothing about how close it
    /// is, because a table of contents names every clause.
    rows: Vec<String>,
}

/// A draft, ready for one question per clause.
#[derive(Default)]
pub(crate) struct DraftParts {
    told: Vec<Part>,
    /// Lines that look like a table of contents. A row of a form does too: "Certificate number ........ 4471".
    rows: Vec<Part>,
}

impl DraftParts {
    pub(crate) fn of(draft: &str) -> Self {
        let mut parts = Self::default();
        for (line, text) in draft.lines().map(str::trim).enumerate() {
            let sentences = if text.chars().count() > LONG_LINE_CHARS { sentences(text) } else { vec![text] };
            for text in sentences.into_iter().filter(|text| !text.is_empty()) {
                let part = Part { text: text.to_owned(), line, words: words(text).collect(), rows: Vec::new() };
                if !is_contents_line(text) {
                    parts.told.push(part);
                    continue;
                }
                if let Some(above) = parts.told.last_mut() {
                    above.rows.push(part.text.clone());
                }
                parts.rows.push(part);
            }
        }
        parts
    }

    /// The part that is closest to a clause. None when no part opens with its number or shares enough of its words.
    /// A line of the table of contents names every clause and answers none, so a row counts only where nothing else
    /// does, and only for its words.
    pub(crate) fn closest_to(&self, clause_ref: Option<&str>, quote: &str) -> Option<NonEmptyText> {
        self.closest_parts(clause_ref, quote).and_then(passage)
    }

    /// The line behind the part that is closest to a clause and behind the rows that belong to it. None at the end of the
    /// draft, or when no part is close.
    pub(crate) fn line_behind(&self, clause_ref: Option<&str>, quote: &str) -> Option<usize> {
        let last = self.closest_parts(clause_ref, quote)?.last()?.line;
        self.told.iter().map(|part| part.line).find(|line| *line > last)
    }

    fn closest_parts(&self, clause_ref: Option<&str>, quote: &str) -> Option<&[Part]> {
        let wanted = wanted(quote);
        let scored = (0..self.told.len()).filter_map(|at| {
            let end = self.end_of(at);
            let parts = self.told.get(at..end)?;
            let named = clause_ref.zip(parts.first()).is_some_and(|(clause, first)| names(&first.text, clause));
            let (score, close) = shared(parts, &wanted);
            // Of two equal headings the later one is the section, and the first is the list of sections.
            let order = if named { at } else { self.told.len() - at };
            (named || close).then_some((score + if named { NAMED } else { 0 }, named, order, parts))
        });
        let told = scored.max_by_key(|(score, named, order, _)| (*score, *named, *order)).map(|(.., parts)| parts);
        told.or_else(|| {
            let rows = self.rows.iter().map(std::slice::from_ref);
            let close = rows.filter_map(|row| Some(shared(row, &wanted)).filter(|(_, close)| *close).zip(Some(row)));
            close.max_by_key(|((score, _), _)| *score).map(|(_, row)| row)
        })
    }

    /// A heading takes the part after it along, unless rows of its own answer it. A sentence takes the rest of its line
    /// as far as it is short.
    fn end_of(&self, at: usize) -> usize {
        let Some(first) = self.told.get(at) else { return at };
        let mut chars = first.text.chars().count();
        if chars < HEADING_CHARS && !first.text.ends_with(['.', '!', '?', ';']) {
            let answer = if first.rows.is_empty() { at + 2 } else { at + 1 };
            return answer.min(self.told.len());
        }
        let mut end = at + 1;
        while let Some(next) = self.told.get(end).filter(|next| next.line == first.line) {
            chars += next.text.chars().count();
            if chars > LONG_LINE_CHARS {
                break;
            }
            end += 1;
        }
        end
    }
}

/// What the words that some parts share with a clause are worth, and whether that makes them close to it.
fn shared(parts: &[Part], wanted: &BTreeMap<String, u32>) -> (u32, bool) {
    let total: u32 = wanted.values().sum();
    let found = wanted.iter().filter(|(word, _)| parts.iter().any(|part| part.words.contains(*word)));
    let (score, telling) = found.fold((0, false), |(sum, telling), (_, weight)| (sum + weight, telling || *weight > 1));
    (score, score >= LEAST_SHARED && (telling || score * 4 >= total))
}

fn passage(parts: &[Part]) -> Option<NonEmptyText> {
    let mut passage = String::new();
    let mut line = None;
    for part in parts {
        if let Some(before) = line.replace(part.line) {
            passage.push(if before == part.line { ' ' } else { '\n' });
        }
        passage.push_str(&part.text);
    }
    for row in parts.last().into_iter().flat_map(|part| &part.rows) {
        passage.push('\n');
        passage.push_str(row);
    }
    if let Some((cut, _)) = passage.char_indices().nth(MAX_PASSAGE_CHARS) {
        passage.truncate(cut);
        passage.push('…');
    }
    NonEmptyText::new(&passage).ok()
}

/// Cuts after a full stop that a capital letter or a number follows.
fn sentences(line: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut start = 0;
    for (at, _) in line.match_indices(['.', '!', '?']) {
        let rest = line.get(at + 1..).unwrap_or_default();
        let next = rest.trim_start();
        if next.len() < rest.len() && next.starts_with(|c: char| c.is_uppercase() || c.is_ascii_digit()) {
            found.extend(line.get(start..=at).map(str::trim));
            start = line.len() - next.len();
        }
    }
    found.extend(line.get(start..).map(str::trim));
    found
}

/// "6.1 Certificates ........ 3"
fn is_contents_line(text: &str) -> bool {
    let title = text.trim_end_matches(|c: char| c.is_ascii_digit());
    let leader = title.trim_end();
    title.len() < text.len() && (leader.ends_with("..") || leader.ends_with('…') || title.ends_with('\t'))
}

/// The words of a text in lower case, without the `s` of a plural.
fn words(text: &str) -> impl Iterator<Item = String> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(one_form)
}

fn one_form(word: &str) -> String {
    let word = word.to_lowercase();
    match word.strip_suffix('s') {
        Some(singular) if singular.chars().count() >= 4 => singular.to_owned(),
        _ => word,
    }
}

/// The words of a clause that tell it from others, and what each is worth. A standard, a form or an abbreviation says
/// more than a word.
fn wanted(quote: &str) -> BTreeMap<String, u32> {
    let shouts = !quote.contains(char::is_lowercase);
    let said = quote.split(|c: char| !c.is_alphanumeric()).filter_map(|word| {
        let chars = word.chars().count();
        let number = chars >= 3 && word.contains(|c: char| c.is_ascii_digit());
        let short_form = !shouts && chars >= 2 && word.chars().all(char::is_uppercase);
        let form = one_form(word);
        let plain = chars >= 4 && !COMMON.contains(&form.as_str());
        (number || short_form || plain).then_some((form, if number || short_form { 2 } else { 1 }))
    });
    said.collect()
}

/// Whether a text names a clause: at its start, or after a word like "clause".
fn names(text: &str, clause: &str) -> bool {
    let clause = clause.trim();
    let mut whole = text.match_indices(clause).filter(|(at, _)| {
        let before = text.get(..*at).and_then(|t| t.chars().next_back());
        let mut after = text.get(at + clause.len()..).unwrap_or_default().chars();
        let (next, second) = (after.next(), after.next());
        let goes_on =
            next.is_some_and(char::is_alphanumeric) || (next == Some('.') && second.is_some_and(char::is_alphanumeric));
        !(clause.is_empty() || goes_on || before.is_some_and(|c| c.is_alphanumeric() || c == '.'))
    });
    whole.any(|(at, _)| {
        let before = text.get(..at).unwrap_or_default().trim_end();
        let word = before.rsplit(|c: char| !c.is_alphanumeric()).next().unwrap_or_default().to_lowercase();
        // A lone digit at the start of a line can be any list.
        let opens = !before.contains(char::is_alphanumeric) && clause.contains(|c: char| !c.is_ascii_digit());
        opens || before.ends_with('§') || BEFORE_A_CLAUSE.contains(&word.as_str())
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]
mod tests {
    use super::*;

    const CLAUSE: &str = "The bidder shall hold a valid ISO 45001 certificate for the whole period of the contract and name its registrar.";

    fn closest(draft: &str) -> Option<String> {
        DraftParts::of(draft).closest_to(Some("6.1"), CLAUSE).map(|text| text.as_str().to_owned())
    }

    #[test]
    fn a_short_answer_is_found_by_the_standard_it_names() {
        let draft = "Our people are our strength.\nWe hold ISO 45001.\nOur fleet is new.";
        assert_eq!(closest(draft).unwrap(), "We hold ISO 45001.");
    }

    #[test]
    fn a_number_that_only_looks_like_the_clause_is_not_the_clause() {
        let answer = "Our registrar renewed the ISO 45001 certificate in May.";
        let draft = format!("Our safety budget rose by 6.1 percent last year.\n{answer}");
        assert_eq!(closest(&draft).unwrap(), answer);
        assert_eq!(closest("Our safety budget rose by 6.1 percent last year."), None);
    }

    #[test]
    fn the_section_is_quoted_and_not_the_table_of_contents() {
        let section = "6.1 Certificates\nThe registrar renewed it in May.";
        for contents in
            ["6.1 Certificates ........ 3\n6.2 Emergency response ........ 5", "6.1 Certificates 3\n6.2 Fire 5"]
        {
            assert_eq!(closest(&format!("Contents\n{contents}\nSafety\n{section}")).unwrap(), section);
        }
    }

    #[test]
    fn a_row_of_a_form_is_quoted_where_nothing_else_answers() {
        for row in ["ISO 45001 certificate number ........ 4471", "ISO 45001 certificate valid until\t2029"] {
            assert_eq!(closest(&format!("Company data\n{row}\nStaff ........ 120")).unwrap(), row);
            let answer = "Our registrar renewed the ISO 45001 certificate.";
            assert_eq!(closest(&format!("{row}\n{answer}")).unwrap(), answer);
        }
        assert_eq!(closest("6.1 Quality ........ 3"), None, "a list of sections answers nothing");
    }

    #[test]
    fn the_rows_below_a_heading_are_its_answer_and_not_the_next_heading() {
        let turnover = "The bidder shall state its annual turnover for the last two years.";
        let rows = "2024\t48\n2025\t52";
        for heading in ["7.2 Annual turnover", "7.2 Turnover\nOur audited turnover in millions:"] {
            let draft = DraftParts::of(&format!("{heading}\n{rows}\n7.3 Audited accounts\nAttached."));
            let found = draft.closest_to(Some("7.2"), turnover).unwrap();
            assert_eq!(found.as_str(), format!("{heading}\n{rows}"));
        }
        let contents = format!("Contents\n7.2 Annual turnover of the last years\t3\n7.3 Accounts\t5\n{turnover}");
        let found = DraftParts::of(&contents).closest_to(Some("7.2"), turnover).unwrap();
        assert_eq!(found.as_str(), turnover);
    }

    #[test]
    fn a_draft_without_line_breaks_is_read_sentence_by_sentence() {
        let filler = "We have built pipelines for forty years. ".repeat(20);
        let draft = format!("{filler}As clause 6.1 asks, the registrar renewed our ISO 45001 certificate. {filler}");
        let found = closest(&draft).unwrap();
        assert!(found.starts_with("As clause 6.1 asks, the registrar"), "{found}");
        assert!(found.chars().count() <= LONG_LINE_CHARS, "{found}");
    }

    #[test]
    fn the_part_that_names_the_clause_counts_where_no_other_shares_its_words() {
        assert_eq!(closest("Intro\nClause 6.1: see annex C.").unwrap(), "Clause 6.1: see annex C.");
        assert_eq!(closest("16.1 Fire\n6.10 Noise\n6.1.2 Dust is kept low."), None);
        assert_eq!(closest("The bidder shall provide this with that which they have."), None);
        assert_eq!(closest(""), None);
    }

    #[test]
    fn a_long_passage_is_cut_between_characters() {
        let found = closest(&format!("6.1 {}", "é".repeat(2_000))).unwrap();
        assert_eq!(found.chars().count(), MAX_PASSAGE_CHARS + 1);
    }
}
