//! The format instructions of a tender (FR-93): page limits, file names, required forms and the order of the parts.
//!
//! A rule is a sentence of the text, word for word. Many sentences are a rule for a person to check. What a rule says is
//! read only where every word of it is known, because a draft is then called wrong. "The bid shall not exceed 40 pages" is
//! read. The same with "excluding annexes" is not, because nobody can tell what the drafts hold of the annexes.

use std::collections::{BTreeSet, HashMap};

use crate::candidates::{SUBMIT_VERBS, Strength, clause_prefix, furniture, has_cells, list_marker, strength_of};
use crate::text::{LINE_END_HYPHENS, canonical, has_any, has_phrase, sentences, words};

/// One format instruction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayoutRule {
    pub asks: Asks,
    /// The sentence, in canonical form (see [`crate::text`]).
    pub quote: String,
}

/// What a format instruction asks for.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Asks {
    Pages {
        /// The limit for the bid as a whole. None when the sentence sets another one, or when its words are not all known.
        at_most: Option<u32>,
    },
    FileName,
    /// The name of a form that belongs to this bid. None when a person has to read which one, or when it is needed.
    Form(Option<String>),
    Order,
}

/// A page can be one sentence of 100,000 words. Each rule copies its sentence, so the number of copies has an end.
const MOST_RULES_IN_A_SENTENCE: usize = 12;

/// The format instructions in one passage, in the order of the text.
pub fn layout_rules(text: &str) -> Vec<LayoutRule> {
    layout_rules_on_pages([text]).into_iter().map(|(_, rule)| rule).collect()
}

/// The format instructions of a document, each with the place of its page in `pages`. What a rule leaves out, and what it
/// depends on, can stand on the page before or after it.
pub fn layout_rules_on_pages<'a>(pages: impl IntoIterator<Item = &'a str>) -> Vec<(usize, LayoutRule)> {
    let on_page = |(page, text)| blocks(text).into_iter().map(move |text| Block { page, text });
    let blocks: Vec<Block> = pages.into_iter().enumerate().flat_map(on_page).collect();
    let mut rules = Vec::new();
    let mut condition = None;
    for (at, block) in blocks.iter().enumerate() {
        condition = Condition::over(block, at.checked_sub(1).map(|before| &blocks[before]), condition);
        let is_for_all = condition.is_none();
        let w = words(&block.text);
        let counts_all = is_for_all
            && !has_any(&w, NOT_COUNTED)
            && !has_any(&w, CHANGES_A_LIMIT)
            && !beside(&blocks, at).any(|block| has_any(&words(&block.text), CHANGES_A_LIMIT));
        for sentence in sentences(&block.text) {
            for asks in asks(sentence) {
                let asks = match asks {
                    Asks::Pages { at_most } => Asks::Pages { at_most: at_most.filter(|_| counts_all) },
                    Asks::Form(name) => Asks::Form(name.filter(|_| is_for_all)),
                    asks => asks,
                };
                rules.push((block.page, LayoutRule { asks, quote: sentence.to_owned() }));
            }
        }
    }
    rules
}

/// Lines that belong together, in canonical form.
struct Block {
    page: usize,
    text: String,
}

/// "The bid shall not exceed 40 pages. The annexes are not counted." The second can stand on a line of its own, and at the
/// top of the next page. A footer can stand between the two then.
fn beside(blocks: &[Block], at: usize) -> impl Iterator<Item = &Block> {
    let page = blocks[at].page;
    let next = [at.checked_sub(1), Some(at + 1)].into_iter().flatten().filter_map(|at| blocks.get(at));
    let over = [at.checked_sub(2), Some(at + 2)].into_iter().flatten().filter_map(|at| blocks.get(at));
    next.chain(over.filter(move |block| block.page != page))
}

/// A line such as "If the bidder is a joint venture:" stands above what may not be for this bid.
struct Condition {
    page: usize,
    clause: Option<String>,
}

impl Condition {
    /// The condition that `block` stands under, or that it sets. `before` is the block above it, and `held` its condition.
    fn over(block: &Block, before: Option<&Block>, held: Option<Self>) -> Option<Self> {
        let clause = clause_prefix(&block.text).map(|(number, _)| number);
        let is_header = |block: &Block| block.text.ends_with(':');
        let goes_on = |held: &Self| {
            before.is_some_and(is_header)
                || match (&clause, &held.clause) {
                    (Some(clause), Some(above)) => {
                        clause.strip_prefix(above.as_str()).is_some_and(|c| c.starts_with('.'))
                    }
                    (Some(_), None) => false,
                    (None, _) => list_marker(&block.text).is_some() || (held.page == block.page && !is_header(block)),
                }
        };
        if let Some(held) = held.filter(goes_on) {
            return Some(held);
        }
        if !is_header(block) {
            return None;
        }
        let w = sentences(&block.text).last().map(|last| words(last))?;
        let is_open = !is_for_every_bidder(&w, []) && !has_any(&w, COUNTS_FROM_NOW);
        is_open.then_some(Self { page: block.page, clause })
    }
}

/// Lines that belong together. A line that starts a clause, an item or a table row starts a block, and so does the line
/// after one that ends a sentence, because a form often puts one instruction on each line without a full stop.
fn blocks(text: &str) -> Vec<String> {
    let mut blocks: Vec<String> = Vec::new();
    let mut open = false;
    for line in text.lines().map(str::trim_end) {
        let start = line.trim_start();
        // The number of a page is no text of the tender. In an open sentence it can be the number of something.
        if !open && furniture(start).is_some() {
            continue;
        }
        let clause = clause_prefix(start);
        // A clause number is often set apart from its text by more than one space, and that is no table.
        let is_one_line = has_cells(clause.as_ref().map_or(start, |(_, text)| text)) || required_form(start).is_some();
        let begins = is_one_line || clause.is_some() || list_marker(start).is_some();
        match blocks.last_mut() {
            Some(block) if open && !begins => {
                block.push('\n');
                block.push_str(line);
            }
            _ => blocks.push(line.to_owned()),
        }
        open = !(start.is_empty() || line.ends_with(['.', ':', ';', '?', '!']) || is_one_line);
    }
    blocks.iter().map(|block| canonical(block)).filter(|block| !block.is_empty()).collect()
}

