//! How the names of organisations are compared, and the names that the own organisation goes by (FR-106).
//!
//! One rule serves two checks: whether a document names this organisation, and whether a suggestion
//! names another client (FR-34). Case, accents, spacing, hyphens, the words "and", "et", "of" and "the", and a
//! trailing legal suffix ("Ltd", "S.A.R.L.") do not count.

use icu_normalizer::DecomposingNormalizerBorrowed;
use serde::{Deserialize, Serialize};

use crate::DomainError;

/// Words left out when names are compared.
const IGNORED: &[&str] = &["and", "et", "of", "the"];

/// What a French word leaves before an apostrophe.
const ELIDED: &[&str] = &["c", "d", "j", "l", "m", "n", "qu", "s", "t"];

/// Legal suffixes left out at the end of a name, so "Kestrel Marine Ltd" also matches "Kestrel
/// Marine Limited" and "Kestrel Marine". One that names also end in by chance, such as the Swedish "AB", is not
/// among them: "Groupe AB" would match every "groupe".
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
    "sdn",
    "nig",
    "eurl",
    "sasu",
    "snc",
    "cie",
];

/// Lowercase without accents, so "Société", "SOCIÉTÉ" and "Socie\u{301}te\u{301}" compare equal. A letter that
/// stands for two, such as "œ" or the ligature "ﬁ", becomes those two.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        // Nearly every letter of a file is plain, and a whole file is read to find out whose it is.
        if c.is_ascii() {
            out.push(c.to_ascii_lowercase());
            continue;
        }
        // Taken apart, these would add "TM" and "SM" to the word before them.
        if matches!(c, '™' | '℠') {
            out.push(' ');
            continue;
        }
        let parts = DecomposingNormalizerBorrowed::new_nfkd().normalize_iter(std::iter::once(c));
        for part in parts.flat_map(char::to_lowercase) {
            match part {
                '\u{300}'..='\u{36f}' => {}
                // Letters that Unicode does not take apart.
                'ø' => out.push('o'),
                'đ' | 'ð' => out.push('d'),
                'ħ' => out.push('h'),
                'ı' => out.push('i'),
                'ł' => out.push('l'),
                'ŧ' => out.push('t'),
                'æ' => out.push_str("ae"),
                'œ' => out.push_str("oe"),
                'ß' => out.push_str("ss"),
                '\u{2018}' | '\u{2019}' | '\u{2bc}' => out.push('\''),
                other => out.push(other),
            }
        }
    }
    out
}

#[derive(Debug, Clone, Copy)]
struct Word<'a> {
    text: &'a str,
    /// Whether it is the "d" of "d'avis".
    is_elided: bool,
    /// Whether it is the "s" of "the bidder's".
    is_possessive: bool,
}

/// Splits at anything but a letter or digit.
fn split_all(folded: &str) -> impl Iterator<Item = Word<'_>> {
    let mut rest = folded;
    std::iter::from_fn(move || {
        let start = rest.find(char::is_alphanumeric)?;
        let (gap, word) = rest.split_at(start);
        let (text, after) = word.split_at(word.find(|c: char| !c.is_alphanumeric()).unwrap_or(word.len()));
        rest = after;
        let before_a_word = after.strip_prefix('\'').is_some_and(|next| next.starts_with(char::is_alphanumeric));
        let is_elided = before_a_word && ELIDED.contains(&text);
        Some(Word { text, is_elided, is_possessive: gap == "'" && text == "s" })
    })
}

/// The same, without the ignored words.
fn split_folded(folded: &str) -> impl Iterator<Item = Word<'_>> {
    split_all(folded).filter(|word| !IGNORED.contains(&word.text))
}

/// The folded words of `text` without the single letters that an apostrophe ties to one: the "l" of "l'offre" and the
/// "s" of "the bidder's".
pub(crate) fn whole_words(text: &str) -> Vec<String> {
    let folded = fold(text);
    let whole = split_all(&folded).filter(|word| !word.is_elided && !word.is_possessive);
    whole.map(|word| word.text.to_owned()).collect()
}

/// The words of `text` as names are compared: folded, split at anything but a letter or digit,
/// without "and", "et", "of" and "the".
pub fn name_words(text: &str) -> Vec<String> {
    split_folded(&fold(text)).map(|word| word.text.to_owned()).collect()
}

/// The words a name is matched on: [`name_words`] without trailing legal suffixes. A name made of
/// nothing else keeps them.
pub fn name_key(name: &str) -> Vec<String> {
    let mut key: Vec<String> = split_folded(&join_initials(&fold(name))).map(|word| word.text.to_owned()).collect();
    while key.len() > 1 && key.last().is_some_and(|word| is_legal_suffix(word)) {
        key.pop();
    }
    key
}

