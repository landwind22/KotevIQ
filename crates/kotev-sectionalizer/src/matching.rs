//! Which clause a question asked in the asker's own words is about (FR-97, UC-14).
//!
//! A question and a clause are both read as terms: a concept of the [`vocabulary`](crate::vocabulary)
//! where a phrase names one, and a word root everywhere else, so "welders" and "welding", or "down
//! payment" and "advance payment", are the same term. Words that carry no meaning, such as "we"
//! or "have to", are left out.
//!
//! A clause qualifies when it holds more than half the weight of the question's terms, and:
//!
//! - every number and unknown acronym of the question, because an ISO 14001 clause does not answer
//!   a question about ISO 27001;
//! - every particular thing the first part of the question names ([`Role::Subject`]) and every
//!   physical unit ([`Role::Unit`]);
//! - no other kind of a document that both name, including document nouns inside multi-word
//!   concepts ("a lifting certificate" against "a calibration certificate").
//!
//! A term that few clauses hold weighs more than one that many hold. A particular thing weighs twice
//! an ordinary term, and what the asker wants to know about it ("how long") or an everyday word
//! ("explain") weighs half of one. A term that only qualifies the thing asked about ("an emergency
//! plan *for the remote camps*") counts half.
//!
//! The clause that holds the most weight answers. When another clause comes close, neither does: a
//! status read from either would be a guess. The one exception is a tie on the asker's own words,
//! which goes to the first clause and is marked for review.
//!
//! Only a question whose every content word stands in the clause is matched at high confidence. A
//! match that rests on a synonym or a word root is always low, and so marked for review.
//!
//! When rules return `None` and a local embedder is supplied, the fallback ranks only clauses that
//! already pass every hard refusal gate above and accepts a winner solely at low confidence.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::{Arc, LazyLock};

use kotev_app::ports::Embedder;
use kotev_domain::ids::ReqId;
use kotev_domain::state::TenderState;
use kotev_domain::tender::{Confidence, Requirement};

use crate::candidates::DOCUMENT_NOUNS;
use crate::roots::{root, stem};
use crate::text::words;
use crate::vocabulary::{CONCEPTS, EVERYDAY, FRAMING, OPTIONAL, QUALIFIERS, QUANTITY, REJECTED, Role, STOPWORDS};

/// A clause must hold more than this share of the question's weight. At exactly half it is as
/// likely to be about something else.
const MIN_COVERAGE: f64 = 0.5;
/// Two shares closer than this differ only by rounding.
const ROUNDING: f64 = 1e-9;
/// Two clauses whose shares differ by less than this are equally plausible.
const MARGIN: f64 = 0.05;
/// How much a term that only qualifies the thing asked about counts, against one that names it.
const QUALIFYING: f64 = 0.5;
/// How far ahead in the clause the second term of a phrase may sit: right after the first, or one
/// later, so "site plan" finds "site safety plan".
const PHRASE_REACH: usize = 2;
/// How many words without meaning may stand between two words of a vocabulary phrase.
const MAX_GAP: usize = 3;
const SEMANTIC_MIN_SCORE: f64 = 0.62;
const SEMANTIC_MIN_MARGIN: f64 = 0.06;
const SEMANTIC_LOOK_ALIKE_WINDOW: f64 = 0.10;
const MAX_EMBED_TEXTS: usize = 8;
const MAX_EMBED_BYTES: usize = 6_000;
const MAX_CACHED_CLAUSES: usize = 2_048;
const FRENCH_GENITIVE: &[&str] = &["de", "du", "des", "d"];

#[derive(Debug, Clone, Default)]
pub struct ClauseVectorCache {
    dim: Option<usize>,
    entries: BTreeMap<ReqId, (String, Arc<[f32]>)>,
}

impl ClauseVectorCache {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[must_use]
    pub const fn dimension(&self) -> Option<usize> {
        self.dim
    }

    pub fn clear(&mut self) {
        self.dim = None;
        self.entries.clear();
    }

    #[must_use]
    pub fn subset(&self, keep: &BTreeSet<ReqId>) -> Self {
        let entries: BTreeMap<ReqId, (String, Arc<[f32]>)> = self
            .entries
            .iter()
            .filter(|(req_id, _)| keep.contains(*req_id))
            .map(|(req_id, (quote, vec))| (*req_id, (quote.clone(), Arc::clone(vec))))
            .collect();
        let dim = (!entries.is_empty()).then_some(self.dim).flatten();
        Self { dim, entries }
    }