fn asks(sentence: &str) -> Vec<Asks> {
    let w = words(sentence);
    let mut asks = Vec::new();
    if limits_pages(&w) {
        let text = clause_prefix(sentence).map_or(sentence, |(_, text)| text);
        asks.push(Asks::Pages { at_most: limit_of_the_bid(&words(text)) });
    }
    let strength = strength_of(&w);
    let binds = strength.is_some();
    if names_files(&w, binds) {
        asks.push(Asks::FileName);
    }
    asks.extend(forms(sentence, &w, strength).into_iter().map(Asks::Form));
    if binds && has_any(&w, ORDERS) && !has_any(&w, &["precedence", "priority"]) {
        asks.push(Asks::Order);
    }
    asks
}

/// What stands before a number that is a limit.
const LIMITS: &[&str] = &[
    "exceed",
    "exceeds",
    "exceeding",
    "more than",
    "longer than",
    "in excess of",
    "maximum",
    "max",
    "up to",
    "limit",
    "limited to",
    "restricted to",
    "at most",
];
/// What stands after "40 pages", or between "40" and "page", when the number is a limit.
const LIMITS_AFTER: &[&str] = &["maximum", "max", "limit", "at most", "or less", "or fewer"];
/// What a page can be called between its number and the word.
const PAGE_ADJECTIVES: &[&str] = &[
    "a4", "a3", "letter", "size", "sized", "single", "double", "sided", "side", "spaced", "printed", "typed",
    "numbered", "written", "standard", "full", "total", "text",
];
/// What a limit can leave out. The clause that sets the limit names it then, and the lines beside it can name it too.
const NOT_COUNTED: &[&str] = &["annex", "annexes", "appendix", "appendices", "attachments", "cv", "cvs"];
/// The clause that sets a limit, or a line beside it, can say with one of these what the limit leaves out.
const CHANGES_A_LIMIT: &[&str] = &[
    "exclude",
    "excludes",
    "excluded",
    "excluding",
    "exclusive",
    "exclusion",
    "exclusions",
    "count",
    "counts",
    "counted",
    "counting",
    "except",
    "exception",
    "exceptions",
    "apart",
    "besides",
    "extra",
    "not include",
    "not included",
    "not including",
    "not part",
    "limit",
    "limits",
];
/// The most words between a limit and its number, as in "maximum length of the whole bid is 40 pages".
const MOST_WORDS_BETWEEN: usize = 8;

/// Whether the sentence sets a limit to a number of pages, of the bid or of anything else.
fn limits_pages(w: &[String]) -> bool {
    let mut from = 0;
    for (page, _) in w.iter().enumerate().filter(|(_, word)| matches!(word.as_str(), "page" | "pages")) {
        let Some(starts) = count_before(&w[from..page]).map(|starts| from + starts) else { continue };
        if follows_a_limit(&w[from..starts]) || LIMITS_AFTER.iter().any(|limit| after(&w[page + 1..], limit).is_some())
        {
            return true;
        }
        from = page + 1;
    }
    has_any(w, &["page limit", "page limits"]) || (has_any(w, &["number of pages", "page count"]) && has_any(w, LIMITS))
}

/// Where the number that counts the pages starts: "40", "40 A4", "forty (40)", "one hundred and one".
fn count_before(w: &[String]) -> Option<usize> {
    let counts = |word: &String| {
        value(word).is_some() || is_digits(word) || matches!(word.as_str(), "hundred" | "thousand" | "and")
    };
    let end = w.iter().rposition(|word| !PAGE_ADJECTIVES.contains(&word.as_str()))? + 1;
    let starts = w[..end].iter().rposition(|word| !counts(word)).map_or(0, |last| last + 1);
    (starts < end && w[end - 1] != "and").then_some(starts)
}

/// Whether the last limit in `before` belongs to the number after it: no other number stands between.
fn follows_a_limit(before: &[String]) -> bool {
    let ends = |limit: &&str| {
        let length = limit.split(' ').count();
        (length..=before.len()).rev().find(|&end| has_phrase(&before[end - length..end], limit))
    };
    LIMITS.iter().filter_map(ends).max().is_some_and(|end| {
        let between = &before[end..];
        between.len() <= MOST_WORDS_BETWEEN && !between.iter().any(|word| is_digits(word))
    })
}

/// "The bid shall not exceed 40 pages", and near it. Any other word, before or after, can change what the limit is for.
fn limit_of_the_bid(w: &[String]) -> Option<u32> {
    let w = after_any(w, &["the", "your", "each", "a"]).unwrap_or(w);
    let w = after_any(w, &["whole", "entire", "complete", "completed", "written"]).unwrap_or(w);
    let w = after_any(
        w,
        &["bid", "bids", "tender", "tenders", "proposal", "proposals", "offer", "offers", "submission", "submissions"],
    )?;
    let w = after_any(
        w,
        &[
            "shall not exceed",
            "must not exceed",
            "may not exceed",
            "shall not be longer than",
            "must not be longer than",
            "shall be no longer than",
            "must be no longer than",
            "shall be limited to",
            "must be limited to",
            "is limited to",
            "are limited to",
        ],
    )?;
    let (count, mut w) = count(w)?;
    // Not "double-sided": forty of them can be forty sheets.
    while let Some(rest) = after_any(w, &["a4", "single", "sided", "printed", "typed", "numbered", "standard"]) {
        w = rest;
    }
    let w = after_any(w, &["pages", "page"])?;
    let w = after_any(w, &["in length", "in total", "long"]).unwrap_or(w);
    (w.is_empty() && count > 0).then_some(count)
}

