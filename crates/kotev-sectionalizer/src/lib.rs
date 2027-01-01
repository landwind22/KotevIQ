//! The sectionaliser: splits a tender into clause-level requirements and routes each one to a
//! department (FR-02 to FR-06, FR-97).
//!
//! Nothing here is fabricated. Every requirement quotes its tender word for word with its page
//! (rule C-03). Rules find the candidates and the obligation words. The local model only
//! classifies, through a fixed JSON schema, one candidate per request, and its reply is checked
//! against the rules. The sectionaliser never sets a requirement's status: the event it builds has
//! no status field, and answers about status read tender state.
//!
//! The steps, in pipeline order:
//! 1. [`scan`] finds candidates and lists the boilerplate it stripped (FR-04). [`scan_addendum`]
//!    does the same for an addendum and also reads its deletion and amendment instructions.
//! 2. [`extract`] checks each quote with [`verify_quote`], classifies it with [`classify`] and
//!    assembles the `RequirementsExtracted` event body.
//! 3. [`draft_tender_record`] proposes deadlines and the submission method for the Authority (FR-05).
//! 4. [`diff_addendum`] compares a re-run over an addendum with the live requirements (FR-06).
//! 5. [`answer`], [`answer_with_embedder`], and [`answer_with_embedder_cached`] answer "how did you address this requirement?" (FR-97).
//!
//! The crate performs no I/O. Parsed pages, the model and identifiers arrive through the ports in
//! `kotev_app::ports`.

pub mod addendum;
pub mod candidates;
pub mod classify;
pub mod critical_fields;
pub mod extract;
pub mod interrogate;
pub mod layout;
mod matching;
pub mod record;
mod roots;
pub mod routing;
pub mod text;
mod vocabulary;

pub use addendum::{AddendumDiff, AddendumScope, Change, diff_addendum};
pub use candidates::{Candidate, Instruction, Scan, Strength, StripReason, Stripped, scan, scan_addendum};
pub use classify::{Basis, Classification, ReviewReason, classify};
pub use critical_fields::{
    CriticalField, CriticalFieldKind, LOW_OCR_CONFIDENCE_THRESHOLD, MAX_CRITICAL_FIELDS_PER_CLAUSE,
    detect_critical_fields,
};
pub use extract::{DropReason, Dropped, ExtractError, Extraction, extract, verify_quote};
pub use interrogate::{
    Answer, AnswerStatus, ClauseVectorCache, Question, Source, answer, answer_with_embedder,
    answer_with_embedder_cached,
};
pub use layout::{Asks, DraftWords, LayoutRule, layout_rules, layout_rules_on_pages};
pub use record::{
    ClockTime, DeadlineCandidate, MethodCandidate, SubmissionMethod, TenderRecordDraft, draft_tender_record,
};
pub use text::{PageText, appears_verbatim, canonical};
