//! KotevIQ use cases, the event bus and the ports adapters implement.
//!
//! This layer depends on the domain and on nothing that performs I/O. It decides what
//! happens in which order; the domain decides what is allowed; adapters do the work.

pub mod bus;
pub mod ports;
pub mod service;

pub use bus::{Bus, Notice};
pub use service::{AppError, Deps, MAX_CLOCK_AHEAD_MS, ReceiveReport, WorkPackService};