    pub fn merge_from(&mut self, other: &Self) {
        let Some(other_dim) = other.dim else {
            return;
        };
        if let Some(dim) = self.dim
            && dim != other_dim
        {
            return;
        }
        self.dim = Some(other_dim);
        for (req_id, (quote, vec)) in &other.entries {
            if vec.len() != other_dim || !has_nonzero_norm(vec) {
                continue;
            }
            if !self.entries.contains_key(req_id) && self.entries.len() >= MAX_CACHED_CLAUSES {
                continue;
            }
            self.entries.insert(*req_id, (quote.clone(), Arc::clone(vec)));
        }
    }

    fn get(&self, req_id: ReqId, quote: &str) -> Option<Arc<[f32]>> {
        let (cached_quote, vec) = self.entries.get(&req_id)?;
        (cached_quote == quote).then(|| Arc::clone(vec))
    }

    fn insert(&mut self, req_id: ReqId, quote: &str, vec: Arc<[f32]>) {
        if !has_nonzero_norm(&vec) {
            return;
        }
        if let Some(dim) = self.dim
            && vec.len() != dim
        {
            return;
        }
        if !self.entries.contains_key(&req_id) && self.entries.len() >= MAX_CACHED_CLAUSES {
            return;
        }
        self.dim = Some(vec.len());
        self.entries.insert(req_id, (quote.to_owned(), vec));
    }
}

/// Acronyms that name the tender itself.
const FRAMING_ACRONYMS: &[&str] = &["rfp", "itt", "rfq", "itb"];

/// The content words of `text` in reading order, stemmed: what the confidence rule compares.
pub(crate) fn content_words(text: &str) -> Vec<String> {
    words(text).into_iter().filter(|w| !VOCABULARY.stopwords.contains(w.as_str())).map(|w| stem(&w)).collect()
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Term {
    /// An index into [`CONCEPTS`].
    Concept(usize),
    Root(String),
}

impl Term {
    fn role(&self) -> Role {
        match self {
            Self::Concept(at) => CONCEPTS.get(*at).map_or(Role::Topic, |concept| concept.role),
            Self::Root(root) if VOCABULARY.everyday.contains(root) => Role::Detail,
            Self::Root(_) => Role::Topic,
        }
    }
}

/// A vocabulary phrase as word roots.
struct Phrase {
    roots: Vec<String>,
    concept: usize,
}

impl Phrase {
    /// Whether the phrase is `word` itself, not another form of it.
    fn is(&self, word: &Word) -> bool {
        self.roots == [word.lower.as_str()]
    }
}

struct Vocabulary {
    /// Phrases by their first root, longest first.
    by_first: BTreeMap<String, Vec<Phrase>>,
    /// The wider concepts of each concept, by index.
    broader: Vec<Vec<usize>>,
    stopwords: HashSet<&'static str>,
    framing: HashSet<&'static str>,
    qualifiers: HashSet<&'static str>,
    /// As roots.
    everyday: HashSet<String>,
}

fn concept_named(name: &str) -> Option<usize> {
    CONCEPTS.iter().position(|concept| concept.phrases.first() == Some(&name))
}

static VOCABULARY: LazyLock<Vocabulary> = LazyLock::new(|| {
    let mut by_first: BTreeMap<String, Vec<Phrase>> = BTreeMap::new();
    for (concept, entry) in CONCEPTS.iter().enumerate() {
        for phrase in entry.phrases {
            let roots: Vec<String> = words(phrase).iter().map(|word| root(word)).collect();
            if let Some(first) = roots.first() {
                by_first.entry(first.clone()).or_default().push(Phrase { roots, concept });
            }
        }
    }
    for phrases in by_first.values_mut() {
        phrases.sort_by_key(|phrase| std::cmp::Reverse(phrase.roots.len()));
    }
    let broader = CONCEPTS.iter().map(|c| c.broader.iter().filter_map(|name| concept_named(name)).collect()).collect();
    Vocabulary {
        by_first,
        broader,
        stopwords: STOPWORDS.split(' ').collect(),
        framing: FRAMING.split(' ').collect(),
        qualifiers: QUALIFIERS.split(' ').collect(),
        everyday: EVERYDAY.split(' ').map(root).collect(),
    }
});

struct Word {
    lower: String,
    root: String,
    /// Written as an acronym or with a digit.
    exact: bool,
    /// Followed by an apostrophe (such as French `d'`).
    elided: bool,
    /// Punctuation that ends a part of the sentence follows.
    ends_part: bool,
}

impl Word {
    fn is_light(&self) -> bool {
        let lower = self.lower.as_str();
        VOCABULARY.stopwords.contains(lower) || VOCABULARY.framing.contains(lower)
    }

    fn is_number(&self) -> bool {
        self.lower.chars().all(|c| c.is_ascii_digit())
    }

    /// "Keep our offer open" is "keep open". "Have to finish" is not "have finished".
    fn may_part_a_phrase(&self) -> bool {
        self.is_light() && self.lower != "to"
    }
}

fn read_words(text: &str) -> Vec<Word> {
    // "2%" is two words, "2" and "percent". "ISO/IEC 27001" and "ISO 27001" are one standard.
    let text = text.replace('%', " percent ").replace("ISO/IEC", "ISO");
    let mut out: Vec<Word> = Vec::new();
    let mut rest = text.as_str();
    while let Some(start) = rest.find(char::is_alphanumeric) {
        let from = &rest[start..];
        let end = from.find(|c: char| !c.is_alphanumeric()).unwrap_or(from.len());
        let written = &from[..end];
        rest = after_edition(written, &from[end..]);
        let digit = written.chars().any(|c| c.is_ascii_digit());
        let acronym = written.chars().count() >= 2 && written.chars().all(|c| c.is_uppercase() || c.is_ascii_digit());
        let next = rest.chars().nth(1);
        let lower = written.to_lowercase();
        out.push(Word {
            root: root(&lower),
            lower,
            exact: digit || acronym,
            elided: rest.starts_with(['\'', '\u{2019}']),
            // The full stop of "1.5" ends nothing.
            ends_part: rest.starts_with([',', ';', ':', '?', '!', '.']) && next.is_none_or(char::is_whitespace),
        });
    }
    out
}

/// What follows a standard's number, past its year of edition: "ISO 9001:2015" is ISO 9001.
fn after_edition<'t>(number: &str, rest: &'t str) -> &'t str {
    let is_number = |text: &str| text.len() >= 4 && text.chars().all(|c| c.is_ascii_digit());
    match (rest.strip_prefix(':'), rest.get(1..5)) {
        (Some(after), Some(year)) if is_number(number) && is_number(year) => &after[4..],
        _ => rest,
    }
}

