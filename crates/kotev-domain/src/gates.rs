//! What the organisation calls mandatory: the components that a bid cannot do without (FR-41).
//!
//! The tender's own words make a requirement a gate when they say that failing it disqualifies the bid. Many
//! tenders do not say so of a tax clearance or a bid bond, and every experienced bidder knows it. The Authority's
//! list closes that hole: a clause that names a listed component is a gate, too.

use serde::{Deserialize, Serialize};

use crate::DomainError;
use crate::names::whole_words;
use crate::tender::NonEmptyText;

/// Other words that may stand between those of a component: "ISO 9001:2015 certificate" names an "ISO 9001
/// certificate", and "bid documents and security" names no "bid security".
const WORDS_BETWEEN: usize = 1;

/// Small words that count neither in a component nor in a clause: "registre du commerce" is the "registre de commerce".
const SMALL_WORDS: &[&str] = &["of", "the", "de", "du", "des", "la", "le", "les"];

/// How "and" and "et" are compared. No clause has to repeat the one of a component. In a clause it stands between two
/// things, so it counts as a word between them.
const AND: &str = "and";

/// The words of one name, as they are compared.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Key {
    words: Vec<String>,
    /// Whether the name holds a mark that ends a phrase, as in "Tax clearance, last three years". Such a name is held
    /// against the whole clause.
    crosses_phrases: bool,
}

/// One component, as the Authority entered it: its name, then other words for the same thing after semicolons, such
/// as "Bid bond; tender security; caution de soumission".
#[derive(Debug, Clone, PartialEq, Eq)]
struct Component {
    name: NonEmptyText,
    other_names: Vec<NonEmptyText>,
    /// One for the name and one for each other name.
    keys: Vec<Key>,
}

/// The components of a bid that are mandatory gates, in the order the Authority entered them. No two of them share a
/// name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<String>", into = "Vec<String>")]
pub struct MandatoryComponents(Vec<Component>);

/// Words from Greek and Latin: "analyses" is the plural of "analysis", and "appendices" that of "appendix".
const OLD_ENDINGS: [(&str, &str); 4] = [("sis", "se"), ("dix", "dice"), ("trix", "trice"), ("ndex", "ndice")];

/// One form for the singular and the plural of an English or a French word: "policies" and "policy", "annexe" and
/// "annexes", "procès-verbaux" and "procès-verbal". It need not be a word itself, because both sides go through it.
fn singular(word: &str) -> String {
    let word = without_plural(word);
    let old = OLD_ENDINGS.iter().find_map(|(one, many)| word.strip_suffix(one).map(|stem| format!("{stem}{many}")));
    old.unwrap_or(word)
}

fn without_plural(word: &str) -> String {
    let word = match word.strip_suffix('s') {
        Some(stem) if stem.chars().count() >= 2 && !stem.ends_with('s') && !word.ends_with("sis") => stem,
        _ => word,
    };
    if let Some(stem) = word.strip_suffix("aux").filter(|stem| stem.len() >= 2) {
        return if stem.ends_with('e') { format!("{stem}au") } else { format!("{stem}al") };
    }
    if let Some(stem) = word.strip_suffix("ie").filter(|stem| stem.len() >= 2) {
        return format!("{stem}y");
    }
    let hisses = |stem: &&str| ["x", "ch", "sh", "ss"].iter().any(|end| stem.ends_with(end));
    word.strip_suffix('e').filter(hisses).unwrap_or(word).to_owned()
}

/// The words of a text as they are compared. "ISO9001" holds the same two as "ISO 9001".
fn compared(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    for word in whole_words(text).into_iter().filter(|word| !SMALL_WORDS.contains(&word.as_str())) {
        if matches!(word.as_str(), "and" | "et") {
            words.push(AND.to_owned());
            continue;
        }
        let mut rest = word.as_str();
        while let Some(first) = rest.chars().next() {
            let end = rest.find(|c: char| c.is_numeric() != first.is_numeric()).unwrap_or(rest.len());
            let (part, after) = rest.split_at(end);
            words.push(singular(part));
            rest = after;
        }
    }
    words
}

/// Whether the full stop after `before` shortens "number", as in "Form No. 5".
fn shortens_number(before: &str, after: &str) -> bool {
    let word = before.rsplit(|c: char| !c.is_alphanumeric()).next().unwrap_or_default();
    word.eq_ignore_ascii_case("no") && after.trim_start().starts_with(|c: char| c.is_ascii_digit())
}

