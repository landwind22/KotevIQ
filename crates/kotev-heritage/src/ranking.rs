//! The Heritage Map: ranked matches with the rules that order them and the holds that keep a
//! match from automatic reuse (FR-13, FR-14, FR-16, FR-106, UC-04).
//!
//! Order: the Proven Set first (FR-14), then, under `OwnershipRule::OursFirst`, the
//! organisation's own documents before "not ours" ones (FR-106), then the fused search order.
//! A "not ours" document is shown and labelled, never hidden. Validity and privacy flags do not
//! move a match; they hold it back from reuse until the user overrides each hold.

use std::collections::BTreeSet;

use kotev_domain::ids::Uuid7;
use kotev_domain::policy::{OrgPolicy, OwnershipRule};
use kotev_domain::time::PlainDate;

use crate::fusion::Fused;
use crate::privacy::PrivacyFlag;
use crate::text::{has_any, words};
use crate::validity::{ValidityFlag, validity_flags};

/// A file in this PC's index. Local only: it is never synced, and its path stays in the store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileId(pub Uuid7);

/// Document types a Heritage Map shows (FR-13).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DocType {
    WinningBid,
    Contract,
    Certificate,
    FinancialStatement,
    MethodStatement,
    Cv,
    HsePolicy,
    Other,
}

/// The words by which the name of a file states one of the types that a rule treats in its own way, in English and
/// French.
const TYPE_WORDS: &[(DocType, &[&str])] = &[
    (DocType::Certificate, &["certificate", "certificates", "certificat", "certificats", "attestation"]),
    (DocType::Contract, &["contract", "contracts", "contrat", "contrats"]),
];

impl DocType {
    /// The type that the name of a file states, or `Other`.
    pub fn named_by(file_name: &str) -> Self {
        let words = words(file_name);
        TYPE_WORDS.iter().find(|(_, phrases)| has_any(&words, phrases)).map_or(Self::Other, |(doc_type, _)| *doc_type)
    }
}

/// Whether a document belongs to the organisation: issued by it or to it, or naming it (FR-106).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Ownership {
    Ours,
    NotOurs,
    /// Nobody entered the organisation's names yet. Such a document is neither held back nor moved down.
    Unknown,
}

/// What the local store knows about one indexed file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFile {
    pub file_id: FileId,
    pub doc_type: DocType,
    pub doc_date: Option<PlainDate>,
    pub expires_on: Option<PlainDate>,
    /// The text says that its validity goes on at least until today, and not when it ends.
    pub still_holds: bool,
    pub ownership: Ownership,
    /// Starred into the Proven Set (FR-14).
    pub proven: bool,
    pub privacy: BTreeSet<PrivacyFlag>,
    /// A newer policy with the same title exists (see [`crate::validity::superseded_policies`]).
    pub superseded: bool,
}

/// One chunk as the store returns it for a row id.
#[derive(Debug, Clone, Copy)]
pub struct ChunkView<'a> {
    pub file: &'a SourceFile,
    pub text: &'a str,
}

/// One reason a match is kept out of automatic reuse. The user lifts each one separately.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Hold {
    Validity(ValidityFlag),
    Privacy(PrivacyFlag),
    /// Under `OwnershipRule::OursFirst`, only the organisation's own documents are reused by default.
    NotOurs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reuse {
    Allowed,
    Blocked(BTreeSet<Hold>),
}

/// One row of the Heritage Map.
#[derive(Debug, Clone, PartialEq)]
pub struct Match {
    pub chunk_rowid: i64,
    pub file_id: FileId,
    pub keyword_rank: Option<u32>,
    pub vector_rank: Option<u32>,
    pub fused_score: f64,
    pub proven: bool,
    /// Shown as the "not ours" label.
    pub ownership: Ownership,
    pub holds: BTreeSet<Hold>,
}

impl Match {
    pub fn validity_flags(&self) -> impl Iterator<Item = ValidityFlag> + '_ {
        self.holds.iter().filter_map(|hold| match hold {
            Hold::Validity(flag) => Some(*flag),
            _ => None,
        })
    }

    /// Whether the match may be reused, given the holds the user has overridden for its file.
    pub fn reuse(&self, overridden: &BTreeSet<Hold>) -> Reuse {
        let open: BTreeSet<Hold> = self.holds.difference(overridden).copied().collect();
        if open.is_empty() { Reuse::Allowed } else { Reuse::Blocked(open) }
    }
}

fn holds(file: &SourceFile, text: &str, policy: &OrgPolicy, today: PlainDate) -> BTreeSet<Hold> {
    let not_ours = policy.ownership_rule == OwnershipRule::OursFirst && file.ownership == Ownership::NotOurs;
    validity_flags(file, text, policy, today)
        .into_iter()
        .map(Hold::Validity)
        .chain(file.privacy.iter().copied().map(Hold::Privacy))
        .chain(not_ours.then_some(Hold::NotOurs))
        .collect()
}

/// Builds the Heritage Map from fused hits. `lookup` resolves a row id through the local store;
/// a row it cannot resolve, such as a chunk deleted since indexing, is left out.
pub fn rank<'a>(
    fused: &[Fused],
    lookup: impl Fn(i64) -> Option<ChunkView<'a>>,
    policy: &OrgPolicy,
    today: PlainDate,
) -> Vec<Match> {
    let mut matches: Vec<Match> = fused
        .iter()
        .filter_map(|hit| {
            let chunk = lookup(hit.chunk_rowid)?;
            Some(Match {
                chunk_rowid: hit.chunk_rowid,
                file_id: chunk.file.file_id,
                keyword_rank: hit.keyword_rank,
                vector_rank: hit.vector_rank,
                fused_score: hit.score,
                proven: chunk.file.proven,
                ownership: chunk.file.ownership,
                holds: holds(chunk.file, chunk.text, policy, today),
            })
        })
        .collect();
    let ours_first = policy.ownership_rule == OwnershipRule::OursFirst;
    // A stable sort keeps the fused order within each tier.
    matches.sort_by_key(|m| (!m.proven, ours_first && m.ownership == Ownership::NotOurs));
    matches
}
