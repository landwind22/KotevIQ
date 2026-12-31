//! Adapter for model inference.
//!
//! Mode A, always available: [`LlamaClient`] talks to a llama-server sidecar on 127.0.0.1 and
//! implements the `TextGenerator` and `Embedder` ports. Its address must be a loopback IP, so no
//! configuration can send a request off the PC. Model files load only after [`verify_model`]
//! has matched their SHA-256 against the [`MANIFEST`].
//!
//! Mode B, only with the `mode-b` feature: `CloudClient::send` spends one `SendPermit` (C-13) on
//! the one excerpt the user confirmed, at the address the verified provider record names, and
//! stores the send's row in the `ExternalSendLog` before the request leaves.
//!
//! Model output is untrusted. It is held to the request's JSON Schema by the server, then
//! parsed, bounded and checked against the same schema here before a caller sees it. Keys never
//! appear in logs, errors or `Debug` output.
//!
//! The clients use blocking reqwest, which runs its own runtime thread: call them from a
//! blocking thread, never from inside an async runtime.

#[cfg(feature = "mode-b")]
mod cloud;
mod generation;
mod http;
mod llama;
mod manifest;

use thiserror::Error;

#[cfg(feature = "mode-b")]
pub use cloud::{CloudClient, CloudRequest, excerpt_hash};
pub use http::ApiKey;
pub use llama::{API_KEY_ENV, LlamaClient, ThreadPlan, cpu_thread_plan, llama_server_args, llama_server_args_for_cpus};
pub use manifest::{MANIFEST, ModelEntry, ModelRole, Pin, Tier, VerifiedModel, model_for, verify_model};

/// Why a client or a model could not be set up. No variant carries a path, a URL or a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum AiError {
    #[error("Mode A reaches only a model server on this PC: plain http on a loopback IP address")]
    NotLoopback,
    #[cfg(feature = "mode-b")]
    #[error("a Mode B address must be https, or plain http on this PC")]
    NotHttps,
    #[cfg(feature = "mode-b")]
    #[error("the Mode B provider has no verified contract for an address and a model (FR-102)")]
    ProviderNotVerified,
    #[error("the model server address is malformed")]
    MalformedUrl,
    #[error("an API key must be printable ASCII without spaces")]
    MalformedKey,
    #[error("the HTTP client could not be built")]
    Client,
    #[error("the model's SHA-256 is not pinned yet, so it is not loaded")]
    ModelHashUnset,
    #[error("the model file's size does not match the manifest")]
    ModelSizeMismatch,
    #[error("the model file's SHA-256 does not match the manifest")]
    ModelHashMismatch,
    #[error("the model file cannot be read")]
    ModelUnreadable,
}
