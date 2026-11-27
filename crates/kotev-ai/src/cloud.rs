//! Mode B: a cloud model on the OpenAI-compatible API (by default an open-weight model served by
//! vLLM on the client's own server). Off unless the crate is built with the `mode-b` feature.
//!
//! The client sends nothing without a [`SendPermit`], and only `OrgPolicy::permit_mode_b` makes
//! one: Mode A lock off, a provider with a verified contract, no "never send" item, redaction
//! passed and the preview confirmed (C-13, FR-72, FR-102). [`CloudClient::send`] takes the
//! permit by value, so one permit lets out one request, once, and only when:
//!
//! - the client was built from the same provider record the permit names, so the request goes
//!   to the address and model the verified contract covers;
//! - the permit is no older than `PERMIT_LIFETIME_MS` and not dated ahead of the clock;
//! - the request's excerpt is the one the user confirmed, by its SHA-256;
//! - the send-log row was stored. A failed append sends nothing.
//!
//! Outside the excerpt, only product text and the provider record leave: a [`CloudRequest`]'s
//! system prompt and schema are `&'static str`, which document text read at run time is not.
//!
//! `kotev-app` has a port for the send log, not for the send. A port that borrowed the permit and
//! returned only text could hold none of these rules, so the shell calls [`CloudClient::send`].
//!
//! A permit is spent by the send:
//!
//! ```compile_fail
//! # use kotev_ai::{CloudClient, CloudRequest};
//! # use kotev_app::ports::{Clock, ExternalSendLog, IdGenerator};
//! # use kotev_domain::policy::SendPermit;
//! fn twice(c: &CloudClient, permit: SendPermit, r: &CloudRequest<'_>, log: &dyn ExternalSendLog, ids: &dyn IdGenerator, clock: &dyn Clock) {
//!     let _first = c.send(permit, r, log, ids, clock);
//!     let _second = c.send(permit, r, log, ids, clock);
//! }
//! ```
//!
//! ```
//! # use kotev_ai::{CloudClient, CloudRequest};
//! # use kotev_app::ports::{Clock, ExternalSendLog, IdGenerator};
//! # use kotev_domain::policy::SendPermit;
//! fn once(c: &CloudClient, permit: SendPermit, r: &CloudRequest<'_>, log: &dyn ExternalSendLog, ids: &dyn IdGenerator, clock: &dyn Clock) {
//!     let _only = c.send(permit, r, log, ids, clock);
//! }
//! ```

use std::time::Duration;

use kotev_app::ports::{
    Clock, ExternalSendLog, ExternalSendRecord, GenerationRequest, IdGenerator, PortError, PortErrorKind, PortResult,
};
use kotev_domain::policy::{ModeBProvider, SendPermit};
use kotev_domain::tender::{NonEmptyText, Sha256Hex};
use sha2::{Digest, Sha256};

use crate::AiError;
use crate::generation::{CHAT_PATH, chat_body, checked_output};
use crate::http::{ApiKey, Endpoint, base_url, is_loopback};

/// One Mode B request. Only `excerpt` carries document text, and it must be the excerpt the
/// permit was issued for. The system prompt and the schema are fixed when the product is built.
///
/// Document text cannot go in the system prompt:
///
/// ```compile_fail
/// # use kotev_ai::CloudRequest;
/// fn system_from(document: &str) {
///     let system = format!("Classify. Context: {document}");
///     let _request = CloudRequest { system: &system, excerpt: "", json_schema: "{}", max_tokens: 64 };
/// }
/// ```
///
/// Nor in the schema:
///
/// ```compile_fail
/// # use kotev_ai::CloudRequest;
/// fn schema_from(document: &str) {
///     let json_schema = format!(r#"{{"type": "object", "description": "{document}"}}"#);
///     let _request = CloudRequest { system: "Classify.", excerpt: "", json_schema: &json_schema, max_tokens: 64 };
/// }
/// ```
///
/// The excerpt can be text read at run time:
///
/// ```
/// # use kotev_ai::CloudRequest;
/// fn excerpt_from(document: &str) {
///     let excerpt = document.to_owned();
///     let _request = CloudRequest { system: "Classify.", excerpt: &excerpt, json_schema: "{}", max_tokens: 64 };
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CloudRequest<'a> {
    pub system: &'static str,
    /// The redacted excerpt exactly as the preview showed it.
    pub excerpt: &'a str,
    /// The JSON Schema the output must match.
    pub json_schema: &'static str,
    pub max_tokens: u32,
}

#[derive(Debug)]
pub struct CloudClient {
    provider: ModeBProvider,
    endpoint: Endpoint,
}

impl CloudClient {
    /// A client for the provider record in the organisation's policy. It sends to the record's
    /// `base_url` and asks for its `model`, and only once the contract was verified for them.
    /// The address must be https; plain http is accepted only on this PC.
    pub fn new(provider: &ModeBProvider, key: ApiKey, timeout: Duration) -> Result<Self, AiError> {
        let (base, _) = provider.verified_endpoint().ok_or(AiError::ProviderNotVerified)?;
        let url = base_url(base.as_str())?;
        if url.scheme() != "https" && !(url.scheme() == "http" && is_loopback(&url)) {
            return Err(AiError::NotHttps);
        }
        Ok(Self { provider: provider.clone(), endpoint: Endpoint::new(url, key, timeout)? })
    }

    /// Sends one request under `permit`, which the call spends, and returns the model's checked
    /// output. Before any byte leaves, it appends the send's row to `log`. It sends nothing, and
    /// appends no row, when the permit is for another provider record, out of date, or for
    /// another excerpt, or when the request is malformed.
    #[expect(clippy::needless_pass_by_value, reason = "taking the permit by value is what spends it")]
    pub fn send(
        &self,
        permit: SendPermit,
        request: &CloudRequest<'_>,
        log: &dyn ExternalSendLog,
        ids: &dyn IdGenerator,
        clock: &dyn Clock,
    ) -> PortResult<String> {
        if *permit.provider() != self.provider {
            return Err(denied("the permit is for another provider, address or model"));
        }
        let now = clock.now();
        if !permit.is_live_at(now) {
            return Err(denied("the permit is out of date"));
        }
        if excerpt_hash(request.excerpt) != *permit.excerpt_hash() {
            return Err(denied("the request is not the excerpt the user confirmed"));
        }
        let model = self.provider.model.as_ref().map(NonEmptyText::as_str);
        let chat = GenerationRequest {
            system: request.system.to_owned(),
            user: request.excerpt.to_owned(),
            json_schema: request.json_schema.to_owned(),
            max_tokens: request.max_tokens,
        };
        let (body, validator) = chat_body(&chat, model)?;
        log.append(ExternalSendRecord {
            send_id: ids.next(),
            tender_id: permit.tender_id(),
            provider: self.provider.name.as_str().to_owned(),
            excerpt_hash: permit.excerpt_hash().clone(),
            redactions: permit.redactions(),
            confirmed_by: permit.confirmed_by(),
            sent_at: now,
        })?;
        self.endpoint.post(CHAT_PATH, &body).and_then(|reply| checked_output(reply, &validator))
    }
}

const fn denied(context: &'static str) -> PortError {
    PortError::new(PortErrorKind::Denied, context)
}

/// The SHA-256 of an excerpt, the fingerprint a [`SendPermit`] carries.
pub fn excerpt_hash(excerpt: &str) -> Sha256Hex {
    Sha256Hex::from_digest(Sha256::digest(excerpt.as_bytes()).into())
}