/// The parts of a clause that punctuation keeps apart. "9001:2015", "2.5%" and "No. 5" stay whole.
fn phrases(clause: &str) -> impl Iterator<Item = &str> {
    let mut rest = clause;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let ends_here = |(at, mark): &(usize, char)| {
            matches!(mark, '.' | ',' | ';' | ':' | '!' | '?')
                && !rest[at + 1..].starts_with(|c: char| !c.is_whitespace())
                && !(*mark == '.' && shortens_number(&rest[..*at], &rest[at + 1..]))
        };
        let (phrase, after) = match rest.char_indices().find(ends_here) {
            Some((at, _)) => (&rest[..at], &rest[at + 1..]),
            None => (rest, ""),
        };
        rest = after;
        Some(phrase)
    })
}

/// Whether all words of `key` stand close together in `words`, in any order. A word that the key holds twice has to
/// stand there twice: "Form 1.1" is not "Form 1.2".
fn stand_together(words: &[String], key: &[String]) -> bool {
    let span = key.len() + WORDS_BETWEEN;
    let count = |among: &[String], word: &String| among.iter().filter(|other| *other == word).count();
    (0..words.len()).any(|start| {
        let window = &words[start..words.len().min(start + span)];
        key.iter().filter(|word| *word != AND).all(|word| count(window, word) >= count(key, word))
    })
}

/// Whether this is the mark that stands before an entry of a list: "1.", "(a)", "iv)", "2.3.", "1-" or a bullet.
fn is_list_mark(word: &str) -> bool {
    if matches!(word, "-" | "–" | "—" | "*" | "•" | "·" | "▪" | "o") {
        return true;
    }
    let inner = word.strip_prefix('(').unwrap_or(word);
    let Some(inner) = inner.strip_suffix(['.', ')', '-', '–', ':']) else { return false };
    let is_number = inner.len() <= 6 && inner.chars().all(|c| c.is_ascii_digit() || c == '.');
    let is_letter = inner.len() == 1 && inner.chars().all(|c| c.is_ascii_alphabetic());
    let is_roman = inner.len() <= 4 && inner.chars().all(|c| matches!(c.to_ascii_lowercase(), 'i' | 'v' | 'x'));
    !inner.is_empty() && (is_number || is_letter || is_roman)
}

/// A name with single spaces, without the mark that it had in the list it was copied from.
fn tidied(entered: &str) -> String {
    let words: Vec<&str> = entered.split_whitespace().collect();
    let marks = words.iter().take_while(|word| is_list_mark(word)).count();
    words[marks..].join(" ")
}

impl Key {
    fn new(name: &str) -> Self {
        let crosses_phrases = phrases(name).filter(|phrase| !compared(phrase).is_empty()).count() > 1;
        Self { words: compared(name), crosses_phrases }
    }

    /// One letter or a number alone would make a gate of almost every clause.
    fn says_something(&self) -> bool {
        self.words.iter().any(|word| word != AND && word.chars().filter(|c| c.is_alphabetic()).count() >= 2)
    }

    fn is_in(&self, phrases: &[Vec<String>]) -> bool {
        if self.crosses_phrases {
            return stand_together(&phrases.concat(), &self.words);
        }
        phrases.iter().any(|words| stand_together(words, &self.words))
    }
}

impl Component {
    fn new(entered: &str) -> Result<Self, DomainError> {
        let mut names = entered.split(';').map(tidied).filter(|name| !name.is_empty());
        let unusable = |_| DomainError::UnusableComponent;
        let name = NonEmptyText::new(&names.next().unwrap_or_default()).map_err(unusable)?;
        let mut component = Self { keys: vec![Key::new(name.as_str())], name, other_names: Vec::new() };
        for name in names {
            component.goes_also_by(&NonEmptyText::new(&name).map_err(unusable)?);
        }
        if component.keys.iter().all(Key::says_something) { Ok(component) } else { Err(DomainError::UnusableComponent) }
    }

    fn goes_also_by(&mut self, name: &NonEmptyText) {
        let key = Key::new(name.as_str());
        if !self.keys.contains(&key) {
            self.keys.push(key);
            self.other_names.push(name.clone());
        }
    }

    fn shares_a_name_with(&self, other: &Self) -> bool {
        self.keys.iter().any(|key| other.keys.contains(key))
    }

    fn is_named_in(&self, phrases: &[Vec<String>]) -> bool {
        self.keys.iter().any(|key| key.is_in(phrases))
    }

    fn entered(&self) -> String {
        let names = std::iter::once(&self.name).chain(&self.other_names);
        names.map(NonEmptyText::as_str).collect::<Vec<_>>().join("; ")
    }
}

impl MandatoryComponents {
    pub const MOST: usize = 100;
    pub const MOST_CHARS: usize = 300;