/// Words before a number that make it a name, not a quantity: "ISO 9001", "Form 2".
const NUMBERED: &[&str] = &[
    "iso", "iec", "api", "asme", "astm", "bs", "en", "form", "clause", "section", "annex", "appendix", "schedule",
    "part", "volume", "class", "grade", "level", "category", "revision", "rev", "kp",
];

/// Whether the text states a quantity: "150 days", "USD 6 million".
fn states_a_number(text: &[Word]) -> bool {
    let before = std::iter::once("").chain(text.iter().map(|word| word.lower.as_str()));
    before.zip(text).any(|(before, word)| word.is_number() && !NUMBERED.contains(&before))
}

/// Where the phrase ends if it starts at `at`: each word in order, with only words that carry no
/// meaning between them.
fn phrase_end(text: &[Word], at: usize, phrase: &Phrase) -> Option<usize> {
    let mut next = at;
    for (n, wanted) in phrase.roots.iter().enumerate() {
        let reach = if n == 0 { 0 } else { MAX_GAP };
        let ahead = text.get(next..)?.iter().take(reach + 1);
        let found = ahead.enumerate().find(|(_, word)| word.root == *wanted || !word.may_part_a_phrase())?;
        if found.1.root != *wanted || text.get(next..next + found.0)?.iter().any(|word| word.ends_part) {
            return None;
        }
        next += found.0 + 1;
    }
    Some(next)
}

/// A stretch of text that means one thing, or nothing when `term` is `None`.
struct Unit {
    term: Option<Term>,
    from: usize,
    to: usize,
}

/// Reads `text` as terms from left to right, taking the longest phrase at each word.
fn read_units(text: &[Word]) -> Vec<Unit> {
    let mut units = Vec::new();
    let mut at = 0;
    while let Some(word) = text.get(at) {
        let phrases = VOCABULARY.by_first.get(&word.root).map_or(&[][..], Vec::as_slice);
        // "The Contractor" is a party. Alone, it is no form of "contract".
        let mut phrases = phrases.iter().filter(|phrase| {
            phrase.roots.len() > 1
                || !word.is_light()
                || (phrase.is(word) && (!VOCABULARY.stopwords.contains(word.lower.as_str()) || word.exact))
        });
        let found = phrases.find_map(|phrase| Some((phrase.concept, phrase_end(text, at, phrase)?)));
        let (term, to) = match found {
            Some((concept, to)) => (Some(Term::Concept(concept)), to),
            None => ((!word.is_light()).then(|| Term::Root(word.root.clone())), at + 1),
        };
        units.push(Unit { term, from: at, to });
        at = to;
    }
    units
}