/// What stands after `phrase` at the start of `w`.
fn after<'a>(w: &'a [String], phrase: &str) -> Option<&'a [String]> {
    phrase.split(' ').try_fold(w, |w, want| w.split_first().filter(|(word, _)| *word == want).map(|(_, rest)| rest))
}

fn after_any<'a>(w: &'a [String], phrases: &[&str]) -> Option<&'a [String]> {
    phrases.iter().find_map(|phrase| after(w, phrase))
}

/// The number at the start of `w`: "40", "forty", "twenty five", "forty (40)".
fn count(w: &[String]) -> Option<(u32, &[String])> {
    let (first, mut rest) = w.split_first()?;
    let mut count = value(first)?;
    if !is_digits(first) {
        if count >= 20
            && let Some((units, more)) = rest.split_first()
            && let Some(units) = value(units).filter(|&n| n < 10 && !is_digits(units))
        {
            (count, rest) = (count + units, more);
        }
        if let Some((digits, more)) = rest.split_first().filter(|(word, _)| is_digits(word)) {
            // "Forty (50)" is a mistake that a person has to read.
            rest = value(digits).filter(|&n| n == count).map(|_| more)?;
        }
    }
    Some((count, rest))
}

fn is_digits(word: &str) -> bool {
    word.starts_with(|c: char| c.is_ascii_digit())
}

