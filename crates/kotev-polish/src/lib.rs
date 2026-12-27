//! Final Polish: enriches the Authority's imported draft from the organisation's own record,
//! one tracked suggestion per requirement (FR-34, FR-60, FR-92, UC-08).
//!
//! The rules are the product. The model drafts; [`verify`] decides, with four checks over the
//! suggestion and the sources it cites: every figure, name and claim in it must come from a cited
//! source. A suggestion that fails, or that cites no source or a source it was not given,
//! becomes a flagged gap and inserts nothing (C-09). The model never
//! decides that a requirement is met. Any `TextGenerator` serves. A cloud model is not one: Mode B
//! goes only through `CloudClient::send`, so Final Polish runs on the local model.
//!
//! The crate performs no I/O. Passages arrive from the caller, and the model and identifiers
//! through the ports in `kotev_app::ports`.

pub mod facts;
pub mod pipeline;
mod prose;
pub mod verify;

pub use facts::{Fact, FactKey, StatedDates, facts, stated_dates};
pub use pipeline::{Candidate, Gap, GapReason, PolishError, PolishRequest, Polished, polish};
pub use prose::same_name;
pub use verify::{Cited, Finding, Verdict, verify};
