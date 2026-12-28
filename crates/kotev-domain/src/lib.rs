//! KotevIQ business rules: entities, value objects, state machines and domain events.
//!
//! This crate performs no I/O. It reads no clock, no random source, no file and no network,
//! and it links only `serde`, `uuid`, `jiff` and `thiserror`. Everything it needs from the
//! outside world arrives as an argument, so every rule can be tested without a PC, a model
//! or a network.
//!
//! The central idea is in [`fold`]: the state of a tender is a pure function of its set of
//! events, and one function, in [`state`], applies every rule to local commands and synced
//! events alike.

pub mod audit;
pub mod error;
pub mod event;
pub mod fold;
pub mod gates;
pub mod ids;
pub mod learning;
pub mod names;
pub mod notification;
pub mod org;
pub mod policy;
pub mod readiness;
pub mod state;
pub mod suggestion;
pub mod tender;
pub mod time;

pub use error::DomainError;
