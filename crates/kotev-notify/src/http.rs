//! The blocking HTTP client the push and SMS gateway routes share, and how its failures map to
//! port errors. A reqwest error's text names the URL, so it is never formatted or logged.

use std::io::Read;
use std::net::IpAddr;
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
    #[expect(
        deprecated,
        reason = "ring lacks PQ key exchange; kept while tauri-plugin-updater 2.14.1 enables rustls/ring to avoid adding aws-lc-rs (CMake)"
    )]
    let _ = rustls::crypto::ring::default_provider().install_default();
    Client::builder()
        .timeout(timeout)
        .connect_timeout(timeout)
        // A proxy from the environment or the OS would receive the gateway's password, a phone
        // number and a tender title, in clear over plain http.
        // shortcut: no proxy support at all; add an explicit one if an office network needs it.
        .no_proxy()
        // A redirect could carry the Authorization header somewhere unexpected.
        .redirect(Policy::none())
        .build()
        .map_err(|_| PortError::new(PortErrorKind::Invalid, "http client could not be built"))
}

/// A server address from settings: https to any host, or plain http to a server on this PC or
/// the office network. No credentials, query or fragment in it.
pub(crate) fn base_url(text: &str, context: &'static str) -> PortResult<Url> {
    let invalid = PortError::new(PortErrorKind::Invalid, context);
    let url = Url::parse(text).map_err(|_| invalid)?;
    let clean = matches!(url.scheme(), "http" | "https")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none();
    if !clean {
        return Err(invalid);
    }
    if url.scheme() == "http" && !on_this_pc_or_office_network(&url) {
        return Err(PortError::new(
            PortErrorKind::Denied,
            "plain http is allowed only to this PC or the office network",
        ));
    }
    Ok(url)
}

/// True when the host is an IP literal that is loopback, or private (10/8, 172.16/12,
/// 192.168/16, or IPv6 unique local `fc00::/7`), the ranges an office LAN uses. A name is refused:
/// DNS or a hosts file decides where it points, and on a laptop away from the office it can
/// resolve to a public address. Link-local and carrier-grade NAT ranges are not an office LAN.
fn on_this_pc_or_office_network(url: &Url) -> bool {
    url.host_str()
        .map(|host| host.trim_start_matches('[').trim_end_matches(']'))
        .and_then(|host| host.parse::<IpAddr>().ok())
        .is_some_and(|ip| match ip {
            IpAddr::V4(ip) => ip.is_loopback() || ip.is_private(),
            IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local(),
        })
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