    /// Empty lines do not count. Lines that share a name mean one component, which then goes by all their names.
    pub fn new<'a>(entered: impl IntoIterator<Item = &'a str>) -> Result<Self, DomainError> {
        let mut kept: Vec<Component> = Vec::new();
        for line in entered.into_iter().map(str::trim).filter(|line| !line.is_empty()) {
            let component = Component::new(line)?;
            // One line can show that two earlier ones mean the same, so all that share a name become the first.
            let same: Vec<usize> = (0..kept.len()).filter(|at| kept[*at].shares_a_name_with(&component)).collect();
            let Some((first, others)) = same.split_first() else {
                kept.push(component);
                continue;
            };
            let mut joined: Vec<Component> = others.iter().rev().map(|at| kept.remove(*at)).collect();
            joined.reverse();
            joined.push(component);
            for Component { name, other_names, .. } in joined {
                std::iter::once(&name).chain(&other_names).for_each(|name| kept[*first].goes_also_by(name));
            }
        }
        let fits = |component: &Component| component.entered().chars().count() <= Self::MOST_CHARS;
        if kept.len() > Self::MOST || !kept.iter().all(fits) {
            return Err(DomainError::UnusableComponent);
        }
        Ok(Self(kept))
    }

    pub const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The first component that `clause` names.
    pub fn named_in(&self, clause: &str) -> Option<&NonEmptyText> {
        if self.is_empty() {
            return None;
        }
        let phrases: Vec<Vec<String>> = phrases(clause).map(compared).collect();
        self.0.iter().find(|component| component.is_named_in(&phrases)).map(|component| &component.name)
    }

    /// The components that none of the clauses names.
    pub fn named_in_none<'a>(&self, clauses: impl IntoIterator<Item = &'a str>) -> Vec<&NonEmptyText> {
        let mut left: Vec<&Component> = self.0.iter().collect();
        for clause in clauses {
            if left.is_empty() {
                break;
            }
            let phrases: Vec<Vec<String>> = phrases(clause).map(compared).collect();
            left.retain(|component| !component.is_named_in(&phrases));
        }
        left.into_iter().map(|component| &component.name).collect()
    }
}

impl TryFrom<Vec<String>> for MandatoryComponents {
    type Error = DomainError;

    fn try_from(entered: Vec<String>) -> Result<Self, DomainError> {
        Self::new(entered.iter().map(String::as_str))
    }
}

