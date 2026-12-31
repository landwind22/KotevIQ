//! Mode A: the llama-server sidecar on this PC, for generation and embeddings.

use std::ffi::OsString;
use std::time::Duration;

use kotev_app::ports::{Embedder, GenerationRequest, PortResult, TextGenerator};
use serde::Deserialize;
use serde_json::json;

use crate::AiError;
use crate::generation::{CHAT_PATH, chat_body, checked_output};
use crate::http::{ApiKey, Endpoint, base_url, corrupt, is_loopback};
use crate::manifest::{ModelRole, VerifiedModel};

/// The environment variable that carries the session key to llama-server. The key goes there,
/// not on the command line, where other local users can read a process's arguments.
pub const API_KEY_ENV: &str = "LLAMA_API_KEY";

/// The largest embedding a model may return. `bge-m3` returns 1,024.
const MAX_EMBEDDING_DIMENSIONS: usize = 8192;

/// The physical and logical batch size for embedding sidecars. Non-causal encoder models such as
/// `bge-m3` reject any single input chunk longer than `--ubatch-size` (llama-server defaults to
/// 512 tokens, which dense 1,200-character technical or multilingual chunks can exceed).
const EMBEDDING_BATCH_TOKENS: &str = "2048";

/// The longest request and reply together. The largest Final Polish request and its reply have to fit, because
/// the server refuses a longer one with HTTP 400 (ADR-0070).
const GENERATION_CONTEXT_TOKENS: &str = "4096";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThreadPlan {
    pub decode: usize,
    pub batch: usize,
}

/// Computes `decode = clamp(logical_cpus / 2, 2..=8)` and
/// `batch = clamp(logical_cpus - 2, decode..=10)`.
pub fn cpu_thread_plan(logical_cpus: usize) -> ThreadPlan {
    let decode = (logical_cpus / 2).clamp(2, 8);
    let batch = logical_cpus.saturating_sub(2).clamp(decode, 10);
    ThreadPlan { decode, batch }
}

/// The arguments for one llama-server sidecar: loopback only, web UI disabled (`--no-webui`),
/// on the port the shell picked at random, serving one verified model. Generation models pass
/// `-ctk q8_0 -ctv q8_0 --cache-reuse 256 --reasoning off`; embedding models pass `--embeddings`
/// and a 2,048-token batch ceiling so full chunks never fail with HTTP 400.
/// The shell spawns the process and sets [`API_KEY_ENV`] on it.
pub fn llama_server_args(model: &VerifiedModel, port: u16) -> Vec<OsString> {
    let cpus = std::thread::available_parallelism().map_or(8, usize::from);
    llama_server_args_for_cpus(model, port, cpus)
}

pub fn llama_server_args_for_cpus(model: &VerifiedModel, port: u16, logical_cpus: usize) -> Vec<OsString> {
    let plan = cpu_thread_plan(logical_cpus);
    let mut args: Vec<OsString> = vec![
        "--host".into(),
        "127.0.0.1".into(),
        "--port".into(),
        port.to_string().into(),
        "--model".into(),
        model.path().as_os_str().to_owned(),
        "--no-webui".into(),
        "-np".into(),
        "1".into(),
        "-c".into(),
        match model.entry().role {
            ModelRole::Embedding => EMBEDDING_BATCH_TOKENS,
            ModelRole::Generation(_) => GENERATION_CONTEXT_TOKENS,
        }
        .into(),
        "-fa".into(),
        "on".into(),
    ];
    match model.entry().role {
        ModelRole::Embedding => {
            args.extend([
                OsString::from("-t"),
                OsString::from(plan.decode.to_string()),
                OsString::from("-tb"),
                OsString::from(plan.batch.to_string()),
                OsString::from("--embeddings"),
                OsString::from("--ubatch-size"),
                OsString::from(EMBEDDING_BATCH_TOKENS),
                OsString::from("--batch-size"),
                OsString::from(EMBEDDING_BATCH_TOKENS),
            ]);
        }
        ModelRole::Generation(_) => {
            args.extend([
                OsString::from("-ctk"),
                OsString::from("q8_0"),
                OsString::from("-ctv"),
                OsString::from("q8_0"),
                OsString::from("--cache-reuse"),
                OsString::from("256"),
                OsString::from("-t"),
                OsString::from(plan.decode.to_string()),
                OsString::from("-tb"),
                OsString::from(plan.batch.to_string()),
                OsString::from("--reasoning"),
                OsString::from("off"),
            ]);
        }
    }
    args
}

/// A client for one llama-server on this PC. Generation and embeddings usually run in two
/// sidecars, one model each, so the shell makes one client per sidecar.
#[derive(Debug)]
pub struct LlamaClient {
    endpoint: Endpoint,
}

impl LlamaClient {
    /// Refuses any address that is not plain http on a loopback IP, so configuration cannot
    /// point Mode A at another machine (FR-71). `timeout` bounds each whole request.
    pub fn new(base: &str, key: ApiKey, timeout: Duration) -> Result<Self, AiError> {
        let url = base_url(base)?;
        if url.scheme() != "http" || !is_loopback(&url) {
            return Err(AiError::NotLoopback);
        }
        if url.path() != "/" {
            return Err(AiError::MalformedUrl);
        }
        Ok(Self { endpoint: Endpoint::new(url, key, timeout)? })
    }
}

impl TextGenerator for LlamaClient {
    fn generate_json(&self, request: &GenerationRequest) -> PortResult<String> {
        let (body, validator) = chat_body(request, None)?;
        let reply = self.endpoint.post(&format!("v1/{CHAT_PATH}"), &body)?;
        checked_output(reply, &validator)
    }
}

#[derive(Deserialize)]
struct EmbeddingReply {
    data: Vec<EmbeddingItem>,
}

#[derive(Deserialize)]
struct EmbeddingItem {
    index: usize,
    embedding: Vec<f32>,
}

impl Embedder for LlamaClient {
    fn embed(&self, texts: &[&str]) -> PortResult<Vec<Vec<f32>>> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let reply = self.endpoint.post("v1/embeddings", &json!({ "input": texts }))?;
        let reply: EmbeddingReply =
            serde_json::from_value(reply).map_err(|_| corrupt("embedding reply has the wrong shape"))?;
        let mut items = reply.data;
        items.sort_unstable_by_key(|item| item.index);
        let in_order = items.len() == texts.len() && items.iter().enumerate().all(|(i, item)| item.index == i);
        let dimensions = items.first().map_or(0, |item| item.embedding.len());
        let well_formed = (1..=MAX_EMBEDDING_DIMENSIONS).contains(&dimensions)
            && items
                .iter()
                .all(|item| item.embedding.len() == dimensions && item.embedding.iter().all(|x| x.is_finite()));
        if !in_order || !well_formed {
            return Err(corrupt("embedding reply does not match the input"));
        }
        Ok(items.into_iter().map(|item| item.embedding).collect())
    }
}
