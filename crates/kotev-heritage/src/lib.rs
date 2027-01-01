//! Heritage Search: finds the organisation's own past documents that prove a requirement
//! (FR-10 to FR-16, FR-105, FR-106, UC-04, UC-05).
//!
//! The rules are the product. [`fusion`] combines keyword and vector hits; [`ranking`] puts the
//! Proven Set and the organisation's own documents first and holds back any match a validity,
//! privacy or ownership rule flags, until the user overrides that hold. [`folders`] decides which
//! folders may be read at all. Where nothing matches, [`brief`] drafts the missing-document brief
//! from the requirement's own words.
//!
//! The crate performs no I/O. Hits arrive through `kotev_app::ports::ChunkIndex` and
//! `Embedder`, and file metadata through a lookup the caller supplies. The folder walker and
//! watcher (FR-11) are not here: they need the file system and belong in the desktop shell,
//! which calls [`folders::decide`] before reading a folder and [`chunking::chunk_document`] on
//! each parsed file. No type in this crate holds a path.

pub mod brief;
pub mod chunking;
pub mod folders;
pub mod fusion;
pub mod privacy;
pub mod ranking;
pub mod rating;
pub mod validity;

mod text;

pub use brief::{MissingBrief, missing_brief};
pub use chunking::{Chunk, chunk_document, passages};
pub use folders::{FolderChoices, FolderDecision, PrivateFolder, SkipReason, decide, lies_in};
pub use fusion::{Fused, RRF_K, fuse, hybrid_search};
pub use privacy::{FileNotes, PrivacyFlag, ownership, privacy_flags};
pub use ranking::{ChunkView, DocType, FileId, Hold, Match, Ownership, Reuse, SourceFile, rank};
pub use rating::{RatedMatch, Rating, useful_and_forgotten};
pub use validity::{
    PolicyFile, PolicyVersion, ValidityFlag, is_policy_file_name, policy_topic_key, superseded_policies,
    superseded_policy_files, validity_flags,
};