fn is_legal_suffix(word: &str) -> bool {
    LEGAL_SUFFIXES.contains(&word)
}

/// Makes one word of letters with dots between them, so "S.A.R.L." is a suffix, and "S.O.C.O." is a name and not
/// "S.O." with the suffix "Co".
fn join_initials(folded: &str) -> String {
    let mut out = String::with_capacity(folded.len());
    let mut letters = 0;
    let mut chars = folded.chars().peekable();
    while let Some(c) = chars.next() {
        let joins = c == '.' && letters == 1 && chars.peek().is_some_and(|next| next.is_alphanumeric());
        letters = if c.is_alphanumeric() { letters + 1 } else { 0 };
        if !joins {
            out.push(c);
        }
    }
    out
}

/// Whether two names stand for the same organisation, by the rule that [`mentions`] matches names on.
pub fn same_name(a: &str, b: &str) -> bool {
    name_key(a).concat() == name_key(b).concat()
}

/// Small words that an abbreviation can leave out: "DGI" is the "Direction générale des impôts".
const PARTICLES: &[&str] = &["a", "au", "aux", "de", "des", "du", "en", "for", "in", "la", "le", "les", "on", "pour"];

/// Whether somebody who writes `name` can mean `whole`: it is the same name, a part of it, or one of the two is short for
/// the other. "NEA", "Energy Authority" and "National Energy Authority (NEA)" can all stand for the "National Energy
/// Authority". A longer name is another one: "Shell Petroleum" is not "Shell".
pub fn can_mean(name: &str, whole: &str) -> bool {
    let [name, whole] = [name, whole].map(|name| join_initials(&fold(name)));
    let (name, whole) = (spelled_out(&name), spelled_out(&whole));
    let is_short = |letters: &str, name: &str| matches!(name_key(letters).as_slice(), [letters] if is_short_for(letters, &split_all(name).collect::<Vec<_>>()));
    mentions(&name_words(whole), &name_key(name)) || is_short(name, whole) || is_short(whole, name)
}

/// `folded` without its short form at the end or the beginning: "National Energy Authority (NEA)".
fn spelled_out(folded: &str) -> &str {
    let words: Vec<Word<'_>> = split_all(folded).collect();
    match words.as_slice() {
        [name @ .., short] if is_short_for(short.text, name) => {
            folded.rsplit_once(short.text).map_or(folded, |(name, _)| name)
        }
        [short, name @ ..] if is_short_for(short.text, name) => {
            folded.split_once(short.text).map_or(folded, |(_, name)| name)
        }
        _ => folded,
    }
}

/// Nobody shortens more than sixteen words, and [`are_initials`] tries each small word both ways.
fn is_short_for(letters: &str, words: &[Word<'_>]) -> bool {
    letters.chars().count() > 1 && words.len() <= 16 && are_initials(letters, words)
}

fn are_initials(letters: &str, words: &[Word<'_>]) -> bool {
    let Some((word, rest)) = words.split_first() else { return letters.is_empty() };
    let takes_one = word.text.chars().next().and_then(|first| letters.strip_prefix(first));
    let can_be_left_out = word.is_elided
        || word.is_possessive
        || [IGNORED, PARTICLES, LEGAL_SUFFIXES].iter().any(|small| small.contains(&word.text));
    takes_one.is_some_and(|left| are_initials(left, rest)) || can_be_left_out && are_initials(letters, rest)
}

/// Whether `key` appears in `words` as whole consecutive words, however the words are spaced or
/// joined: "petro nova" and "petronova" both hold the key "petronova", and the key "petro nova"
/// is held by both. "acme" does not hold "acme oil", and "acmeco" does not hold "acme".
pub fn mentions(words: &[String], key: &[String]) -> bool {
    let words: Vec<Word<'_>> = words.iter().map(|text| Word { text, is_elided: false, is_possessive: false }).collect();
    found_in(&words, &key.concat()).next().is_some()
}

/// Each run of whole `words` that makes up `joined_key`.
fn found_in<'a>(words: &'a [Word<'a>], joined_key: &'a str) -> impl Iterator<Item = &'a [Word<'a>]> {
    (0..words.len()).filter_map(move |start| {
        let mut left = joined_key;
        for (end, word) in words.iter().enumerate().skip(start) {
            left = left.strip_prefix(word.text)?;
            if left.is_empty() {
                return words.get(start..=end);
            }
        }
        None
    })
}

/// A name as a text is searched for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    /// The [`name_key`] as one word.
    joined: String,
    has_apostrophe: bool,
}