/// One term of a question.
struct AskedTerm {
    term: Term,
    /// What it weighs before the clauses say how rare it is.
    weight: f64,
    /// The asker's own words for it, as roots.
    words: Vec<Term>,
}

struct Asked {
    /// Each term once.
    terms: Vec<AskedTerm>,
    required_terms: Vec<Term>,
    /// Numbers, and acronyms the vocabulary does not know, in lowercase.
    exact: Vec<String>,
    sequence: Vec<Option<Term>>,
    content: BTreeSet<String>,
    doc_kinds: BTreeMap<String, BTreeSet<Term>>,
}

fn read_question(question: &str) -> Asked {
    let text = read_words(question);
    let units = read_units(&text);
    let mut asked = Asked {
        terms: Vec::new(),
        required_terms: Vec::new(),
        exact: Vec::new(),
        sequence: Vec::new(),
        content: content_words(question).into_iter().collect(),
        doc_kinds: doc_kinds(&text, &units, false),
    };
    let mut named = false;
    let mut qualifies = false;
    let mut first_part = true;
    for unit in &units {
        let span = text.get(unit.from..unit.to).unwrap_or_default();
        if named && span.first().is_some_and(|word| VOCABULARY.qualifiers.contains(word.lower.as_str())) {
            qualifies = true;
        }
        if let Some(term) = &unit.term {
            let role = term.role();
            let focus = if qualifies { QUALIFYING } else { 1.0 };
            let weight = focus * role.weight();
            match asked.terms.iter_mut().find(|seen| seen.term == *term) {
                Some(seen) => seen.weight = seen.weight.max(weight),
                None => asked.terms.push(AskedTerm {
                    term: term.clone(),
                    weight,
                    words: span.iter().filter(|w| !w.is_light()).map(|w| Term::Root(w.root.clone())).collect(),
                }),
            }
            if (role == Role::Subject && first_part) || role == Role::Unit {
                asked.required_terms.push(term.clone());
            }
            named |= !role.is_detail();
        }
        // "PPE" may be spelt out in the clause. A number may not be missing from it: a clause that
        // asks for some safety management system does not say that ISO 45001 is held.
        let known = matches!(unit.term, Some(Term::Concept(_)));
        let exact = span.iter().filter(|word| if known { word.is_number() } else { word.exact });
        let exact = exact.map(|word| word.lower.clone()).filter(|word| !FRAMING_ACRONYMS.contains(&word.as_str()));
        asked.exact.extend(exact);
        if named && span.last().is_some_and(|word| word.ends_part) {
            first_part = false;
            qualifies = true;
        }
        asked.sequence.push(unit.term.clone());
    }
    asked
}

struct Clause<'s> {
    req: &'s Requirement,
    holds: BTreeSet<Term>,
    literal_roots: BTreeSet<Term>,
    doc_kinds: BTreeMap<String, BTreeSet<Term>>,
    words: Vec<String>,
    content: BTreeSet<String>,
    sequence: Vec<Option<Term>>,
}

fn insert_ocr_joined_terms(text: &[Word], holds: &mut BTreeSet<Term>, literal_roots: &mut BTreeSet<Term>) {
    for pair in text.windows(2) {
        if !pair[0].ends_part
            && !pair[0].is_light()
            && !pair[1].is_light()
            && pair[0].lower.chars().all(char::is_alphabetic)
            && pair[1].lower.chars().all(char::is_alphabetic)
        {
            let joined = format!("{}{}", pair[0].lower, pair[1].lower);
            if joined.chars().count() >= 6 {
                let r = root(&joined);
                literal_roots.insert(Term::Root(r.clone()));
                holds.insert(Term::Root(r.clone()));
                if let Some(phrases) = VOCABULARY.by_first.get(&r) {
                    for phrase in phrases.iter().filter(|p| p.roots.len() == 1 && p.roots[0] == r) {
                        holds.insert(Term::Concept(phrase.concept));
                        if let Some(wider) = VOCABULARY.broader.get(phrase.concept) {
                            holds.extend(wider.iter().map(|at| Term::Concept(*at)));
                        }
                    }
                }
            }
        }
    }
}

