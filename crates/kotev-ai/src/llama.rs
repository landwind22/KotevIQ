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

/// The largest embedding a model may return. `EmbeddingGemma`'s is 768.
const MAX_EMBEDDING_DIMENSIONS: usize = 8192;

/// The arguments for one llama-server sidecar: loopback only, on the port the shell picked at
/// random, serving one verified model. Embedding models also get `--embeddings`.
/// The shell spawns the process and sets [`API_KEY_ENV`] on it.
pub fn llama_server_args(model: &VerifiedModel, port: u16) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec![
        "--host".into(),
        "127.0.0.1".into(),
        "--port".into(),
        port.to_string().into(),
        "--model".into(),
        model.path().as_os_str().to_owned(),
    ];
    if model.entry().role == ModelRole::Embedding {
        args.push("--embeddings".into());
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