/// The number that one word says: "40", "seven", "forty".
fn value(word: &str) -> Option<u32> {
    const UNITS: [&str; 19] = [
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    const TENS: [&str; 8] = ["twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];
    let place = |list: &[&str]| list.iter().position(|name| *name == word).and_then(|at| u32::try_from(at).ok());
    if is_digits(word) {
        return word.parse().ok();
    }
    place(&UNITS).map(|at| at + 1).or_else(|| Some((place(&TENS)? + 2) * 10))
}

fn names_files(w: &[String], binds: bool) -> bool {
    let named = ["file name", "file names", "filename", "filenames", "file naming", "naming convention"];
    let told = ["files shall be named", "file shall be named", "files must be named", "file must be named"];
    let says_how = matches!(w, [first, ..] if first == "name") && has_any(w, &["file", "files"]) && has_any(w, &["as"]);
    (binds && has_any(w, &named)) || has_any(w, &told) || says_how
}

const ORDERS: &[&str] = &[
    "following order",
    "order set out",
    "order given",
    "order listed",
    "order shown",
    "order stated",
    "same order",
    "following sequence",
    "following structure",
    "structured as follows",
    "arranged as follows",
    "organised as follows",
    "organized as follows",
];
const FORM_VERBS: &[&str] =
    &["complete", "completed", "completing", "fill", "filled", "sign", "signed", "accompanied", "using", "use"];
/// The winner signs these after the award.
const AFTER_AWARD: &[&str] = &["form of agreement", "form of contract", "form of contract agreement"];
/// The form is not one for this bid.
const NOT_FOR_THIS_BID: &[&str] = &[
    "not submit",
    "not be submitted",
    "not include",
    "not be included",
    "not use",
    "not be used",
    "not complete",
    "not be completed",
    "not required",
    "not need",
    "successful",
    "winner",
    "winning",
    "awarded",
    "after award",
    "after the award",
    "upon award",
    "following award",
];
/// Besides the verbs above and the names of the forms, the words of a sentence that asks every bidder for a form. Any other
/// word can mean that this bid does not need it: "joint venture bidders", "if", "or", "preferably", "is deleted", and "the
/// contractor", who is the winner.
const KNOWN_WITH_A_FORM: &[&str] = &[
    // Who.
    "the",
    "a",
    "an",
    "each",
    "every",
    "all",
    "you",
    "your",
    "their",
    "its",
    "his",
    "her",
    "this",
    "s",
    "bidder",
    "bidders",
    "tenderer",
    "tenderers",
    "offeror",
    "offerors",
    "proposer",
    "proposers",
    "proponent",
    "proponents",
    "respondent",
    "respondents",
    // Must.
    "shall",
    "must",
    "is",
    "are",
    "be",
    "to",
    "has",
    "have",
    "required",
    "mandatory",
    "please",
    "need",
    "needs",
    // Hand in, besides the verbs above.
    "return",
    "returned",
    "stamped",
    "sealed",
    "dated",
    "seal",
    "signature",
    "duly",
    "fully",
    "properly",
    "also",
    // With what, and where the form is.
    "and",
    "with",
    "together",
    "in",
    "of",
    "for",
    "on",
    "at",
    "by",
    "from",
    "as",
    "it",
    "them",
    "following",
    "below",
    "above",
    "given",
    "set",
    "out",
    "form",
    "forms",
    "document",
    "documents",
    "original",
    "copy",
    "copies",
    "page",
    "pages",
    "bid",
    "bids",
    "tender",
    "tenders",
    "proposal",
    "proposals",
    "offer",
    "offers",
    "submission",
    "security",
    "bond",
    "guarantee",
    "declaration",
    "annex",
    "appendix",
    "schedule",
    "section",
    "part",
    "volume",
    "attachment",
    "envelope",
    // On a line above other lines.
    "requirements",
    "instructions",
    "returnable",
    "checklist",
    "list",
    "contents",
    "note",
    "notes",
    "general",
    "format",
    "arranged",
    "order",
    "sequence",
    "structured",
    "follows",
];
/// An addendum says with one of these that the words below it count from now on.
const COUNTS_FROM_NOW: &[&str] = &[
    "read as follows",
    "reads as follows",
    "replaced with",
    "replaced by",
    "substituted with",
    "substituted by",
    "is added",
    "are added",
    "add the following",
    "insert the following",
];

/// Whether each word is known, so that nothing in the sentence can keep it from being for this bid. `names` are the forms.
fn is_for_every_bidder<'a>(w: &[String], names: impl IntoIterator<Item = &'a str>) -> bool {
    let of_a_name: BTreeSet<String> = names.into_iter().flat_map(words).collect();
    let is_number =
        |word: &str| is_digits(word) || word.len() == 1 || word.chars().all(|c| matches!(c, 'i' | 'v' | 'x'));
    w.iter().all(|word| {
        let lists = [KNOWN_WITH_A_FORM, SUBMIT_VERBS, FORM_VERBS];
        of_a_name.contains(word) || is_number(word) || lists.iter().any(|list| list.contains(&word.as_str()))
    })
}

fn forms(sentence: &str, w: &[String], strength: Option<Strength>) -> Vec<Option<String>> {
    if let Some(line) = required_form(sentence) {
        // "Form of Tender (Schedule A)": the draft has the name, and perhaps not the rest.
        let ends = [line.find(['(', ',', ';', '&']), line.find(" and "), line.find(" / ")];
        let (name, rest) = line.split_at(ends.into_iter().flatten().min().unwrap_or(line.len()));
        let is_clear = |name: &&str| !name.is_empty() && !stands_for_several(name) && is_for_every_bidder(w, [*name]);
        let name = Some(name.trim()).filter(is_clear).map(str::to_owned);
        // "Form A, Form B" or "Form A and B": a person reads which other forms the line names.
        let joins = |token: &&str| matches!(*token, "" | "/" | "and");
        let mut others = rest.split([' ', ',', ';', '&']).filter(|token| !joins(token)).peekable();
        let is_one = !others.peek().is_some_and(|next| is_form_number(next)) && !others.any(is_form_word);
        return if is_one || name.is_none() { vec![name] } else { vec![name, None] };
    }
    if strength.is_none() || !(has_any(w, SUBMIT_VERBS) || has_any(w, FORM_VERBS)) {
        return Vec::new();
    }
    let named = named_forms(sentence);
    if has_any(w, NOT_FOR_THIS_BID) {
        // "Submit Form 4, and do not submit Form 5": a person reads which one the bid needs.
        return if named.len() > 1 && tells_to_hand_in(w) { vec![None] } else { Vec::new() };
    }
    // In a sentence of capitals nothing shows where the name ends.
    let is_clear =
        sentence.contains(char::is_lowercase) && is_for_every_bidder(w, named.iter().flatten().map(String::as_str));
    if is_clear || named.is_empty() { named } else { vec![None] }
}

/// Whether a verb of the sentence stands without a "not": "submit", and not "not submit" or "not be submitted".
fn tells_to_hand_in(w: &[String]) -> bool {
    let is_verb = |word: &String| [SUBMIT_VERBS, FORM_VERBS].iter().any(|verbs| verbs.contains(&word.as_str()));
    let is_negated = |before: &[String]| match before {
        [.., not, be] if be == "be" => not == "not",
        [.., not] => not == "not",
        [] => false,
    };
    w.iter().enumerate().any(|(at, word)| is_verb(word) && !is_negated(&w[..at]))
}

/// The forms that a sentence names, each one once. None stands for those that a person has to read.
fn named_forms(sentence: &str) -> Vec<Option<String>> {
    let tokens: Vec<&str> = sentence.split(' ').collect();
    let mut found = Vec::new();
    let mut seen = BTreeSet::new();
    for (at, token) in tokens.iter().enumerate() {
        let after = &tokens[at + 1..];
        let is_numbered = after.first().is_some_and(|next| is_form_number(bare(next)));
        let named = match token.trim_start_matches(['(', '"', '\u{201C}']) {
            "Form" | "FORM" | "Forms" | "FORMS" if after.first().is_some_and(|next| is_range(next)) => vec![None],
            // "Form A and B": a person reads which other forms the list names.
            "Form" | "FORM" if is_numbered && lists_more(after) => vec![form_name(&tokens[at..]), None],
            "Form" | "FORM" => form_name(&tokens[at..]).map(Some).into_iter().collect(),
            "Forms" | "FORMS" if is_numbered => vec![None],
            _ => Vec::new(),
        };
        for form in named {
            if form.as_deref().is_some_and(|name| AFTER_AWARD.contains(&name.to_lowercase().as_str())) {
                continue;
            }
            if seen.insert(form.as_deref().map(str::to_lowercase)) {
                if found.len() == MOST_RULES_IN_A_SENTENCE {
                    // A person reads which other forms the sentence names.
                    found.push(None);
                    return found;
                }
                found.push(form);
            }
        }
    }
    found
}

/// Whether more numbers follow the first one of `after`: "A and B", "4, 5".
fn lists_more(after: &[&str]) -> bool {
    let joins = |token: &str| matches!(token, "and" | "or" | "&" | "/" | "to" | "plus" | "\u{2013}" | "\u{2014}");
    let Some((number, rest)) = after.split_first() else { return false };
    let is_joined = number.ends_with([',', '&', '/']) || rest.first().is_some_and(|next| joins(next));
    is_joined && rest.iter().find(|token| !joins(token)).is_some_and(|next| is_form_number(bare(next)))
}

/// "1–5", with the dash of a range.
fn is_range(token: &str) -> bool {
    bare(token).split_once(['\u{2013}', '\u{2014}']).is_some_and(|(first, _)| is_form_number(first))
}

/// "Forms 1", "Form 1–5" or "Form 1 to Form 5": no draft has to hold these words.
fn stands_for_several(name: &str) -> bool {
    let tokens: Vec<&str> = name.split(' ').collect();
    let goes_on = |pair: &[&str]| {
        matches!(pair[0], "to" | "\u{2013}" | "\u{2014}") && (is_form_number(bare(pair[1])) || is_form_word(pair[1]))
    };
    bare(tokens[0]).eq_ignore_ascii_case("forms")
        || tokens.iter().any(|token| is_range(token))
        || tokens.windows(2).any(goes_on)
}

/// The name on a line such as "Required form: Form of Tender" or "9.1 (a) Required form: Form of Tender".
fn required_form(line: &str) -> Option<&str> {
    let line = clause_prefix(line).map_or(line, |(_, text)| text);
    let line = list_marker(line).map_or(line, |(_, text)| text);
    let (label, name) = line.split_once(':')?;
    let name = name.trim().trim_end_matches('.');
    (words(label) == ["required", "form"] && !name.is_empty()).then_some(name)
}

/// "The Form of Tender MUST be submitted."
const NO_PART_OF_A_NAME: &[&str] =
    &["and", "or", "with", "must", "shall", "should", "may", "will", "is", "are", "be", "not"];
/// The longest name of a form is "Form of Bid Security for the Performance of the Works", or near it.
const MOST_WORDS_IN_A_FORM: usize = 12;

/// "Form of Bid Security" or "Form TECH-3", at the start of `tokens`.
fn form_name(tokens: &[&str]) -> Option<String> {
    let second = tokens.get(1)?;
    if is_form_number(bare(second)) {
        return Some(format!("Form {}", bare(second)));
    }
    if !second.eq_ignore_ascii_case("of") {
        return None;
    }
    // "Form of Tender and Bid Security" can be one form or two. A draft that holds it holds "Form of Tender" either way.
    let ends = |token: &str| NO_PART_OF_A_NAME.contains(&bare(token).to_lowercase().as_str());
    let is_name = |token: &&str| token.starts_with(char::is_uppercase) && !is_form_word(token) && !ends(token);
    let mut name = vec!["Form", "of"];
    for (at, token) in tokens.iter().enumerate().take(MOST_WORDS_IN_A_FORM).skip(2) {
        let joins = matches!(*token, "of" | "for" | "the") && at > 2 && tokens.get(at + 1).is_some_and(is_name);
        if !joins && !is_name(token) {
            break;
        }
        name.push(bare(token));
        if token.ends_with([',', '.', ';', ':', ')', '"', '\u{201D}']) {
            break;
        }
    }
    (name.len() > 2).then(|| name.join(" "))
}

fn is_form_word(token: &str) -> bool {
    ["form", "forms"].contains(&bare(token).to_lowercase().as_str())
}

fn bare(token: &str) -> &str {
    token.trim_matches(|c: char| !c.is_alphanumeric())
}

/// "4", "A-1", "TECH-3", "IV", "B": digits, a Roman number or one letter, and no word in capitals.
fn is_form_number(text: &str) -> bool {
    let is_roman = || text.chars().all(|c| matches!(c, 'I' | 'V' | 'X'));
    text.chars().count() <= 12
        && text.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || matches!(c, '-' | '.' | '/'))
        && (text.contains(|c: char| c.is_ascii_digit()) || text.len() == 1 || (!text.is_empty() && is_roman()))
}

