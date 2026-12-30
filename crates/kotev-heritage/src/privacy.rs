//! Privacy and confidentiality flags (FR-16) and ownership (FR-106), by rules over a document's
//! text and type. A flag keeps the document out of reuse until the user allows it (ADR-0092).
//!
//! What the rules catch, and what they miss:
//! - Identity documents: the phrases in [`IDENTITY`], in British and American spelling, and a
//!   passport machine-readable line (`P<` with `<<`). They miss a scan with no OCR text, an ID
//!   number with no label, a misspelt label ("licsence"), and labels in other languages.
//! - Directors' personal details: a director or shareholder word together with a personal-detail
//!   phrase from [`PERSONAL_DETAILS`] (including "DOB" and "D.O.B."), anywhere in the same passage,
//!   its headings, and the last line of the passage before, unless that ends a sentence and a
//!   paragraph.
//!   They miss details given without those labels, and they also flag a director's CV, which is
//!   intended.
//! - Confidential or NDA material: the phrases in [`CONFIDENTIAL`], such as "nondisclosure" in
//!   one word or two and "private and confidential" or "private & confidential". Words match
//!   without regard to case or punctuation. A bare "confidential" footer is not enough, because
//!   most bid documents carry one. They miss an NDA referred to only by its title or a
//!   confidentiality term without those words.
//! - Past-client material: every contract and winning bid, since both name a client, and any line
//!   with a copyright or reproduction notice that does not name the organisation, once it has a
//!   name. They miss a client document with no notice that is filed under another type, and they flag
//!   a notice of the organisation's own when the end of a passage cuts its name in two.

use std::collections::BTreeSet;

use kotev_domain::names::OrganisationNames;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::ranking::{DocType, Ownership};
use crate::text::{has_any, has_phrase, words};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrivacyFlag {
    IdentityDocument,
    DirectorPersonalDetails,
    /// Confidential or NDA material.
    Confidential,
    /// Material from a past client, which may carry copyright or confidentiality limits.
    PastClientMaterial,
}

pub const IDENTITY: &[&str] = &[
    "passport number",
    "passport no",
    "national identification number",
    "national identity number",
    "national id",
    "nin",
    "identity card",
    "id card",
    "driver s licence",
    "driver s license",
    "drivers licence",
    "drivers license",
    "driver licence",
    "driver license",
    "driving licence",
    "driving license",
    "voter s card",
    "bank verification number",
    "bvn",
    "social security number",
];

pub const DIRECTORS: &[&str] = &["director", "directors", "shareholder", "shareholders"];

pub const PERSONAL_DETAILS: &[&str] = &[
    "date of birth",
    "d o b",
    "dob",
    "place of birth",
    "home address",
    "residential address",
    "personal address",
    "next of kin",
    "marital status",
    "personal phone",
    "mobile number",
    "nationality",
];

pub const CONFIDENTIAL: &[&str] = &[
    "non disclosure agreement",
    "non disclosure",
    "nondisclosure",
    "confidentiality agreement",
    "nda",
    "strictly confidential",
    "private and confidential",
    "private confidential",
    "confidential and proprietary",
    "confidentiality undertaking",
    "in strict confidence",
    "commercial in confidence",
    "proprietary and confidential",
    "confidential information",
    "not for distribution",
];

const COPYRIGHT: &[&str] = &[
    "copyright",
    "all rights reserved",
    "not be reproduced",
    "is the property of",
    "are the property of",
    "remain the property of",
    "remains the property of",
    "is property of",
    "are property of",
    "remain property of",
    "remains property of",
    "sole property of",
    "exclusive property of",
    "intellectual property of",
];

const OF_NOBODY: &[&str] = &["third party", "third parties", "others"];
/// "Property of third-party licensors" says that somebody has the rights.
const RIGHTS_HOLDERS: &[&str] = &[
    "licensor",
    "licensors",
    "supplier",
    "suppliers",
    "vendor",
    "vendors",
    "publisher",
    "publishers",
    "author",
    "authors",
    "rights",
];