fn read_clause(req: &Requirement) -> Clause<'_> {
    let quote = req.quote.as_str();
    let text = read_words(quote);
    let units = read_units(&text);
    let mut compound_kind_words = BTreeSet::new();
    let doc_kinds = doc_kinds(&text, &units, true);
    for unit in &units {
        if let Some(Term::Concept(at)) = unit.term
            && unit.to - unit.from > 1
            && let Some(concept) = CONCEPTS.get(at)
            && !concept.broader.is_empty()
        {
            let stop = if concept.keep_head { unit.to.saturating_sub(1) } else { unit.to };
            compound_kind_words.extend(unit.from..stop);
        }
    }
    let sequence: Vec<Option<Term>> = units.into_iter().map(|unit| unit.term).collect();
    let mut holds: BTreeSet<Term> = sequence.iter().flatten().cloned().collect();
    let wider = holds.iter().filter_map(|term| match term {
        Term::Concept(at) => VOCABULARY.broader.get(*at),
        Term::Root(_) => None,
    });
    let wider: Vec<Term> = wider.flatten().map(|at| Term::Concept(*at)).collect();
    holds.extend(wider);
    let mut literal_roots: BTreeSet<Term> = text.iter().map(|word| Term::Root(word.root.clone())).collect();
    holds.extend(
        text.iter()
            .enumerate()
            .filter(|(idx, _)| !compound_kind_words.contains(idx))
            .map(|(_, word)| Term::Root(word.root.clone())),
    );
    insert_ocr_joined_terms(&text, &mut holds, &mut literal_roots);
    // The requirement's own flags answer "are we thrown out without it?" and "is it optional?".
    let known = [(REJECTED, req.pass_fail), (OPTIONAL, !req.mandatory), (QUANTITY, states_a_number(&text))];
    holds.extend(
        known.iter().filter(|(_, is_so)| *is_so).filter_map(|(name, _)| concept_named(name)).map(Term::Concept),
    );
    Clause {
        req,
        holds,
        literal_roots,
        doc_kinds,
        words: text.into_iter().map(|word| word.lower).collect(),
        content: content_words(quote).into_iter().collect(),
        sequence,
    }
}

fn is_kind_term(term: &Term) -> bool {
    match term {
        Term::Root(word) => !word.chars().any(|c| c.is_ascii_digit()),
        Term::Concept(_) => !term.role().is_detail(),
    }
}

fn doc_kinds(text: &[Word], units: &[Unit], include_compound: bool) -> BTreeMap<String, BTreeSet<Term>> {
    let mut kinds: BTreeMap<String, BTreeSet<Term>> = BTreeMap::new();
    for (at, unit) in units.iter().enumerate() {
        match &unit.term {
            Some(Term::Root(doc)) if DOCUMENT_ROOTS.contains(doc) => {
                let before = units.get(..at).unwrap_or_default().iter().rev().take(3);
                let pre = before.map_while(|u| u.term.as_ref()).take_while(|term| is_kind_term(term));
                kinds.entry(doc.clone()).or_default().extend(pre.cloned());
                let doc_ends_part = text.get(unit.from..unit.to).and_then(<[_]>::last).is_some_and(|w| w.ends_part);
                if !doc_ends_part
                    && let Some(prep) = units.get(at + 1)
                    && prep.term.is_none()
                    && prep.to == prep.from + 1
                    && let Some(prep_word) = text.get(prep.from)
                    && FRENCH_GENITIVE.contains(&prep_word.lower.as_str())
                    && (prep_word.lower != "d" || prep_word.elided)
                    && !prep_word.ends_part
                {
                    let mut entry = BTreeSet::new();
                    for after in units.get(at + 2..).unwrap_or_default().iter().take(3) {
                        let Some(term) = &after.term else {
                            break;
                        };
                        if !is_kind_term(term) {
                            break;
                        }
                        entry.insert(term.clone());
                        if text.get(after.from..after.to).and_then(<[_]>::last).is_some_and(|w| w.ends_part) {
                            break;
                        }
                    }
                    if !entry.is_empty() {
                        kinds.entry(doc.clone()).or_default().extend(entry);
                    }
                }
            }
            Some(Term::Concept(at_c))
                if include_compound
                    && unit.to - unit.from > 1
                    && CONCEPTS.get(*at_c).is_some_and(|concept| !concept.keep_head) =>
            {
                for word in text.get(unit.from..unit.to).unwrap_or_default() {
                    if is_document_noun(&word.lower) {
                        kinds.entry(word.root.clone()).or_default().insert(Term::Concept(*at_c));
                    }
                }
            }
            _ => {}
        }
    }
    kinds
}

