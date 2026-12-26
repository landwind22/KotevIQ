//! The HTTP edge shared by Mode A and Mode B: a bearer key that never shows, address checks, and
//! a JSON POST whose reply is bounded in time and size before anything parses it.

use std::fmt;
use std::io::Read;
use std::net::IpAddr;
use std::time::Duration;

use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use reqwest::blocking::Client;
use reqwest::redirect::Policy;
use reqwest::{StatusCode, Url};
use serde_json::Value;
use zeroize::Zeroizing;

use crate::AiError;

/// The largest reply body read from a model server.
pub(crate) const MAX_REPLY_BYTES: usize = 16 << 20;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// A bearer key: the per-session llama-server key, or a Mode B provider's key.
/// It never appears in `Debug` output or an error, and its memory is wiped when dropped.
pub struct ApiKey(Zeroizing<String>);

impl ApiKey {
    /// Accepts printable ASCII without spaces, which is what an HTTP header can carry.
    pub fn new(key: String) -> Result<Self, AiError> {
        let key = Zeroizing::new(key);
        if key.is_empty() || !key.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(AiError::MalformedKey);
        }
        Ok(Self(key))
    }

    /// The key itself, for the one place that must hand it on: the shell sets it as
    /// [`crate::API_KEY_ENV`] on the llama-server process. Never log or display it.
    pub fn expose_secret(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiKey(redacted)")
    }
}

/// True when the URL's host is an IP literal on this PC. A name such as `localhost` is refused:
/// a hosts file or DNS could point it elsewhere.
pub(crate) fn is_loopback(url: &Url) -> bool {
    url.host_str()
        .map(|host| host.trim_start_matches('[').trim_end_matches(']'))
        .and_then(|host| host.parse::<IpAddr>().ok())
        .is_some_and(|ip| ip.is_loopback())
}

/// Parses a base URL with no credentials, query or fragment, ending in `/`.
pub(crate) fn base_url(text: &str) -> Result<Url, AiError> {
    let mut url = Url::parse(text).map_err(|_| AiError::MalformedUrl)?;
    if !url.username().is_empty() || url.password().is_some() || url.query().is_some() || url.fragment().is_some() {
        return Err(AiError::MalformedUrl);
    }
    if !url.path().ends_with('/') {
        let path = format!("{}/", url.path());
        url.set_path(&path);
    }
    Ok(url)
}

#[derive(Debug)]
pub(crate) struct Endpoint {
    http: Client,
    base: Url,
    key: ApiKey,
}

impl Endpoint {
    pub(crate) fn new(base: Url, key: ApiKey, timeout: Duration) -> Result<Self, AiError> {
        // Another crate in the same binary can switch reqwest to rustls with no crypto provider
        // (cargo unifies features across the workspace), and reqwest then panics when it builds a
        // client. Installing the provider here makes this client work whatever else is linked.
        // A second install is refused and ignored.
        #[expect(
            deprecated,
            reason = "ring lacks PQ key exchange; kept while tauri-plugin-updater 2.14.1 enables rustls/ring to avoid adding aws-lc-rs (CMake)"
        )]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let http = Client::builder()
            // A proxy or a redirect could carry a request off this PC or to another host.
            // shortcut: Mode B ignores proxies too; add proxy support if a client's network needs one.
            .no_proxy()
            .redirect(Policy::none())
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(timeout)
            .build()
            .map_err(|_| AiError::Client)?;
        Ok(Self { http, base, key })
    }

    /// POSTs `body` as JSON to `path` under the base URL and parses the bounded reply as JSON.
    pub(crate) fn post(&self, path: &str, body: &Value) -> PortResult<Value> {
        let url = self.base.join(path).map_err(|_| unavailable("model server address is unusable"))?;
        let response = self
            .http
            .post(url)
            .bearer_auth(self.key.expose_secret())
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body.to_string())
            .send()
            .map_err(|error| {
                unavailable(if error.is_timeout() {
                    "model server did not answer in time"
                } else {
                    "model server is not reachable"
                })
            })?;
        match response.status() {
            status if status.is_success() => {}
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                return Err(PortError::new(PortErrorKind::Denied, "model server refused the key"));
            }
            StatusCode::BAD_REQUEST => {
                return Err(PortError::new(PortErrorKind::Invalid, "model server refused the request"));
            }
            _ => return Err(unavailable("model server returned an error")),
        }
        let mut bytes = Vec::new();
        let limit = u64::try_from(MAX_REPLY_BYTES).unwrap_or(u64::MAX).saturating_add(1);
        response.take(limit).read_to_end(&mut bytes).map_err(|_| unavailable("model server reply was cut off"))?;
        if bytes.len() > MAX_REPLY_BYTES {
            return Err(corrupt("model server reply is too large"));
        }
        serde_json::from_slice(&bytes).map_err(|_| corrupt("model server reply is not JSON"))
    }
}

pub(crate) const fn unavailable(context: &'static str) -> PortError {
    PortError::new(PortErrorKind::Unavailable, context)
}

pub(crate) const fn corrupt(context: &'static str) -> PortError {
    PortError::new(PortErrorKind::Corrupt, context)
}