/// Whether the words say that somebody has the rights to the document, or whose property it is. Without a verb, "damage
/// to the property of" somebody and the "property of third parties" are what an insurer pays for.
fn has_notice(words: &[String]) -> bool {
    let is_owned = |at: usize| {
        let said_of = words[..at].iter().rev().find(|word| !["the", "any", "other"].contains(&word.as_str()));
        let owner = |most: usize| &words[at + 2..words.len().min(at + 2 + most)];
        let is_nobody = has_any(owner(2), OF_NOBODY) && !has_any(owner(3), RIGHTS_HOLDERS);
        said_of.is_none_or(|word| word != "to") && !is_nobody
    };
    has_any(words, COPYRIGHT)
        || words.windows(2).enumerate().any(|(at, two)| two[0] == "property" && two[1] == "of" && is_owned(at))
}

const CLIENT_DOC_TYPES: &[DocType] = &[DocType::WinningBid, DocType::Contract];

/// The machine-readable line can stand anywhere in a passage, because a passage joins the lines of a paragraph. Whatever
/// read the scan can have put spaces between its 44 characters.
fn has_passport_line(text: &str) -> bool {
    let mut words = text.split_whitespace();
    while let Some(word) = words.next() {
        let line = word.chars().chain(words.clone().flat_map(str::chars)).take(44);
        if word.starts_with("P<") && line.collect::<String>().contains("<<") {
            return true;
        }
    }
    false
}

/// The words of a notice after which its owner is named.
const BEFORE_THE_OWNER: &[&str] = &["rights reserved by", "copyright", "property of", "not be reproduced"];

/// Between such a phrase and the owner: "by the", "(c) 2024", "in any form without the prior written consent of".
const BETWEEN: &[&str] = &[
    "by",
    "the",
    "c",
    "copyright",
    "in",
    "any",
    "form",
    "whole",
    "or",
    "part",
    "without",
    "prior",
    "express",
    "written",
    "consent",
    "permission",
    "approval",
    "of",
    "from",
];

fn is_between(word: &str) -> bool {
    BETWEEN.contains(&word) || word.chars().all(|c| c.is_ascii_digit())
}

/// Whether a sentence is over at the end of `text`, also when a quote or a bracket closes behind it.
fn ends_a_sentence(text: &str) -> bool {
    let end = text.trim_end_matches(|c: char| c.is_whitespace() || "\"'”’»)]".contains(c));
    end.ends_with(['.', '!', '?', ';'])
}

/// Whether `line` ends in a notice whose owner can only stand in `after`, where the paragraph goes on. A line that names
/// an owner already is a whole notice: whatever name comes after it is not taken for the owner.
fn waits_for_its_owner(line: &str, after: &str) -> bool {
    if ends_a_sentence(line) {
        return false;
    }
    let mut said = words(&line.replace('©', " copyright "));
    said.extend(words(after).into_iter().take_while(|word| is_between(word)));
    loop {
        let is_last = |phrase: &&&str| {
            let length = phrase.split(' ').count();
            said.len() >= length && has_phrase(&said[said.len() - length..], phrase)
        };
        if let Some(phrase) = BEFORE_THE_OWNER.iter().find(is_last) {
            said.truncate(said.len() - phrase.split(' ').count());
            while said.pop_if(|word| is_between(word)).is_some() {}
            return !has_notice(&said);
        }
        if said.pop_if(|word| is_between(word)).is_none() {
            return false;
        }
    }
}

/// The rest of a notice, at the beginning of `text`: no more than its sentence.
fn first_words(text: &str) -> String {
    let mut is_over = false;
    let sentence = text.split_whitespace().take_while(|word| !std::mem::replace(&mut is_over, ends_a_sentence(word)));
    sentence.take(24).collect::<Vec<_>>().join(" ")
}

/// The number of the rules in this module. Raise it whenever one of them finds more or less than before.
const RULES: u16 = 2;

/// Stands in the notes as the number of the rules that made them. Notes of any other rules do not load, so the store
/// reads the file again.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct TheseRules;

impl Serialize for TheseRules {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u16(RULES)
    }
}

impl<'de> Deserialize<'de> for TheseRules {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let made_by = u16::deserialize(deserializer)?;
        if made_by == RULES { Ok(Self) } else { Err(D::Error::custom("notes of other rules")) }
    }
}

/// What the rules found in the text of a file, before anybody says which names are the organisation's own. The
/// store keeps it beside the file, so that a search does not read whole files again.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileNotes {
    rules: TheseRules,
    flags: BTreeSet<PrivacyFlag>,
    /// The paragraphs with a copyright or reproduction notice.
    notices: BTreeSet<String>,
    /// The file has more of them than fit, and nobody looked whose those are.
    has_more_notices: bool,
}

