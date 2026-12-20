//! The client for the Python parsing worker (`worker/`), behind the `DocumentParser` port.
//!
//! The worker is a child process spoken to over its stdin and stdout, one JSON-RPC 2.0 object
//! per line. This crate links no network library. Every reply is untrusted: it is bounded in
//! size and time, checked against the schema files in `worker/schema/`, and parsed into typed
//! values. A worker that hangs, crashes or breaks the contract is killed and started again on
//! the next request, so a parser failure never takes the app down.
//!
//! The file path travels only inside the request. It is never logged and no error carries it.

mod client;
mod wire;

pub use client::{
    BuiltDocx, DocxInsertion, DocxParagraph, DocxRun, RedactedExcerpt, RedactionEngine, WorkerClient, WorkerCommand,
};