impl Key {
    pub fn of(name: &str) -> Self {
        Self { joined: name_key(name).concat(), has_apostrophe: fold(name).contains('\'') }
    }

    /// Whether these words, which make up the name, stand for it. "d'avis" makes up "Davis" and is not that name, and
    /// "d'une construction" is not "Dune Construction". So an elision at the beginning counts only for a name that is
    /// written with an apostrophe itself.
    const fn is_meant_by(&self, words: &[Word<'_>]) -> bool {
        self.has_apostrophe || !matches!(words, [Word { is_elided: true, .. }, ..])
    }
}

/// The text with a space for each apostrophe before a name, which begins with a capital: "N'Djamena". In a line of
/// capitals nothing tells a name from any other word. `also_in_capitals` says whether each of them counts as one there.
fn names_set_apart(text: &str, also_in_capitals: bool) -> String {
    let set_apart = |(at, c): (usize, char)| {
        let mut behind = text[at + c.len_utf8()..].chars();
        let is_name = behind.next().is_some_and(char::is_uppercase)
            && (also_in_capitals || behind.next().is_some_and(char::is_lowercase));
        if is_name && matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{2bc}') { ' ' } else { c }
    };
    text.char_indices().map(set_apart).collect()
}

/// Those of `names` that `text` holds. A missed name shows one client's business to another, so an elision before a
/// capital counts as part of a name: "L'Oréal" is the client "Loreal", and "d'avis" is nobody.
pub fn names_in<'a, T>(text: &str, names: &'a [(T, Key)]) -> Vec<&'a T> {
    let folded = fold(&names_set_apart(text, true));
    let words: Vec<Word<'_>> = split_folded(&folded).collect();
    let is_named = |key: &Key| found_in(&words, &key.joined).any(|run| key.is_meant_by(run));
    names.iter().filter(|(_, key)| is_named(key)).map(|(name, _)| name).collect()
}

/// The names that the own organisation goes by, as the Authority entered them: its full name, its short
/// form, and those of its subsidiaries.
pub type OrganisationNames = NameList<20>;

/// The names of other clients, as the Authority entered them. A text that holds one says something about somebody else.
pub type ClientNames = NameList<100>;

/// Up to `MOST` names, each kept once.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<String>", into = "Vec<String>")]
pub struct NameList<const MOST: usize> {
    names: Vec<String>,
    keys: Vec<Key>,
}

impl<const MOST: usize> NameList<MOST> {
    pub const MOST: usize = MOST;
    pub const MOST_CHARS: usize = 120;

    /// Keeps each name once. A name that says nothing about one organisation is refused: one letter, a
    /// number, or a legal suffix alone would be found in almost every document.
    pub fn new<'a>(entered: impl IntoIterator<Item = &'a str>) -> Result<Self, DomainError> {
        let mut kept = Self::default();
        for name in entered.into_iter().map(str::trim).filter(|name| !name.is_empty()) {
            let key = name_key(name);
            let letters = key.iter().flat_map(|word| word.chars()).filter(|c| c.is_alphabetic()).count();
            let only_a_suffix = key.iter().all(|word| is_legal_suffix(word));
            if letters < 2 || only_a_suffix || name.chars().count() > Self::MOST_CHARS {
                return Err(DomainError::UnusableName);
            }
            let key = Key::of(name);
            if !kept.keys.contains(&key) {
                kept.names.push(name.split_whitespace().collect::<Vec<_>>().join(" "));
                kept.keys.push(key);
            }
        }
        if kept.names.len() > Self::MOST { Err(DomainError::UnusableName) } else { Ok(kept) }
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    pub fn as_slice(&self) -> &[String] {
        &self.names
    }

    /// Whether `text` holds one of the names. "EN CAS D'AVIS CONTRAIRE" does not make a document one of "Davis".
    pub fn named_in(&self, text: &str) -> bool {
        let folded = fold(&names_set_apart(text, false));
        let words: Vec<Word<'_>> = split_folded(&folded).collect();
        self.keys.iter().any(|key| found_in(&words, &key.joined).any(|run| key.is_meant_by(run)))
    }
}

impl<const MOST: usize> TryFrom<Vec<String>> for NameList<MOST> {
    type Error = DomainError;

    fn try_from(names: Vec<String>) -> Result<Self, DomainError> {
        Self::new(names.iter().map(String::as_str))
    }
}

