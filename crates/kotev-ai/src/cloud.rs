//! Mode B: a cloud model on the OpenAI-compatible API (by default an open-weight model served by
//! vLLM on the client's own server). Off unless the crate is built with the `mode-b` feature.
//!
//! The client sends nothing without a [`SendPermit`], and only `OrgPolicy::permit_mode_b` makes
//! one: Mode A lock off, a provider with a verified contract, no "never send" item, redaction
//! passed and the preview confirmed (C-13, FR-72, FR-102).

use std::time::Duration;

use kotev_app::ports::{CloudGenerator, GenerationRequest, PortError, PortErrorKind, PortResult};
use kotev_domain::ids::{KeyId, TenderId, Uuid7};
use kotev_domain::policy::SendPermit;
use kotev_domain::tender::Sha256Hex;
use kotev_domain::time::UtcMillis;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::AiError;
use crate::generation::{CHAT_PATH, chat_body, checked_output};
use crate::http::{ApiKey, Endpoint, base_url, is_loopback};

#[derive(Debug)]
pub struct CloudClient {
    endpoint: Endpoint,
    provider: String,
    model: String,
}

impl CloudClient {
    /// `base` is the API root that `chat/completions` sits under, such as `https://llm.example/v1`.
    /// It must be https; plain http is accepted only on this PC. `provider` is the name the
    /// organisation's policy verified, which every permit must name.
    pub fn new(base: &str, provider: &str, model: &str, key: ApiKey, timeout: Duration) -> Result<Self, AiError> {
        let url = base_url(base)?;
        if url.scheme() != "https" && !(url.scheme() == "http" && is_loopback(&url)) {
            return Err(AiError::NotHttps);
        }
        Ok(Self { endpoint: Endpoint::new(url, key, timeout)?, provider: provider.to_owned(), model: model.to_owned() })
    }
}

impl CloudGenerator for CloudClient {
    fn generate_json(&self, permit: &SendPermit, request: &GenerationRequest) -> PortResult<String> {
        if permit.provider() != self.provider {
            return Err(PortError::new(PortErrorKind::Denied, "the permit names another provider"));
        }
        let (body, validator) = chat_body(request, Some(&self.model))?;
        let reply = self.endpoint.post(CHAT_PATH, &body)?;
        checked_output(reply, &validator)
    }
}

/// One row of the external send log. It holds the excerpt's SHA-256, never the excerpt (C-13).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExternalSendRecord {
    pub send_id: Uuid7,
    pub tender_id: TenderId,
    pub provider: String,
    pub excerpt_hash: Sha256Hex,
    /// How many spans redaction replaced before the send.
    pub redactions: u32,
    pub confirmed_by: KeyId,
    pub sent_at: UtcMillis,
}

impl ExternalSendRecord {
    /// Hashes the excerpt that was sent and keeps only the hash. The provider comes from the
    /// permit, so a record names the provider the policy allowed.
    pub fn new(
        send_id: Uuid7,
        tender_id: TenderId,
        permit: &SendPermit,
        excerpt: &str,
        redactions: u32,
        confirmed_by: KeyId,
        sent_at: UtcMillis,
    ) -> Result<Self, AiError> {
        let excerpt_hash =
            Sha256Hex::parse(&hex::encode(Sha256::digest(excerpt.as_bytes()))).map_err(|_| AiError::Digest)?;
        Ok(Self {
            send_id,
            tender_id,
            provider: permit.provider().to_owned(),
            excerpt_hash,
            redactions,
            confirmed_by,
            sent_at,
        })
    }
}