/// Whether the question and the clause name different kinds of a document they share: each names
/// a kind the other does not. A clause that names no kind can still answer, and a question that
/// names part of the clause's kind ("a site plan" for a "site safety plan") agrees with it.
fn other_kind(asked: &Asked, clause: &Clause<'_>) -> bool {
    asked.terms.iter().map(|asked| &asked.term).any(|term| {
        let Term::Root(word) = term else {
            return false;
        };
        if !DOCUMENT_ROOTS.contains(word) {
            return false;
        }
        let named = clause.doc_kinds.get(word);
        if !clause.holds.contains(term) && named.is_none() {
            return false;
        }
        let wanted = asked.doc_kinds.get(word);
        let wanted_in_clause = wanted.is_none_or(|set| set.iter().all(|kind| clause.holds.contains(kind)));
        let named_in_wanted = named.is_none_or(|set| set.iter().all(|kind| wanted.is_some_and(|w| w.contains(kind))));
        !wanted_in_clause && !named_in_wanted
    })
}

fn is_document_noun(word: &str) -> bool {
    if DOCUMENT_NOUNS.contains(&word) {
        return true;
    }
    if let Some(base) = word.strip_suffix("ies")
        && word.len() > 4
        && DOCUMENT_NOUNS.contains(&format!("{base}y").as_str())
    {
        return true;
    }
    word.strip_suffix('s')
        .filter(|_| word.len() > 3 && !word.ends_with("ss"))
        .is_some_and(|singular| DOCUMENT_NOUNS.contains(&singular))
}

static DOCUMENT_ROOTS: LazyLock<BTreeSet<String>> =
    LazyLock::new(|| DOCUMENT_NOUNS.iter().map(|noun| root(noun)).collect());

/// How many pairs of neighbouring question terms the clause holds in the same order. A pair with a
/// detail ("how long") does not count: every clause with a period in it would hold one, so it says
/// nothing about which of two clauses is meant.
fn shared_phrases(asked: &[Option<Term>], clause: &[Option<Term>]) -> usize {
    let asked: Vec<&Term> = asked.iter().flatten().collect();
    let clause: Vec<&Term> = clause.iter().flatten().collect();
    asked
        .windows(2)
        .filter(|pair| pair.iter().all(|term| !term.role().is_detail()))
        .filter(|pair| {
            clause.iter().enumerate().any(|(at, term)| {
                *term == pair[0] && clause.iter().skip(at + 1).take(PHRASE_REACH).any(|next| *next == pair[1])
            })
        })
        .count()
}

/// Two clauses that say the same thing about different numbers, such as an ISO 9001 and an ISO
/// 14001 certificate. A question that gives neither number cannot tell them apart.
fn look_alike(a: &Clause<'_>, b: &Clause<'_>) -> bool {
    let wording = |clause: &Clause<'_>| -> BTreeSet<String> {
        clause.content.iter().filter(|word| !word.chars().any(|c| c.is_ascii_digit())).cloned().collect()
    };
    wording(a) == wording(b)
}

fn count(n: usize) -> f64 {
    f64::from(u32::try_from(n).unwrap_or(u32::MAX))
}

fn passes_hard_gates(asked: &Asked, clause: &Clause<'_>) -> bool {
    asked.exact.iter().all(|word| clause.words.contains(word))
        && asked.required_terms.iter().all(|required| clause.holds.contains(required))
        && !other_kind(asked, clause)
}

fn has_nonzero_norm(v: &[f32]) -> bool {
    if v.is_empty() || !v.iter().all(|x| x.is_finite()) {
        return false;
    }
    let norm: f64 = v.iter().map(|&x| f64::from(x) * f64::from(x)).sum();
    norm > 0.0 && norm.is_finite()
}

fn cosine_similarity(a: &[f32], b: &[f32]) -> Option<f64> {
    if a.len() != b.len() || a.is_empty() {
        return None;
    }
    let (mut dot, mut norm_a, mut norm_b) = (0.0_f64, 0.0_f64, 0.0_f64);
    for (&x, &y) in a.iter().zip(b) {
        let (xf, yf) = (f64::from(x), f64::from(y));
        dot += xf * yf;
        norm_a += xf * xf;
        norm_b += yf * yf;
    }
    if norm_a <= 0.0 || norm_b <= 0.0 {
        return None;
    }
    let sim = dot / (norm_a.sqrt() * norm_b.sqrt());
    sim.is_finite().then_some(sim)
}

fn embed_in_batches(embedder: &dyn Embedder, texts: &[&str]) -> Option<Vec<Vec<f32>>> {
    let mut all: Vec<Vec<f32>> = Vec::with_capacity(texts.len());
    let mut expected_dim: Option<usize> = None;
    let mut start = 0;
    while start < texts.len() {
        let mut end = start;
        let mut bytes = 0_usize;
        while end < texts.len() && end - start < MAX_EMBED_TEXTS {
            let len = texts.get(end)?.len();
            if end > start && bytes.saturating_add(len) > MAX_EMBED_BYTES {
                break;
            }
            bytes = bytes.saturating_add(len);
            end += 1;
        }
        let batch = texts.get(start..end)?;
        let vectors = embedder.embed(batch).ok()?;
        if vectors.len() != batch.len() {
            return None;
        }
        for vec in &vectors {
            if vec.is_empty() || !vec.iter().all(|v| v.is_finite()) {
                return None;
            }
            match expected_dim {
                None => expected_dim = Some(vec.len()),
                Some(dim) if vec.len() != dim => return None,
                Some(_) => {}
            }
        }
        all.extend(vectors);
        start = end;
    }
    Some(all)
}