impl<const MOST: usize> From<NameList<MOST>> for Vec<String> {
    fn from(names: NameList<MOST>) -> Self {
        names.names
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

    use super::*;

    #[test]
    fn fr_34_a_part_of_a_name_and_its_first_letters_can_mean_the_whole() {
        for (name, whole) in [
            ("National Energy Authority Ltd", "The National Energy Authority"),
            ("NEA", "National Energy Authority"),
            ("N.E.A.", "National Energy Authority"),
            ("NEA", "National Energy Authority (NEA)"),
            ("National Energy Authority", "National Energy Authority (NEA)"),
            ("MOH", "Ministry of Health"),
            ("DGI", "Direction générale des impôts"),
            ("DD", "Direction des domaines"),
            ("BCEAO", "Banque Centrale des États de l'Afrique de l'Ouest"),
            ("LR", "Lloyd's Register"),
            ("NNPC", "Nigerian National Petroleum Corporation"),
            ("NNP", "Nigerian National Petroleum Corporation"),
            ("National Energy Authority", "NEA"),
            ("The National Energy Authority Ltd", "N.E.A."),
            ("National Energy Authority (NEA)", "National Energy Authority"),
            ("NEA - National Energy Authority", "National Energy Authority"),
            ("National Energy Authority (NEA)", "NEA"),
        ] {
            assert!(can_mean(name, whole), "{name} for {whole}");
        }
        for (name, whole) in [
            ("Okpai Power", "National Energy Authority"),
            ("NE", "National Energy Authority"),
            ("S", "Shell"),
            ("NEAT", "National Energy Authority"),
            ("National Energy Authority of Ghana", "National Energy Authority"),
            ("Shell Petroleum", "Shell"),
            ("Shell Petroleum (SP)", "Shell"),
            ("Energy", ""),
            ("", "National Energy Authority"),
        ] {
            assert!(!can_mean(name, whole), "{name} for {whole}");
        }
    }

    #[test]
    fn fr_106_two_spellings_of_a_name_are_the_same_name_and_a_longer_name_is_another() {
        for (a, b) in [("Kestrel Marine", "KESTREL-MARINE Ltd"), ("Petro Nova", "Pétronova SA"), ("Ltd", "LTD")] {
            assert!(same_name(a, b), "{a} and {b}");
        }
        for (a, b) in [("Kestrel", "Kestrel Marine"), ("Kestrel Marine", "Okpai Power"), ("Ltd", "SA")] {
            assert!(!same_name(a, b), "{a} and {b}");
        }
    }

    #[test]
    fn accents_ligatures_and_letters_that_stand_for_two_compare_equal() {
        assert_eq!(fold("Société GÉNÉRALE Łódź İzmir"), "societe generale lodz izmir");
        assert_eq!(fold("Socie\u{301}te\u{301}"), "societe");
        assert_eq!(fold("Ọlá Știință Đặng Møller Þór ħ ŧ ı"), "ola stiinta dang moller þor h t i");
        assert_eq!(fold("Cœur Æther Straße Pa\u{fb01}c d\u{2019}Avis"), "coeur aether strasse pafic d'avis");
        let from = "àáâãäåçèéêëìíîïñòóôõöùúûüýÿāăąćĉċčďēĕėęěĝğġģĥĩīĭįĵķĺļľńņňōŏőŕŗřśŝşšţťũūŭůűųŵŷźżž";
        let to = "aaaaaaceeeeiiiinooooouuuuyyaaaccccdeeeeegggghiiiijklllnnnooorrrssssttuuuuuuwyzzz";
        assert_eq!(fold(from), to);
        assert_eq!(fold("\u{1d40a}estrel\u{2122}"), "kestrel ", "a letter in a mathematical alphabet is that letter");
    }

    #[test]
    fn fr_106_an_ordinary_way_to_write_a_name_is_found() {
        for (name, text) in [
            ("Kestrel Marine S.A.R.L.", "Attestation délivrée à Kestrel Marine"),
            ("Kestrel Marine P.L.C.", "Kestrel Marine"),
            ("Kestrel Marine Sdn. Bhd.", "KESTREL MARINE"),
            ("Kestrel Marine EURL", "Kestrel Marine"),
            ("Dupont & Martin", "Dupont et Martin"),
            ("Ọlá Energy", "OLA ENERGY"),
            ("Ọlá Energy", "O\u{323}la\u{301} Energy"),
            ("Transports Cœur Vert", "TRANSPORTS COEUR VERT"),
            ("Pacific Lines", "Paci\u{fb01}c Lines"),
            ("Eiffage", "selon le plan d\u{2019}Eiffage"),
            ("L'Oréal", "la société L\u{2019}OREAL"),
            ("L'Oréal", "LOREAL SA"),
            ("N'Djamena Logistique", "NDJAMENA LOGISTIQUE"),
            ("Ndjamena Logistique", "la société N\u{2019}Djamena Logistique"),
            ("Côte d'Ivoire Logistique", "COTE D IVOIRE LOGISTIQUE"),
            ("Kestrel Marine", "Kestrel\u{2122} Marine Ltd"),
            ("Kestrel Marine", "KESTREL MARINE\u{2120}, Warri"),
            ("Groupe AB", "le Groupe A.B. et ses filiales"),
            ("S.O.N.A.B.", "Sonab, Niamey"),
        ] {
            assert!(OrganisationNames::new([name]).unwrap().named_in(text), "{name} in {text}");
        }
        for (name, text) in [
            ("Davis SARL", "en cas d'avis contraire"),
            ("Davis SARL", "EN CAS D'AVIS CONTRAIRE"),
            ("Dune Construction", "le justificatif d'une construction"),
            ("Dune SARL", "le soumissionnaire dispose d\u{2019}une certification"),
            ("Groupe AB", "le groupe Saipem"),
            ("Cabinet A&B", "le cabinet Saipem"),
            ("Cabinet S&A", "le cabinet Saipem"),
            ("S.O.C.O.", "Saipem, so far"),
            ("S.O.N.A.B.", "Saipem et son personnel"),
        ] {
            assert!(!OrganisationNames::new([name]).unwrap().named_in(text), "{name} in {text}");
        }
    }

    #[test]
    fn fr_34_a_client_is_found_behind_an_elision_when_the_text_writes_a_name() {
        let clients = ["Loreal", "Davis SARL", "Okpai Power", "Dune Construction"].map(|name| (name, Key::of(name)));
        for (text, named) in [
            ("Permis de travail de L\u{2019}Oréal", vec![&"Loreal"]),
            ("Références de D'Avis et d'Okpai Power", vec![&"Davis SARL", &"Okpai Power"]),
            ("Sauf erreur d\u{2019}avis, tout est en ordre.", vec![]),
            ("Le justificatif d'une construction", vec![]),
            ("Le chantier d'Une Construction", vec![&"Dune Construction"]),
            ("Le chantier de Dune Construction", vec![&"Dune Construction"]),
        ] {
            assert_eq!(names_in(text, &clients), named, "{text}");
        }
    }

    #[test]
    fn fr_106_a_text_names_the_organisation_however_the_name_is_written() {
        let names = OrganisationNames::new(["Delta Pipeline Services Ltd", "DPS"]).unwrap();
        for text in [
            "Certificate issued to DELTA PIPELINE SERVICES LIMITED, Warri",
            "delta pipe-line services (Nig) Ltd",
            "Prepared by D.P.S. for the Bonny terminal",
        ] {
            assert!(names.named_in(text), "{text}");
        }
        for text in ["Delta Marine Services Ltd", "Pipeline services for the delta", "The DPSX valve", "Saipem", ""] {
            assert!(!names.named_in(text), "{text}");
        }
        assert!(!OrganisationNames::default().named_in("Delta Pipeline Services"));
    }

    #[test]
    fn fr_106_a_name_found_in_almost_every_document_is_refused() {
        for name in ["Ltd", "S.A.", "Company Limited", "Co. S.A.", "A", "2027", "The", "-", &"long ".repeat(40)] {
            assert_eq!(OrganisationNames::new([name]), Err(DomainError::UnusableName), "{name}");
        }
        let many: Vec<String> = (0..=OrganisationNames::MOST).map(|i| format!("Kestrel Marine {i}")).collect();
        assert_eq!(OrganisationNames::try_from(many), Err(DomainError::UnusableName));
    }

    #[test]
    fn fr_106_a_name_is_kept_once_and_as_it_was_entered() {
        let names = OrganisationNames::new(["  Société  Kestrel SARL ", "", "SOCIETE KESTREL", "BP"]).unwrap();
        assert_eq!(names.as_slice(), ["Société Kestrel SARL", "BP"]);
        assert!(!names.is_empty());
        assert!(OrganisationNames::new(["", "  "]).unwrap().is_empty());
        let saved = serde_json::to_string(&names).unwrap();
        assert_eq!(serde_json::from_str::<OrganisationNames>(&saved).unwrap(), names);
        assert!(serde_json::from_str::<OrganisationNames>(r#"["Ltd"]"#).is_err());
    }
}
