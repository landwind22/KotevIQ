//! Test support for every KotevIQ crate: deterministic fixtures, a scripted organisation,
//! and fakes for each port the application layer defines.
//!
//! This crate is test support. A panic here is a failed test, so `expect` is allowed.
#![allow(clippy::expect_used, clippy::missing_panics_doc, reason = "test support: a panic is a failed test")]

pub mod fakes;
pub mod fixtures;
pub mod world;

pub use fakes::Pc;
pub use world::{ReqSpec, World};
