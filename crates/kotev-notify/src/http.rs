//! The blocking HTTP client the push and SMS gateway routes share, and how its failures map to
//! port errors. A reqwest error's text names the URL, so it is never formatted or logged.

use std::io::Read;
use std::time::Duration;

use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use reqwest::blocking::{Client, Response};
use reqwest::redirect::Policy;
use reqwest::{StatusCode, Url};

/// The most of a server reply this crate reads. Every reply it needs is a short JSON object.
const MAX_REPLY_BYTES: u64 = 64 * 1024;

pub(crate) fn client(timeout: Duration) -> PortResult<Client> {
    // reqwest is built without a crypto provider so the whole graph uses `ring`.
    // An error here only means a provider was already installed, which is what we want.
    let _ = rustls::crypto::ring::default_provider().install_default();
    Client::builder()
        .timeout(timeout)
        .connect_timeout(timeout)
        // A redirect could carry the Authorization header somewhere unexpected.
        .redirect(Policy::none())
        .build()
        .map_err(|_| PortError::new(PortErrorKind::Invalid, "http client could not be built"))
}

/// A server address from settings: http or https, no credentials, query or fragment in it.
pub(crate) fn base_url(text: &str, context: &'static str) -> PortResult<Url> {
    let invalid = PortError::new(PortErrorKind::Invalid, context);
    let url = Url::parse(text).map_err(|_| invalid)?;
    let clean = matches!(url.scheme(), "http" | "https")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none();
    if clean { Ok(url) } else { Err(invalid) }
}

/// `base` with `segments` appended to its path, each percent-encoded as one segment.
pub(crate) fn join(base: &Url, segments: &[&str]) -> PortResult<Url> {
    let mut url = base.clone();
    url.path_segments_mut()
        .map_err(|()| PortError::new(PortErrorKind::Invalid, "server address cannot take a path"))?
        .pop_if_empty()
        .extend(segments);
    Ok(url)
}

/// The reply body of a successful request, or the error its status maps to.
pub(crate) fn expect_success(sent: reqwest::Result<Response>, context: &'static str) -> PortResult<Vec<u8>> {
    let response = sent.map_err(|_| PortError::new(PortErrorKind::Unavailable, context))?;
    let status = response.status();
    if !status.is_success() {
        return Err(PortError::new(status_kind(status), context));
    }
    let mut body = Vec::new();
    response
        .take(MAX_REPLY_BYTES)
        .read_to_end(&mut body)
        .map_err(|_| PortError::new(PortErrorKind::Unavailable, context))?;
    Ok(body)
}

pub(crate) fn status_kind(status: StatusCode) -> PortErrorKind {
    match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => PortErrorKind::Denied,
        StatusCode::NOT_FOUND | StatusCode::GONE => PortErrorKind::NotFound,
        StatusCode::TOO_MANY_REQUESTS | StatusCode::REQUEST_TIMEOUT => PortErrorKind::Unavailable,
        s if s.is_client_error() => PortErrorKind::Invalid,
        _ => PortErrorKind::Unavailable,
    }
}

/// The one string field a provider returns as its reference, checked for length and characters.
pub(crate) fn reference(body: &[u8], context: &'static str) -> PortResult<String> {
    #[derive(serde::Deserialize)]
    struct Reply {
        id: String,
    }
    let corrupt = PortError::new(PortErrorKind::Corrupt, context);
    let reply: Reply = serde_json::from_slice(body).map_err(|_| corrupt)?;
    let plausible = (1..=64).contains(&reply.id.len())
        && reply.id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
    if plausible { Ok(reply.id) } else { Err(corrupt) }
}
