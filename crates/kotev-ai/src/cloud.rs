//! Mode B: a cloud model on the OpenAI-compatible API (by default an open-weight model served by
//! vLLM on the client's own server). Off unless the crate is built with the `mode-b` feature.
//!
//! The client sends nothing without a [`SendPermit`], and only `OrgPolicy::permit_mode_b` makes
//! one: Mode A lock off, a provider with a verified contract, no "never send" item, redaction
//! passed and the preview confirmed (C-13, FR-72, FR-102). A permit names the one excerpt the user
//! confirmed, by its SHA-256, and [`CloudClient::send`] takes it by value, so one permit lets out
//! one request whose `user` text is that excerpt, once. The same call makes the send-log row.
//!
//! The permit binds only the `user` text, where document text goes. The system prompt and the
//! schema are product text and are not part of the preview.
//!
//! There is no port for Mode B in `kotev-app`. A port that borrowed the permit and returned only
//! text could hold neither rule, so the shell calls [`CloudClient::send`] directly.
//!
//! A permit is spent by the send:
//!
//! ```compile_fail
//! # use kotev_ai::CloudClient;
//! # use kotev_app::ports::{Clock, GenerationRequest, IdGenerator};
//! # use kotev_domain::policy::SendPermit;
//! fn twice(client: &CloudClient, permit: SendPermit, request: &GenerationRequest, ids: &dyn IdGenerator, clock: &dyn Clock) {
//!     let _first = client.send(permit, request, ids, clock);
//!     let _second = client.send(permit, request, ids, clock);
//! }
//! ```
//!
//! ```
//! # use kotev_ai::CloudClient;
//! # use kotev_app::ports::{Clock, GenerationRequest, IdGenerator};
//! # use kotev_domain::policy::SendPermit;
//! fn once(client: &CloudClient, permit: SendPermit, request: &GenerationRequest, ids: &dyn IdGenerator, clock: &dyn Clock) {
//!     let _only = client.send(permit, request, ids, clock);
//! }
//! ```

use std::time::Duration;

use kotev_app::ports::{Clock, GenerationRequest, IdGenerator, PortError, PortErrorKind, PortResult};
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

/// One Mode B send: its send-log row and the model's output. The row exists once the request
/// has gone out, whatever the provider answered, so a failed call still has its row. Store the
/// row before you use the output.
#[derive(Debug)]
#[must_use = "every Mode B send needs its row in the external send log"]
pub struct Sent {
    pub record: ExternalSendRecord,
    pub output: PortResult<String>,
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

    /// Sends one request under `permit`, which the call spends. It sends nothing, and makes no
    /// row, when the permit names another provider, when the request's `user` text is not the
    /// excerpt the permit was issued for, or when the request is malformed.
    #[expect(clippy::needless_pass_by_value, reason = "taking the permit by value is what spends it")]
    pub fn send(
        &self,
        permit: SendPermit,
        request: &GenerationRequest,
        ids: &dyn IdGenerator,
        clock: &dyn Clock,
    ) -> PortResult<Sent> {
        if permit.provider() != self.provider {
            return Err(PortError::new(PortErrorKind::Denied, "the permit names another provider"));
        }
        if excerpt_hash(&request.user) != *permit.excerpt_hash() {
            return Err(PortError::new(PortErrorKind::Denied, "the request is not the excerpt the user confirmed"));
        }
        let (body, validator) = chat_body(request, Some(&self.model))?;
        let record = ExternalSendRecord {
            send_id: ids.next(),
            tender_id: permit.tender_id(),
            provider: permit.provider().to_owned(),
            excerpt_hash: permit.excerpt_hash().clone(),
            redactions: permit.redactions(),
            confirmed_by: permit.confirmed_by(),
            sent_at: clock.now(),
        };
        let output = self.endpoint.post(CHAT_PATH, &body).and_then(|reply| checked_output(reply, &validator));
        Ok(Sent { record, output })
    }
}

/// The SHA-256 of an excerpt, the fingerprint a [`SendPermit`] carries.
pub fn excerpt_hash(excerpt: &str) -> Sha256Hex {
    Sha256Hex::from_digest(Sha256::digest(excerpt.as_bytes()).into())
}

/// One row of the external send log. It holds the excerpt's SHA-256, never the excerpt (C-13).
/// Only [`CloudClient::send`] makes one, from the permit it spends.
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
