//! Privacy and confidentiality flags (FR-16) and ownership (FR-106), by rules over a document's
//! text and type. A flag keeps the document out of reuse until the user allows it (ADR-0092).
//!
//! What the rules catch, and what they miss:
//! - Identity documents: the phrases in [`IDENTITY`], in British and American spelling, and a
//!   passport machine-readable line (`P<` with `<<`). They miss a scan with no OCR text, an ID
//!   number with no label, a misspelt label ("licsence"), and labels in other languages.
//! - Directors' personal details: a director or shareholder word together with a personal-detail
//!   phrase from [`PERSONAL_DETAILS`] (including "DOB" and "D.O.B."), anywhere in the same passage
//!   and its headings.
//!   They miss details given without those labels, and they also flag a director's CV, which is
//!   intended.
//! - Confidential or NDA material: the phrases in [`CONFIDENTIAL`], such as "nondisclosure" in
//!   one word or two and "private and confidential" or "private & confidential". Words match
//!   without regard to case or punctuation. A bare "confidential" footer is not enough, because
//!   most bid documents carry one. They miss an NDA referred to only by its title or a
//!   confidentiality term without those words.
//! - Past-client material: every contract and winning bid, since both name a client, and any line
//!   with a copyright or reproduction notice that does not name the organisation, once it has a
//!   name. They miss a client document with no notice that is filed under another type.

use std::collections::BTreeSet;

use kotev_domain::names::OrganisationNames;
use serde::{Deserialize, Serialize};

use crate::ranking::{DocType, Ownership};
use crate::text::{has_any, words};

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
    "sole property of",
    "exclusive property of",
    "intellectual property of",
];

const OF_NOBODY: &[&str] = &["third party", "third parties", "others"];

/// Whether the words say that somebody has the rights to the document, or whose property it is. Without a verb, "damage
/// to the property of" somebody and the "property of third parties" are what an insurer pays for.
fn has_notice(words: &[String]) -> bool {
    let is_owned = |at: usize| {
        let said_of = words[..at].iter().rev().find(|word| !["the", "any", "other"].contains(&word.as_str()));
        let owner = &words[at + 2..words.len().min(at + 4)];
        said_of.is_none_or(|word| word != "to") && !has_any(owner, OF_NOBODY)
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

/// What the rules found in the text of a file, before anybody says which names are the organisation's own. The
/// store keeps it beside the file, so that a search does not read whole files again.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileNotes {
    flags: BTreeSet<PrivacyFlag>,
    /// The paragraphs with a copyright or reproduction notice.
    notices: BTreeSet<String>,
    /// The file has more of them than fit, and nobody looked whose those are.
    has_more_notices: bool,
}

impl FileNotes {
    /// Room for a notice on each of a thousand pages, where the page number makes each another one.
    const MOST_BYTES: usize = 128 * 1024;

    /// Takes in one passage, header, footer or heading. `before` holds the headings of a passage, which can say whose
    /// details it gives, and then the last words of the passage that comes first, where a phrase can begin.
    pub fn add(&mut self, before: &str, text: &str) {
        let mut w = words(before);
        w.extend(words(text));
        let rules: [(PrivacyFlag, bool); 3] = [
            (PrivacyFlag::IdentityDocument, has_any(&w, IDENTITY) || has_passport_line(text)),
            (PrivacyFlag::DirectorPersonalDetails, has_any(&w, DIRECTORS) && has_any(&w, PERSONAL_DETAILS)),
            (PrivacyFlag::Confidential, has_any(&w, CONFIDENTIAL)),
        ];
        self.flags.extend(rules.into_iter().filter(|(_, hit)| *hit).map(|(flag, _)| flag));
        if text.contains('©') || has_notice(&w) {
            let mut is_whole = false;
            for line in text.lines().filter(|line| line.contains('©') || has_notice(&words(line))) {
                is_whole = true;
                self.keep_notice(line);
            }
            // Begun at the end of the passage before. The name stands close to the phrase, on either side of it.
            if !is_whole && !has_notice(&words(before)) {
                let near: Vec<&str> = before.split_whitespace().rev().take(12).collect();
                let begun = near.into_iter().rev().chain(text.split_whitespace().take(24)).collect::<Vec<_>>();
                self.keep_notice(&begun.join(" "));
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
    notes.add("", text);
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
