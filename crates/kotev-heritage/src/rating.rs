//! The pilot's match ratings (UC-04 step 3) and the discovery count (FR-105).

use std::collections::BTreeSet;

use kotev_domain::ids::ReqId;

use crate::ranking::FileId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rating {
    UsefulAndKnown,
    /// Useful, and the user had forgotten it existed: the discovery value FR-105 counts.
    UsefulAndForgotten,
    NotUseful,
}

/// A user's rating of one match for one requirement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RatedMatch {
    pub req_id: ReqId,
    pub file_id: FileId,
    pub rating: Rating,
}

/// How many distinct documents one tender's ratings mark "useful and forgotten". A document
/// counts once, however many requirements it was rated for.
pub fn useful_and_forgotten(ratings: &[RatedMatch]) -> usize {
    ratings.iter().filter(|r| r.rating == Rating::UsefulAndForgotten).map(|r| r.file_id).collect::<BTreeSet<_>>().len()
}