impl From<MandatoryComponents> for Vec<String> {
    fn from(components: MandatoryComponents) -> Self {
        components.0.iter().map(Component::entered).collect()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

    use super::*;

    fn list(entered: &[&str]) -> MandatoryComponents {
        MandatoryComponents::new(entered.iter().copied()).unwrap()
    }

    #[test]
    fn fr_41_a_clause_names_a_component_however_the_tender_words_it() {
        for (component, clause) in [
            ("Tax clearance certificate", "Tax Clearance Certificates for 2024 to 2026 shall be attached."),
            ("ISO 9001 certificate", "A valid ISO 9001:2015 certificate must be provided."),
            ("ISO 9001 certificate", "The bidder shall hold a certificate to ISO 9001."),
            ("Bid bond; tender security", "The Tender Security shall be 2% of the bid price."),
            ("Bid bond; caution de soumission", "La caution de soumission est jointe à l’offre."),
            ("Attestation fiscale", "Les attestations fiscales des trois dernières années"),
            ("Power of attorney", "A notarised Power of Attorney shall accompany the bid."),
            ("Insurance policy", "Copies of all insurance policies shall be attached."),
            ("Bid securities", "The bid security shall be valid for 120 days."),
            ("CV of key staff", "CVs of the key staff"),
            ("Procès-verbal de visite", "Les procès-verbaux de visite du site"),
            ("Bordereau des prix", "Les bordereaux des prix sont signés."),
            ("Garantie bancaire", "Des garanties bancaires"),
            ("Annexe fiscale", "Les annexes fiscales"),
            ("ISO 9001 certificate", "An ISO9001:2015 certificate"),
            ("ISO9001", "ISO 9001"),
            ("Bid security", "Bid security: 2.5% of the price. It shall be attached."),
            ("Form No. 5", "Form No. 5 shall be signed."),
            ("Form 5", "The bidder signs Form No. 5."),
            ("Tax clearance certificate, last three years", "Tax clearance certificate, last three years"),
            ("Manufacturer’s authorization", "Manufacturers' authorization forms"),
            ("Manufacturers authorization", "The manufacturer's authorization shall be attached."),
            ("Health and safety plan", "A health & safety plan shall be submitted."),
            ("Health & safety plan", "The Health and Safety Plan of the bidder"),
            ("Registre de commerce", "Un extrait du registre du commerce"),
            ("Attestation CNSS", "L’attestation de la CNSS est jointe."),
            ("Risk analysis", "Risk analyses shall be submitted."),
            ("Analyse des risques", "Les analyses des risques"),
            ("Price appendix", "The price appendices of each lot"),
            ("Compliance matrix", "Compliance matrices for each lot"),
            ("Price index", "The price indexes, or the price indices"),
            ("Form 1.1", "The bidder fills in Form 1.1."),
        ] {
            assert!(list(&[component]).named_in(clause).is_some(), "{component} in {clause}");
        }
        for (component, clause) in [
            ("Bid security", "The bid documents and the site security plan"),
            ("Bid security", "The Tenderer shall keep all bid documents and security passes on site."),
            ("Tax clearance certificate", "A certificate of origin and customs clearance; tax is included."),
            ("ISO 9001 certificate", "A valid ISO 14001 certificate"),
            ("Bid security", "The contractor provides site security. Bid documents stay on site."),
            ("Tax clearance", "Customs clearance, tax and duty are included."),
            ("Form 1.1", "The bidder fills in Form 1.2."),
            ("Form 1.1", "The bidder fills in Form 1."),
            ("Bond", "The contractor shall bond the cables."),
        ] {
            let named = list(&[component]).named_in(clause).is_some();
            assert_eq!(named, component == "Bond", "{component} in {clause}: one plain word is found in each use");
        }
        assert_eq!(MandatoryComponents::default().named_in("Bid bond"), None);
    }

    #[test]
    fn fr_41_the_first_component_that_a_clause_names_gives_the_reason() {
        let components = list(&["Bid bond; tender security", "Tax clearance"]);
        let reason = components.named_in("Tax clearance and tender security are attached").unwrap();
        assert_eq!(reason.as_str(), "Bid bond");
    }

    #[test]
    fn fr_41_a_list_keeps_each_component_once_under_every_name_it_was_given() {
        for (entered, kept) in [
            (
                &["; Bid  bond ; Tender security", "", "BID BONDS", "Tax clearance"][..],
                &["Bid bond; Tender security", "Tax clearance"][..],
            ),
            (&["Bid bond", "Bid bond; caution de soumission"], &["Bid bond; caution de soumission"]),
            (
                &["1. Bid bond", "(b) Tax form; ii) tax return", "• Form No. 5", "2.3. A. Site visit, signed", "5- CV"],
                &["Bid bond", "Tax form; tax return", "Form No. 5", "Site visit, signed", "CV"],
            ),
            (
                &["Bid bond; tender security", "Tender securities; EMD deposit"],
                &["Bid bond; tender security; EMD deposit"],
            ),
            (
                &["Bid bond", "Tax form", "Tender security", "Tender security; bid bond"],
                &["Bid bond; Tender security", "Tax form"],
            ),
        ] {
            let components = list(entered);
            let saved = Vec::from(components.clone());
            assert_eq!(saved, kept);
            assert_eq!(MandatoryComponents::try_from(saved).unwrap(), components, "what was saved reads back the same");
        }
        assert!(list(&["Bid bond", "Bid bond; caution de soumission"]).named_in("La caution de soumission").is_some());
    }

    #[test]
    fn fr_41_the_list_says_which_components_no_clause_names() {
        let components = list(&["Bid bond; tender security", "Tax clearance", "Power of attorney"]);
        let clauses = ["A tender security is attached.", "The power of the pump; the attorney"];
        let left: Vec<&str> = components.named_in_none(clauses).into_iter().map(NonEmptyText::as_str).collect();
        assert_eq!(left, ["Tax clearance", "Power of attorney"]);
    }

    #[test]
    fn fr_41_is_empty_shortens_number_and_list_marks_check_all_conditions() {
        assert!(MandatoryComponents::default().is_empty());
        assert!(!list(&["Bid bond"]).is_empty());

        assert!(shortens_number("Form No", " 5"));
        assert!(!shortens_number("Form No", " alpha"));
        assert!(!shortens_number("Form Yes", " 5"));
        assert!(list(&["No alpha"]).named_in("Form No. alpha").is_none());
        assert!(list(&["Yes 5"]).named_in("Form Yes. 5").is_none());

        for mark in ["1.", "(a)", "iv)", "2.3.", "•"] {
            assert!(is_list_mark(mark), "{mark}");
        }
        for not_mark in [".", "1234567.", "1a.", "ab.", "!.", "iiiii.", "ivz."] {
            assert!(!is_list_mark(not_mark), "{not_mark}");
        }
    }

    #[test]
    fn fr_41_a_component_found_in_almost_every_clause_is_refused() {
        for entry in ["a", "9001", "1.", "et 5", ";", "Bid bond; 5", &"long ".repeat(80)] {
            assert_eq!(MandatoryComponents::new([entry]), Err(DomainError::UnusableComponent), "{entry}");
        }
        let many: Vec<String> = (0..=MandatoryComponents::MOST).map(|i| format!("Annex {i} form")).collect();
        assert_eq!(MandatoryComponents::try_from(many), Err(DomainError::UnusableComponent));
    }
}