impl FileNotes {
    /// Room for a notice on each of a thousand pages, where the page number makes each another one.
    const MOST_BYTES: usize = 128 * 1024;

    /// Takes in one passage, header, footer or heading. `headings` can say whose details the passage gives. `before` holds
    /// the words before it, where a phrase can begin. Its last line is empty unless the passage goes on with a paragraph
    /// that was cut there. `after` is empty unless the paragraph goes on there, where the owner of a notice can stand.
    pub fn add(&mut self, headings: &str, before: &str, text: &str, after: &str) {
        let read = |parts: &[&str]| parts.iter().flat_map(|part| words(part)).collect::<Vec<_>>();
        let cut_off = before.rsplit('\n').next().unwrap_or_default();
        let all = read(&[headings, before, text]);
        // A whole sentence in the paragraph before tells of somebody else. A line such as "Our directors" can be a heading
        // that nothing marked as one.
        let line_before = before.trim_end().rsplit('\n').next().unwrap_or_default();
        let is_apart = cut_off.is_empty() && ends_a_sentence(line_before);
        let person = read(&[headings, if is_apart { "" } else { line_before }, text]);
        let rules: [(PrivacyFlag, bool); 3] = [
            (PrivacyFlag::IdentityDocument, has_any(&all, IDENTITY) || has_passport_line(&format!("{before} {text}"))),
            (PrivacyFlag::DirectorPersonalDetails, has_any(&person, DIRECTORS) && has_any(&person, PERSONAL_DETAILS)),
            (PrivacyFlag::Confidential, has_any(&all, CONFIDENTIAL)),
        ];
        self.flags.extend(rules.into_iter().filter(|(_, hit)| *hit).map(|(flag, _)| flag));
        // A heading or another paragraph says nothing about whose a notice is.
        let paragraph = read(&[cut_off, text]);
        if text.contains('©') || has_notice(&paragraph) {
            let mut is_whole = false;
            for line in text.lines().filter(|line| line.contains('©') || has_notice(&words(line))) {
                is_whole = true;
                // A long paragraph is cut wherever the passage is full: "All rights reserved by", and then the name.
                if !after.is_empty() && waits_for_its_owner(line, after) {
                    self.keep_notice(&format!("{line} {}", first_words(after)));
                } else {
                    self.keep_notice(line);
                }
            }
            // Begun at the end of the passage before. The name stands close to the phrase, on either side of it.
            if !is_whole && !has_notice(&words(cut_off)) {
                let near: Vec<&str> = cut_off.split_whitespace().rev().take(12).collect();
                let begun = near.into_iter().rev().collect::<Vec<_>>().join(" ");
                self.keep_notice(&format!("{begun} {}", first_words(text)));
            }
        }
    }

    fn keep_notice(&mut self, notice: &str) {
        let has_room = self.notices.iter().map(String::len).sum::<usize>() + notice.len() <= Self::MOST_BYTES;
        if has_room {
            self.notices.insert(notice.to_owned());
        } else {
            self.has_more_notices |= !self.notices.contains(notice);
        }
    }

    /// The flags of the file. Nobody can tell whose a notice is until the organisation has a name.
    pub fn flags(&self, doc_type: DocType, org_names: &OrganisationNames) -> BTreeSet<PrivacyFlag> {
        let of_others = !org_names.is_empty()
            && (self.has_more_notices || self.notices.iter().any(|line| !org_names.named_in(line)));
        let of_a_client = CLIENT_DOC_TYPES.contains(&doc_type) || of_others;
        self.flags.iter().copied().chain(of_a_client.then_some(PrivacyFlag::PastClientMaterial)).collect()
    }
}

/// The privacy flags for a document's text and type.
pub fn privacy_flags(text: &str, doc_type: DocType, org_names: &OrganisationNames) -> BTreeSet<PrivacyFlag> {
    let mut notes = FileNotes::default();
    notes.add("", "", text, "");
    notes.flags(doc_type, org_names)
}

/// A document is the organisation's own when its text names the organisation (FR-106). Without a name
/// nobody can tell.
pub fn ownership(text: &str, org_names: &OrganisationNames) -> Ownership {
    if org_names.is_empty() {
        Ownership::Unknown
    } else if org_names.named_in(text) {
        Ownership::Ours
    } else {
        Ownership::NotOurs
    }
}