/// The words of the drafts, in which the check looks for the name of each form. A tender can name thousands.
#[derive(Debug)]
pub struct DraftWords {
    words: Vec<String>,
    places: HashMap<String, Vec<usize>>,
    /// The words that begin a longer form number: the "4" of "Form 4.1" or "Form 4/A", and the "A" of "Form A-1".
    go_on: BTreeSet<usize>,
}

impl DraftWords {
    pub fn of<'a>(texts: impl IntoIterator<Item = &'a str>) -> Self {
        let (mut words, mut go_on) = (Vec::new(), BTreeSet::new());
        // A word can be parted at the end of a line, or have a hyphen of its own there.
        let readings = texts.into_iter().flat_map(|text| {
            let is_parted = text.lines().any(|line| line.trim_end().ends_with(LINE_END_HYPHENS));
            [Some(text.to_owned()), is_parted.then(|| canonical(text))].into_iter().flatten()
        });
        for text in readings {
            for token in text.split_whitespace() {
                let mut parts = token.split(['-', '.', '/', '\u{2010}', '\u{2011}']).peekable();
                while let Some(part) = parts.next() {
                    words.extend(self::words(part));
                    let is_longer = parts.peek().is_some_and(|next| is_form_number(bare(next)));
                    if is_longer && part.ends_with(char::is_alphanumeric) {
                        go_on.insert(words.len() - 1);
                    }
                }
            }
            // No word is empty, so no name goes on from one draft into the next.
            words.push(String::new());
        }
        let mut places: HashMap<String, Vec<usize>> = HashMap::new();
        for (at, word) in words.iter().enumerate() {
            places.entry(word.clone()).or_default().push(at);
        }
        Self { words, places, go_on }
    }

    /// Whether a draft holds the name of a form, however its words are set apart and in capitals or not.
    pub fn name_form(&self, form: &str) -> bool {
        let is_numbered = form.split(' ').next_back().is_some_and(is_form_number);
        let form = words(form);
        let holds = |at: usize| {
            self.words[at..].starts_with(&form) && !(is_numbered && self.go_on.contains(&(at + form.len() - 1)))
        };
        let places = form.first().and_then(|first| self.places.get(first));
        places.is_some_and(|places| places.iter().any(|&at| holds(at)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(text: &str) -> Vec<Asks> {
        layout_rules(text).into_iter().map(|rule| rule.asks).collect()
    }

    /// The limit of the bid that each rule of the text sets.
    fn limits(text: &str) -> Vec<Option<u32>> {
        let limit = |asks| if let Asks::Pages { at_most } = asks { at_most } else { panic!("{text}: {asks:?}") };
        asked(text).into_iter().map(limit).collect()
    }

    #[test]
    fn fr_93_a_limit_of_the_bid_is_read_where_every_word_is_known() {
        for (text, at_most) in [
            ("The bid shall not exceed 40 pages.", 40),
            ("9.1 The bid shall not exceed 1 pages.", 1),
            ("The proposal must be no longer than twenty (20) pages.", 20),
            ("Your written proposal shall not exceed twenty-five pages in total.", 25),
            ("The bid is limited to 40 single-sided A4 pages.", 40),
            ("Proposals must not exceed forty pages.", 40),
        ] {
            assert_eq!(limits(text), [Some(at_most)], "{text}");
        }
        let beside =
            "9.1 The bid shall include Annex A.\n9.2 The bid shall not exceed 40 pages.\n9.3 Each page has a number.";
        assert_eq!(limits(beside), [Some(40)], "the lines beside it say nothing of the limit");
    }

    #[test]
    fn fr_93_any_other_page_limit_is_left_to_a_person() {
        for text in [
            "The bid shall not exceed 40 pages excluding annexes and CVs.",
            "The bid shall not exceed 40 pages. The annexes are not counted.",
            "The bid shall not exceed 40 pages. Certificates are not included.",
            "The bid shall not exceed 40 pages.\nThe annexes are not counted.",
            "9.1 The bid shall not exceed 40 pages.\n\n9.2 This limit does not apply to CVs.",
            "Certificates do not count.\nThe bid shall not exceed 40 pages.",
            "The bid shall not exceed 40 pages if the lot has one site.",
            "The bid shall not exceed 40 double-sided pages.",
            "The bid shall not exceed forty (50) pages.",
            "The bid shall not exceed one hundred and one pages.",
            "The bid shall not exceed 1,000 pages.",
            "The bid shall not exceed 0 pages.",
            "The bid shall not exceed 4294967296 pages.",
            "The bid shall not exceed 40 pages and each CV shall not exceed 3 pages.",
            "The bid should not exceed 40 pages.",
            "The Technical Proposal shall not exceed 40 pages.",
            "The first part of the bid shall not exceed 5 pages.",
            "Bids shall hold CVs of no more than 3 pages.",
            "The bid shall have a maximum of 3 pages for each key person.",
            "The maximum length of the whole bid is 60 pages.",
            "The page limit for the bid is 35.",
            "The page limit is set out in Table 1.",
            "The number of pages of the bid shall not exceed the limit in clause 12.",
            "Bids exceeding 50 pages will be rejected.",
            "There is a 45-page limit for the bid.",
            "The bid shall have one page at most.",
            "Maximum 10 pages.",
        ] {
            assert_eq!(limits(text), [None], "{text}");
        }
    }

    #[test]
    fn fr_93_what_a_limit_leaves_out_can_stand_on_the_next_page() {
        let limits = |pages: &[&str]| -> Vec<(usize, Asks)> {
            layout_rules_on_pages(pages.iter().copied()).into_iter().map(|(page, rule)| (page, rule.asks)).collect()
        };
        let (limit, leaves_out) = ("The bid shall be limited to 40 pages.", "The annexes are not counted.");
        let is_open = |page| vec![(page, Asks::Pages { at_most: None })];
        assert_eq!(limits(&[limit, leaves_out]), is_open(0));
        assert_eq!(limits(&[leaves_out, limit]), is_open(1));
        assert_eq!(limits(&[&format!("{limit}\nPage 1 of 2"), leaves_out]), is_open(0), "a page number between them");
        assert_eq!(limits(&[&format!("{limit}\nTender 27/014."), leaves_out]), is_open(0), "a footer between them");
        let foot = format!("{limit}\nTender 27/014.\nPage 1 of 2");
        assert_eq!(limits(&[&foot, leaves_out]), is_open(0), "both between them");
        assert_eq!(limits(&[limit, "The works start in May."]), [(0, Asks::Pages { at_most: Some(40) })]);
    }

    #[test]
    fn fr_93_what_stands_under_a_condition_is_left_to_a_person() {
        let four = "The bidder shall submit Form 4.";
        let form = |name: &str| Asks::Form(Some(name.to_owned()));
        for (text, forms) in [
            (format!("If the bidder is a joint venture:\n{four}"), vec![Asks::Form(None)]),
            (format!("After the award:\n{four}"), vec![Asks::Form(None)]),
            (
                format!("Where a partner takes part:\n(a) {four}\n(b) Each partner shall sign Form 5."),
                vec![Asks::Form(None); 2],
            ),
            (
                format!("9.1 If the bidder is a joint venture:\n9.1.1 {four}\n9.2 The bidder shall submit Form 5."),
                vec![Asks::Form(None), form("Form 5")],
            ),
            (format!("If the bidder is a joint venture:\nEach partner:\n(a) {four}"), vec![Asks::Form(None)]),
            (
                format!("If the bidder is a joint venture:\n{four}\nAll bidders:\nThe bidder shall submit Form 5."),
                vec![Asks::Form(None), form("Form 5")],
            ),
            (format!("All bidders:\n{four}"), vec![form("Form 4")]),
            (format!("Joint ventures:\n{four}"), vec![Asks::Form(None)]),
            (format!("The following clause is deleted:\n{four}"), vec![Asks::Form(None)]),
            (format!("Clause 7.1 is amended to read as follows:\n7.1 {four}"), vec![form("Form 4")]),
        ] {
            assert_eq!(asked(&text), forms, "{text}");
        }
        assert_eq!(limits("If the lot has one site:\nThe bid shall not exceed 40 pages."), [None]);
        let pages = ["If the bidder is a joint venture:", four, four];
        let found: Vec<_> = layout_rules_on_pages(pages).into_iter().map(|(page, rule)| (page, rule.asks)).collect();
        assert_eq!(found, [(1, Asks::Form(None)), (2, form("Form 4"))], "the page after that begins something new");
    }

    #[test]
    fn fr_93_a_number_of_something_else_is_no_page_limit() {
        for text in [
            "The completion period shall not exceed 90 days.",
            "The response time shall not exceed 90 days, as stated on the 3 pages of Annex B.",
            "The portal takes a maximum of 25 MB. The bid holds 40 pages.",
            "This document has 120 pages.",
            "The bid shall have at least 3 pages.",
            "See page 40 for the maximum penalty.",
            "The maximum price and pages with stamps are on the portal.",
            "Page 3 of 40",
        ] {
            assert_eq!(asked(text), [], "{text}");
        }
    }

    #[test]
    fn fr_93_a_rule_quotes_its_own_sentence() {
        let text = "9.1 Bids shall be in English. The bid shall not\nexceed 40 pages.\n9.2 The file name shall be LOT2-BID.docx.\nrequired form: Form of Tender\nThe works start in May.";
        let quotes: Vec<String> = layout_rules(text).into_iter().map(|rule| rule.quote).collect();
        assert_eq!(
            quotes,
            [
                "The bid shall not exceed 40 pages.",
                "9.2 The file name shall be LOT2-BID.docx.",
                "required form: Form of Tender"
            ]
        );
    }

    #[test]
    fn fr_93_a_clause_that_goes_on_in_the_next_line_is_one_rule() {
        let text = "3.2  Your written proposal shall not exceed 20 pages, excluding the forms\nand items 4 and 5.\nItem  Weight\nPrice  40";
        let quotes: Vec<String> = layout_rules(text).into_iter().map(|rule| rule.quote).collect();
        assert_eq!(
            quotes,
            ["3.2 Your written proposal shall not exceed 20 pages, excluding the forms and items 4 and 5."]
        );
    }

    /// Whoever writes a tender decides how long its sentences are.
    #[test]
    fn fr_93_a_sentence_of_forms_makes_no_more_text_than_it_holds() {
        let forms = (0..2_000).map(|n| format!("Form of Bond{n} ")).collect::<Vec<_>>().concat();
        let rules = layout_rules(&format!("The bidder shall submit {forms}"));
        let found: usize = rules.iter().map(|rule| rule.quote.len()).sum();
        assert!(found <= MOST_RULES_IN_A_SENTENCE * forms.len() * 2, "{} rules, {found} bytes", rules.len());
        assert_eq!(limits(&format!("The bid has {}", "max 3 pages ".repeat(30_000))), [None]);
        assert_eq!(asked(&format!("The bid has {}", "3 pages ".repeat(30_000))), []);
        let long = format!("The bidder shall submit the Form of {}", "Bond ".repeat(5_000));
        let rules = layout_rules(&long);
        let [LayoutRule { asks: Asks::Form(Some(name)), .. }] = rules.as_slice() else {
            panic!("{} rules", rules.len())
        };
        assert_eq!(name.split(' ').count(), MOST_WORDS_IN_A_FORM);
    }

    #[test]
    fn fr_93_a_sentence_with_more_forms_than_fit_says_so() {
        let ask = |last: usize| {
            let forms = (1..=last).map(|n| format!("Form {n}")).collect::<Vec<_>>().join(", ");
            asked(&format!("The bidder shall submit {forms}."))
        };
        let twelve = ask(MOST_RULES_IN_A_SENTENCE);
        assert!(twelve.len() == MOST_RULES_IN_A_SENTENCE && !twelve.contains(&Asks::Form(None)));
        for more in [1, 5] {
            assert_eq!(ask(MOST_RULES_IN_A_SENTENCE + more), [twelve.clone(), vec![Asks::Form(None)]].concat());
        }
    }

    #[test]
    fn fr_93_a_form_is_named_as_the_tender_names_it() {
        let form = |name: &str| Asks::Form(Some(name.to_owned()));
        for (text, forms) in [
            ("The bidder shall complete the Form of Bid Security, and return it.", vec![form("Form of Bid Security")]),
            ("Bidders must submit Form TECH-3 and Form 4.", vec![form("Form TECH-3"), form("Form 4")]),
            ("Bidders must submit Forms A-1 to A-5.", vec![Asks::Form(None)]),
            (
                "The Tenderer shall submit the Form of Tender. The Form of Tender must be signed.",
                vec![form("Form of Tender"); 2],
            ),
            ("The bidder shall sign the Form of Tender (Schedule A).", vec![form("Form of Tender")]),
            (
                "The bidder must submit the signed Form of Tender and Form of Bid Security with the bid.",
                vec![form("Form of Tender"), form("Form of Bid Security")],
            ),
            // One form or two: the draft holds the first words either way.
            ("The bidder shall sign the Form of Tender and Bid Security.", vec![form("Form of Tender")]),
            ("The bidder shall submit the FORM OF TENDER with the bid.", vec![form("Form of TENDER")]),
            ("Required form: Form of Tender (Schedule A)", vec![form("Form of Tender")]),
            ("Required form: Form of Tender and Bid Security", vec![form("Form of Tender")]),
            // One line can name more than one form.
            ("Required form: Form A and Form B", vec![form("Form A"), Asks::Form(None)]),
            ("Required form: Form A, Form B", vec![form("Form A"), Asks::Form(None)]),
            ("Required form: Form A & B", vec![form("Form A"), Asks::Form(None)]),
            ("Required form: Form of Tender / Form of Bid Security", vec![form("Form of Tender"), Asks::Form(None)]),
            ("Required form: Form of Tender / Bid Security", vec![form("Form of Tender")]),
            ("Required form: Form 4/A", vec![form("Form 4/A")]),
            ("Required form: Form of Tender (Schedule A), Form 4", vec![form("Form of Tender"), Asks::Form(None)]),
            ("Required form: Form A, Form B if applicable", vec![Asks::Form(None)]),
            ("9.1 Required form: Form of Tender", vec![form("Form of Tender")]),
            ("(a) Required form: Form of Tender", vec![form("Form of Tender")]),
            ("9.1 (a) Required form: Form of Tender", vec![form("Form of Tender")]),
            ("Bidders must submit Form A and B.", vec![form("Form A"), Asks::Form(None)]),
            ("Bidders must submit Form 4, 5 and 6.", vec![form("Form 4"), Asks::Form(None)]),
            ("Bidders must submit Form A, with the seal of the bidder.", vec![form("Form A")]),
            ("Bidders must submit Forms 1\u{2013}5.", vec![Asks::Form(None)]),
            ("Bidders must submit Form 1\u{2013}5.", vec![Asks::Form(None)]),
            ("9.1 Required form: Form 1", vec![form("Form 1")]),
            ("9.1 Required form: Form 1\u{2013}5", vec![Asks::Form(None)]),
            ("Required form: Form 1 \u{2013} 5", vec![Asks::Form(None)]),
            ("Required form: Form 1 to 5", vec![Asks::Form(None)]),
            ("Required form: Form 1 to Form 5", vec![Asks::Form(None)]),
            ("Required form: Forms 1 and 2", vec![Asks::Form(None)]),
            ("Bidders must submit Form 1 \u{2013} 5.", vec![form("Form 1"), Asks::Form(None)]),
            // Somebody has to read which form it is, or whether it is needed.
            ("THE BIDDER MUST SUBMIT THE FORM OF TENDER WITH THE BID.", vec![Asks::Form(None)]),
            ("A bidder that is a joint venture must submit Form 4, if it has one.", vec![Asks::Form(None)]),
            ("The bidder must submit Form A or Form B.", vec![Asks::Form(None)]),
            ("Bidders should submit Form 7.", vec![Asks::Form(None)]),
            ("Bidders are encouraged to submit Form 4.", vec![Asks::Form(None)]),
            ("Required form: Form 4 (preferred)", vec![Asks::Form(None)]),
            // Not every bidder, or not before the award.
            ("The contractor shall submit Form 9.", vec![Asks::Form(None)]),
            ("Joint venture bidders shall submit Form 4.", vec![Asks::Form(None)]),
            ("Bidders from abroad shall submit Form 4.", vec![Asks::Form(None)]),
            ("For Lot 2 the bidder shall submit Form 4.", vec![Asks::Form(None)]),
            ("The Form of Tender MUST be submitted.", vec![form("Form of Tender")]),
            ("The Form of Tender Shall Be Submitted with the bid.", vec![form("Form of Tender")]),
            ("Each bidder's bid must include the signed original of Form IV.", vec![form("Form IV")]),
            // The bid needs one form, and can do without the other.
            ("Bidders are encouraged to submit Form 4 but must submit Form 5.", vec![Asks::Form(None)]),
            ("Bidders must submit Form 5 and preferably Form 4.", vec![Asks::Form(None)]),
            ("Form 4 is recommended, and Form 5 must be submitted.", vec![Asks::Form(None)]),
            // One form belongs to this bid and the other does not.
            ("The bidder shall submit Form A but must not submit Form B.", vec![Asks::Form(None)]),
            ("Form A shall be submitted and Form B shall not be submitted.", vec![Asks::Form(None)]),
            ("Bidders shall submit Form 4, and the winner shall sign Form 5.", vec![Asks::Form(None)]),
            ("Required form: Form of Bond, if applicable", vec![Asks::Form(None)]),
            ("The bidder shall submit Form 4 provided that it is a joint venture.", vec![Asks::Form(None)]),
            ("In the event of a joint venture, the bidder shall submit Form 4.", vec![Asks::Form(None)]),
            ("The bidder shall complete Form 4 provided in Annex B.", vec![form("Form 4")]),
            // An addendum that takes a form out, or changes it.
            ("Clause 7.1 (The bidder shall submit Form 4) is deleted.", vec![Asks::Form(None)]),
            ("Clause 7.1 is replaced with: The bidder shall submit Form 5.", vec![Asks::Form(None)]),
            // Not with this bid.
            ("Bidders shall not submit Form 4 with the bid.", vec![]),
            ("Bidders shall not submit Form 4 or Form 5 with the bid.", vec![]),
            ("Form 4 and Form 5 shall not be submitted with the bid.", vec![]),
            ("The successful bidder shall sign the Form of Performance Bond.", vec![]),
            ("The winner shall sign the Form of Agreement.", vec![]),
            ("The form of the pipe shall be round when the contractor provides it.", vec![]),
            ("The annexes Form PART of the bid that the bidder must submit.", vec![]),
            ("Form 4 is on page 20.", vec![]),
        ] {
            assert_eq!(asked(text), forms, "{text}");
        }
        let drafts = DraftWords::of(["We enclose the FORM  of\nTender and Form 4A.", "The form was signed."]);
        assert!(drafts.name_form("Form of Tender"));
        assert!(!drafts.name_form("Form 4"));
        assert!(!DraftWords::of([]).name_form("Form 4"));
        // "Form 4.1" is another form than "Form 4". The end of a sentence or of a file name is no part of a number.
        let numbered = DraftWords::of([
            "Form A-1 and Form 4.1 (signed), Form TECH-3.docx, Form 7-signed. Form of Bond-2, Form 9/A",
        ]);
        for (name, is_there) in [
            ("Form A-1", true),
            ("Form 4.1", true),
            ("Form TECH-3", true),
            ("Form 7", true),
            ("Form of Bond", true),
            ("Form A", false),
            ("Form 4", false),
            ("Form 9/A", true),
            ("Form 9", false),
        ] {
            assert_eq!(numbered.name_form(name), is_there, "{name}");
        }
        assert!(!DraftWords::of(["Fill this Form", "4 completed projects"]).name_form("Form 4"), "two drafts");
        let parted = DraftWords::of(["We enclose the Form of Bid Secu-\nrity and Form TECH-\r\n3."]);
        assert!(parted.name_form("Form of Bid Security") && parted.name_form("Form TECH-3"));
    }

    #[test]
    fn fr_93_file_names_and_the_order_of_the_parts_are_rules() {
        assert_eq!(asked("Name each file as Lot_Bidder_Part.pdf."), [Asks::FileName]);
        assert_eq!(asked("Files shall be named as follows:"), [Asks::FileName]);
        assert_eq!(asked("The bid shall be arranged in the following order:"), [Asks::Order]);
        assert_eq!(asked("The file name is shown in the portal."), []);
        assert_eq!(asked("The contract documents shall be read in the following order of precedence:"), []);
    }
}
