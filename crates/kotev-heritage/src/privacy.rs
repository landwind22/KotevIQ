//! Privacy and confidentiality flags (FR-16) and ownership (FR-106), by rules over a document's
//! text and type. A flag keeps the document out of reuse until the user allows it.
//!
//! What the rules catch, and what they miss:
//! - Identity documents: the phrases in [`IDENTITY`], in British and American spelling, and a
//!   passport machine-readable line (`P<` with `<<`). They miss a scan with no OCR text, an ID
//!   number with no label, a misspelt label ("licsence"), and labels in other languages.
//! - Directors' personal details: a director or shareholder word together with a personal-detail
//!   phrase from [`PERSONAL_DETAILS`] (including "DOB" and "D.O.B."), anywhere in the same text.
//!   They miss details given without those labels, and they also flag a director's CV, which is
//!   intended.
//! - Confidential or NDA material: the phrases in [`CONFIDENTIAL`], such as "nondisclosure" in
//!   one word or two and "private and confidential" or "private & confidential". Words match
//!   without regard to case or punctuation. A bare "confidential" footer is not enough, because
//!   most bid documents carry one. They miss an NDA referred to only by its title or a
//!   confidentiality term without those words.
//! - Past-client material: every contract and winning bid, since both name a client, and any line
//!   with a copyright or reproduction notice that does not name the organisation. They miss a
//!   client document with no notice that is filed under another type.

use std::collections::BTreeSet;

use crate::ranking::{DocType, Ownership};
use crate::text::{has_any, has_phrase, words};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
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

const COPYRIGHT: &[&str] = &["copyright", "all rights reserved", "not be reproduced", "property of"];

const CLIENT_DOC_TYPES: &[DocType] = &[DocType::WinningBid, DocType::Contract];

fn names_any(words: &[String], names: &[&str]) -> bool {
    names.iter().map(|name| words_of(name)).any(|name| !name.is_empty() && has_phrase(words, &name))
}

fn words_of(name: &str) -> String {
    words(name).join(" ")
}

fn has_passport_line(text: &str) -> bool {
    text.lines().any(|line| line.trim_start().starts_with("P<") && line.contains("<<"))
}

fn has_foreign_notice(text: &str, org_names: &[&str]) -> bool {
    text.lines().any(|line| {
        let w = words(line);
        (line.contains('©') || has_any(&w, COPYRIGHT)) && !names_any(&w, org_names)
    })
}

/// The privacy flags for a document's text and type. `org_names` are the organisation's own
/// names and aliases.
pub fn privacy_flags(text: &str, doc_type: DocType, org_names: &[&str]) -> BTreeSet<PrivacyFlag> {
    let w = words(text);
    let rules: [(PrivacyFlag, bool); 4] = [
        (PrivacyFlag::IdentityDocument, has_any(&w, IDENTITY) || has_passport_line(text)),
        (PrivacyFlag::DirectorPersonalDetails, has_any(&w, DIRECTORS) && has_any(&w, PERSONAL_DETAILS)),
        (PrivacyFlag::Confidential, has_any(&w, CONFIDENTIAL)),
        (PrivacyFlag::PastClientMaterial, CLIENT_DOC_TYPES.contains(&doc_type) || has_foreign_notice(text, org_names)),
    ];
    rules.into_iter().filter(|(_, hit)| *hit).map(|(flag, _)| flag).collect()
}

/// A document is the organisation's own when its text names the organisation (FR-106). With no
/// names configured nothing can be shown to be ours, so everything is "not ours".
pub fn ownership(text: &str, org_names: &[&str]) -> Ownership {
    if names_any(&words(text), org_names) { Ownership::Ours } else { Ownership::NotOurs }
}
