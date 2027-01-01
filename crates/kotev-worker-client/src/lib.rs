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
    BuiltDocx, DocxInsertion, DocxParagraph, DocxRun, RedactedExcerpt, RedactionEngine, RenderedCrop, WorkerClient,
    WorkerCommand,
};
pub use wire::{MAX_DOCX_PARAGRAPHS, PASSWORD_PROTECTED, UNSUPPORTED_FORMAT};

/// Parses one worker reply line. Untrusted bytes must not panic.
pub fn check_reply_line(line: &[u8]) -> bool {
    wire::read_reply(line, 1, wire::Method::Parse).is_ok()
}

/// Encodes Word-writer paragraphs. Untrusted text must not panic.
pub fn check_docx_paragraphs(paragraphs: &[DocxParagraph]) -> bool {
    wire::build_docx_params(paragraphs).is_ok()
}