fn semantic_match<'s>(
    state: &'s TenderState,
    question: &str,
    embedder: &dyn Embedder,
    mut cache: Option<&mut ClauseVectorCache>,
) -> Option<(&'s Requirement, Confidence)> {
    let asked = read_question(question);
    if asked.terms.is_empty() {
        return None;
    }
    let clauses: Vec<Clause<'_>> = state
        .requirements
        .values()
        .filter(|req| req.is_live())
        .map(read_clause)
        .filter(|clause| passes_hard_gates(&asked, clause))
        .collect();
    if clauses.is_empty() {
        return None;
    }
    let mut cached_vecs: Vec<Option<Arc<[f32]>>> = vec![None; clauses.len()];
    let mut miss_indices: Vec<usize> = Vec::new();
    for (idx, clause) in clauses.iter().enumerate() {
        let hit = cache.as_deref().and_then(|c| c.get(clause.req.req_id, clause.req.quote.as_str()));
        if hit.is_some() {
            if let Some(slot) = cached_vecs.get_mut(idx) {
                *slot = hit;
            }
        } else {
            miss_indices.push(idx);
        }
    }
    let mut texts: Vec<&str> = Vec::with_capacity(miss_indices.len() + 1);
    texts.push(question);
    for &idx in &miss_indices {
        if let Some(clause) = clauses.get(idx) {
            texts.push(clause.req.quote.as_str());
        }
    }
    let vectors = embed_in_batches(embedder, &texts)?;
    let (question_vec, new_clause_vecs) = vectors.split_first()?;
    if !has_nonzero_norm(question_vec) || new_clause_vecs.len() != miss_indices.len() {
        return None;
    }
    if let Some(c) = cache.as_deref()
        && let Some(cached_dim) = c.dim
        && question_vec.len() != cached_dim
        && miss_indices.len() < clauses.len()
    {
        return None;
    }
    let expected_dim = question_vec.len();
    for vec in new_clause_vecs {
        if vec.len() != expected_dim || !has_nonzero_norm(vec) {
            return None;
        }
    }
    if let Some(c) = cache.as_deref_mut()
        && let Some(cached_dim) = c.dim
        && expected_dim != cached_dim
    {
        c.clear();
    }
    let mut resolved: Vec<Arc<[f32]>> = Vec::with_capacity(clauses.len());
    for (&idx, vec) in miss_indices.iter().zip(new_clause_vecs) {
        let arc_vec: Arc<[f32]> = Arc::from(vec.as_slice());
        if let Some(slot) = cached_vecs.get_mut(idx) {
            *slot = Some(Arc::clone(&arc_vec));
        }
        if let Some(c) = cache.as_deref_mut()
            && let Some(clause) = clauses.get(idx)
        {
            c.insert(clause.req.req_id, clause.req.quote.as_str(), arc_vec);
        }
    }
    for slot in cached_vecs {
        resolved.push(slot?);
    }
    let mut ranked: Vec<(&Clause<'_>, f64)> = clauses
        .iter()
        .zip(&resolved)
        .map(|(clause, vec)| Some((clause, cosine_similarity(question_vec, vec)?)))
        .collect::<Option<Vec<_>>>()?;
    ranked.sort_by(|(a, sim_a), (b, sim_b)| {
        sim_b.total_cmp(sim_a).then(a.req.page.cmp(&b.req.page)).then(a.req.req_id.cmp(&b.req.req_id))
    });
    let (best, best_sim) = *ranked.first()?;
    if best_sim < SEMANTIC_MIN_SCORE {
        return None;
    }
    if let Some((_, runner_up_sim)) = ranked.get(1)
        && best_sim - runner_up_sim < SEMANTIC_MIN_MARGIN
    {
        return None;
    }
    if ranked
        .iter()
        .skip(1)
        .take_while(|(_, sim)| best_sim - sim <= SEMANTIC_LOOK_ALIKE_WINDOW)
        .any(|(rival, _)| look_alike(best, rival))
    {
        return None;
    }
    Some((best.req, Confidence::Low))
}

/// The clause the question is about, if the rules can tell, and how sure they are.
pub(crate) fn best_match<'s>(state: &'s TenderState, question: &str) -> Option<(&'s Requirement, Confidence)> {
    let asked = read_question(question);
    let clauses: Vec<Clause<'_>> = state.requirements.values().filter(|req| req.is_live()).map(read_clause).collect();
    // A term that n clauses hold weighs one over the square root of n: the rarer, the more it tells.
    let weights: Vec<(&AskedTerm, f64)> = asked
        .terms
        .iter()
        .map(|asked| {
            let holders = clauses.iter().filter(|clause| clause.holds.contains(&asked.term)).count();
            (asked, asked.weight / count(holders.max(1)).sqrt())
        })
        .collect();
    let whole: f64 = weights.iter().map(|(_, weight)| weight).sum();
    let mut scored: Vec<(&Clause<'_>, f64, usize)> = clauses
        .iter()
        .filter(|clause| passes_hard_gates(&asked, clause))
        .filter_map(|clause| {
            let held = || weights.iter().filter(|(asked, _)| clause.holds.contains(&asked.term));
            let share = held().map(|(_, weight)| weight).sum::<f64>() / whole;
            let about_it = held().any(|(asked, _)| !asked.term.role().is_detail());
            (about_it && share - MIN_COVERAGE > ROUNDING)
                .then(|| (clause, share, shared_phrases(&asked.sequence, &clause.sequence)))
        })
        .collect();
    let asked_subjects: BTreeSet<&Term> =
        asked.terms.iter().map(|a| &a.term).filter(|t| t.role() == Role::Subject).collect();
    let extra_subjects = |clause: &Clause<'_>| -> usize {
        clause.holds.iter().filter(|t| t.role() == Role::Subject && !asked_subjects.contains(t)).count()
    };
    scored.sort_by(|(a, share_a, phrases_a), (b, share_b, phrases_b)| {
        share_b
            .total_cmp(share_a)
            .then(phrases_b.cmp(phrases_a))
            .then(extra_subjects(a).cmp(&extra_subjects(b)))
            .then(a.req.page.cmp(&b.req.page))
            .then(a.req.req_id.cmp(&b.req.req_id))
    });
    let (best, share, phrases) = *scored.first()?;
    let best_extra = extra_subjects(best);
    let close_rivals: Vec<&Clause<'_>> = scored
        .iter()
        .skip(1)
        .filter(|(_, other, shared)| share - other < MARGIN && *shared >= phrases)
        .map(|(rival, _, _)| *rival)
        .collect();
    let rivals: Vec<&Clause<'_>> = close_rivals
        .iter()
        .copied()
        .filter(|rival| look_alike(best, rival) || extra_subjects(rival) <= best_extra)
        .collect();
    let own_words = |clause: &Clause<'_>| {
        asked
            .terms
            .iter()
            .filter(|a| clause.holds.contains(&a.term))
            .all(|a| a.words.iter().all(|w| clause.literal_roots.contains(w)))
    };
    if (!own_words(best) && (!rivals.is_empty() || close_rivals.iter().any(|rival| own_words(rival))))
        || rivals.iter().any(|rival| look_alike(best, rival) || !own_words(rival))
    {
        return None;
    }
    let certain = close_rivals.is_empty() && asked.content.is_subset(&best.content);
    Some((best.req, if certain { Confidence::High } else { Confidence::Low }))
}

pub(crate) fn best_match_with_embedder_cached<'s>(
    state: &'s TenderState,
    question: &str,
    embedder: Option<&dyn Embedder>,
    cache: Option<&mut ClauseVectorCache>,
) -> Option<(&'s Requirement, Confidence)> {
    best_match(state, question).or_else(|| embedder.and_then(|e| semantic_match(state, question, e, cache)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fr_97_each_vocabulary_phrase_names_one_concept_and_each_wider_concept_exists() {
        let mut seen: BTreeMap<Vec<String>, usize> = BTreeMap::new();
        let mut shared = Vec::new();
        for (at, concept) in CONCEPTS.iter().enumerate() {
            for phrase in concept.phrases {
                assert_eq!(words(phrase).join(" "), *phrase, "not plain lowercase words");
                let roots = words(phrase).iter().map(|word| root(word)).collect();
                if *seen.entry(roots).or_insert(at) != at {
                    shared.push(*phrase);
                }
            }
            for name in concept.broader {
                assert!(concept_named(name).is_some(), "{name} is no concept");
            }
        }
        assert_eq!(shared, Vec::<&str>::new(), "phrases that name two concepts");
        assert!(concept_named(REJECTED).is_some() && concept_named(OPTIONAL).is_some());
    }
}
