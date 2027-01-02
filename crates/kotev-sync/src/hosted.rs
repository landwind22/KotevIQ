//! The Phase 3 Work Pack: the hosted API, which stores ciphertext and object IDs only.
//!
//! Every request is signed by this device over `kotev_crypto::request::request_message`,
//! the one implementation the server checks against. [`HostedTransport`] needs the `hosted`
//! feature.
//!
//! # The contract
//!
//! | Request | Path under the base URL |
//! |---|---|
//! | an event | `/v1/workpacks/{workpack_id}/events/{event_id}` |
//! | a section file | `/v1/workpacks/{workpack_id}/objects/{version_id}` |
//! | a key grant | `/v1/workpacks/{workpack_id}/keys/{epoch}/{device_id}` or `.../keys/{epoch}/recovery` |
//! | a device directory | `/v1/workpacks/{workpack_id}/directory/{serial}` |
//! | offered passages | `/v1/workpacks/{workpack_id}/offers/{device_id}/{written_at}` |
//! | an alert address | `/v1/workpacks/{workpack_id}/alerts/{device_id}/{saved_at}` |
//! | standby PC choice | `/v1/workpacks/{workpack_id}/standby/pc/{updated_at}` |
//! | standby delivery credentials | `/v1/workpacks/{workpack_id}/standby/delivery/{device_id}/{updated_at}` |
//! | sealed reminder attempts | `/v1/workpacks/{workpack_id}/attempts/{device_id}/{updated_at}` |
//! | Authority decision trail | `/v1/workpacks/{workpack_id}/decisions/{device_id}/{written_at}` |
//! | taking out a key grant or standby delivery | `DELETE` its path with `?seen={SHA-256 of the bytes fetched}` |
//! | the index | `/v1/workpacks/{workpack_id}/index`, then `?after={cursor}` while `next` is not null |
//!
//! `PUT` answers 201 when stored, 200 when the same bytes were already there, 409 when other
//! bytes are, 413 when too large, 400 when malformed and 401 or 403 when not authorised. A 401 whose
//! challenge is `kotev_crypto::request::CLOCK_SKEW_CHALLENGE` is about the clock of this PC alone. `GET`
//! answers 200 with the bytes, or 404. `DELETE` answers 204 whether or not the object was still
//! there, and 403 when this device may not take it out: a device may take out its own grant, and the
//! Authority's device also that of the recovery kit, that of a device the Work Pack does not list,
//! and any standby delivery credentials object.

use kotev_app::ports::{PortError, PortErrorKind};

#[cfg(feature = "hosted")]
pub use client::HostedTransport;

/// The signing time is too far from the server's clock (401 with its own challenge). Nothing else is known to be
/// wrong with this device.
pub const CLOCK_OFF: PortError =
    PortError::new(PortErrorKind::Denied, "this pc's clock is too far from the work pack server's");

/// The device that signs the request, as a hyphenated lowercase UUID.
pub const DEVICE_HEADER: &str = "X-Kotev-Device";
/// The signing time in UTC epoch milliseconds, in decimal.
pub const TIMESTAMP_HEADER: &str = "X-Kotev-Timestamp";
/// The SHA-256 of the body as 64 lowercase hex characters. The server checks the signature with
/// it before it reads the body.
pub const CONTENT_SHA256_HEADER: &str = "X-Kotev-Content-Sha256";
/// Base64 (standard alphabet, padded) of the 64-byte Ed25519 signature over the request message.
pub const SIGNATURE_HEADER: &str = "X-Kotev-Signature";

/// The blocking HTTP client and the refusals it maps the contract's status codes to.
#[cfg(feature = "hosted")]
pub mod client {
    use std::io::Read as _;
    use std::net::IpAddr;
    use std::sync::Arc;
    use std::time::Duration;

    use kotev_app::ports::{
        Clock, Digest as _, ObjectKind, ObjectName, PortError, PortErrorKind, PortResult, Transport,
    };
    use kotev_crypto::request::{CLOCK_SKEW_CHALLENGE, request_message_for};
    use kotev_crypto::{DeviceIdentity, Sha256Digest};
    use kotev_domain::ids::WorkpackId;
    use reqwest::blocking::{Client, Response};
    use reqwest::header::WWW_AUTHENTICATE;
    use reqwest::redirect::Policy;
    use reqwest::{Method, StatusCode, Url};
    use serde::Deserialize;

    use super::{CLOCK_OFF, CONTENT_SHA256_HEADER, DEVICE_HEADER, SIGNATURE_HEADER, TIMESTAMP_HEADER};
    use crate::max_bytes;

    /// The largest index page this client reads.
    const MAX_INDEX_PAGE_BYTES: usize = 4 * 1024 * 1024;
    /// The most index pages one listing follows. A server that keeps answering with a cursor
    /// would otherwise hold the client for ever.
    const MAX_INDEX_PAGES: usize = 10_000;
    /// Bytes a second of the slowest link on which a large upload still succeeds. The server
    /// gives an upload the same time.
    const SLOWEST_UPLOAD: usize = 64 * 1024;

    /// The base URL is not https, or http on a loopback address, or it carries credentials, a
    /// query or a fragment.
    pub const BAD_BASE_URL: PortError = PortError::new(PortErrorKind::Invalid, "work pack server address");
    /// The HTTP client could not be built.
    pub const CLIENT_UNAVAILABLE: PortError = PortError::new(PortErrorKind::Invalid, "http client could not be built");
    /// The server did not answer, answered with a server error, or redirected.
    pub const SERVER_UNAVAILABLE: PortError =
        PortError::new(PortErrorKind::Unavailable, "work pack server unavailable");
    /// The server holds other bytes under this name (409).
    pub const SERVER_CONFLICT: PortError =
        PortError::new(PortErrorKind::Conflict, "work pack server holds other bytes");
    /// The server refused the upload as too large (413), or its reply is larger than this client reads.
    pub const TOO_LARGE: PortError = crate::folder::OBJECT_TOO_LARGE;
    /// The server refused the request as malformed (400) or with another client error.
    pub const REFUSED: PortError = PortError::new(PortErrorKind::Invalid, "work pack server refused the request");
    /// The server does not accept this device's signature (401 or 403).
    pub const NOT_AUTHORISED: PortError = PortError::new(PortErrorKind::Denied, "work pack server refused this device");
    /// The server holds nothing under this name (404).
    pub const NOT_ON_SERVER: PortError = PortError::new(PortErrorKind::NotFound, "object not on the work pack server");
    /// The index is not the JSON the contract describes, or it never ends.
    pub const BAD_INDEX: PortError = PortError::new(PortErrorKind::Corrupt, "work pack index");

    /// A Work Pack on the hosted API. Every request is signed by this device's Ed25519 key.
    pub struct HostedTransport {
        base: Url,
        client: Client,
        identity: Arc<DeviceIdentity>,
        clock: Arc<dyn Clock>,
        timeout: Duration,
    }

    impl std::fmt::Debug for HostedTransport {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("HostedTransport").field("device_id", &self.identity.device_id()).finish_non_exhaustive()
        }
    }

    #[derive(Deserialize)]
    struct IndexPage {
        items: Vec<IndexItem>,
        next: Option<String>,
    }

    /// Only the name is used. Size and storage time are the server's business.
    #[derive(Deserialize)]
    struct IndexItem {
        name: String,
    }

    fn build_client(timeout: Duration) -> PortResult<Client> {
        // reqwest is built without a crypto provider so the whole graph uses `ring`.
        // An error here only means a provider was already installed.
        #[expect(
            deprecated,
            reason = "ring lacks PQ key exchange; kept while tauri-plugin-updater 2.14.1 enables rustls/ring to avoid adding aws-lc-rs (CMake)"
        )]
        let _ = rustls::crypto::ring::default_provider().install_default();
        Client::builder()
            .timeout(timeout)
            .connect_timeout(timeout)
            // A redirect would send a signed request or notice fetch to an address nobody configured.
            .redirect(Policy::none())
            .build()
            .map_err(|_| CLIENT_UNAVAILABLE)
    }

    impl HostedTransport {
        /// `base_url` is the API root, such as `https://workpack.example.org`. It must be
        /// https, except on a loopback address. `identity` is this PC, whose public part the
        /// server has registered. `timeout` bounds the connection, the wait for each answer and each
        /// read of it. An upload gets one more second for every 64 KiB.
        pub fn new(
            base_url: &str,
            identity: Arc<DeviceIdentity>,
            clock: Arc<dyn Clock>,
            timeout: Duration,
        ) -> PortResult<Self> {
            Ok(Self { base: base_url_of(base_url)?, client: build_client(timeout)?, identity, clock, timeout })
        }

        fn url(&self, workpack_id: WorkpackId, tail: &[&str]) -> PortResult<Url> {
            let mut url = self.base.clone();
            let workpack = workpack_id.to_string();
            url.path_segments_mut()
                .map_err(|()| BAD_BASE_URL)?
                .pop_if_empty()
                .extend(["v1", "workpacks", workpack.as_str()])
                .extend(tail);
            Ok(url)
        }

        fn object_url(&self, workpack_id: WorkpackId, name: &ObjectName) -> PortResult<Url> {
            match name.kind().ok_or(REFUSED)? {
                ObjectKind::Event(event_id) => self.url(workpack_id, &["events", &event_id.to_string()]),
                ObjectKind::SectionVersion(version_id) => self.url(workpack_id, &["objects", &version_id.to_string()]),
                ObjectKind::KeyGrant { epoch, device_id } => {
                    self.url(workpack_id, &["keys", &epoch.to_string(), &device_id.to_string()])
                }
                ObjectKind::RecoveryGrant { epoch } => self.url(workpack_id, &["keys", &epoch.to_string(), "recovery"]),
                ObjectKind::Directory { serial } => self.url(workpack_id, &["directory", &serial.to_string()]),
                ObjectKind::Offers { device_id, written_at } => {
                    self.url(workpack_id, &["offers", &device_id.to_string(), &written_at.to_string()])
                }
                ObjectKind::AlertAddress { device_id, saved_at } => {
                    self.url(workpack_id, &["alerts", &device_id.to_string(), &saved_at.to_string()])
                }
                ObjectKind::StandbyPc { updated_at } => {
                    self.url(workpack_id, &["standby", "pc", &updated_at.to_string()])
                }
                ObjectKind::StandbyDelivery { device_id, updated_at } => {
                    self.url(workpack_id, &["standby", "delivery", &device_id.to_string(), &updated_at.to_string()])
                }
                ObjectKind::ReminderAttempts { device_id, updated_at } => {
                    self.url(workpack_id, &["attempts", &device_id.to_string(), &updated_at.to_string()])
                }
                ObjectKind::DecisionTrail { device_id, written_at } => {
                    self.url(workpack_id, &["decisions", &device_id.to_string(), &written_at.to_string()])
                }
            }
        }

        fn send(&self, method: Method, url: Url, body: &[u8]) -> PortResult<Response> {
            let path_and_query = match url.query() {
                Some(query) => format!("{}?{query}", url.path()),
                None => url.path().to_owned(),
            };
            let (timestamp, device_id) = (self.clock.now(), self.identity.device_id());
            let sha256 = Sha256Digest.sha256(body);
            let message = request_message_for(method.as_str(), &path_and_query, &sha256, timestamp, device_id);
            let upload_time = Duration::from_secs(u64::try_from(body.len() / SLOWEST_UPLOAD).unwrap_or(u64::MAX));
            let carries_body = method == Method::PUT;
            let request = self
                .client
                .request(method, url)
                .header(DEVICE_HEADER, device_id.to_string())
                .header(TIMESTAMP_HEADER, timestamp.get().to_string())
                .header(CONTENT_SHA256_HEADER, sha256.as_str())
                .header(SIGNATURE_HEADER, String::from(self.identity.sign(&message)));
            let request = if carries_body {
                // Not for a download: a time set here ends the whole reply, and the one of the client ends one read of it.
                let request = request.timeout(self.timeout.saturating_add(upload_time));
                request.header("Content-Type", "application/octet-stream").body(body.to_vec())
            } else {
                request
            };
            // A reqwest error's text names the URL, so it is mapped and never formatted.
            request.send().map_err(|_| SERVER_UNAVAILABLE)
        }

        fn get_bounded(&self, url: Url, limit: usize) -> PortResult<Vec<u8>> {
            let response = self.send(Method::GET, url, &[])?;
            read_bounded(response, limit)
        }
    }

    fn read_bounded(response: Response, limit: usize) -> PortResult<Vec<u8>> {
        if response.status() != StatusCode::OK {
            return Err(refusal(&response));
        }
        let limit_u64 = u64::try_from(limit).unwrap_or(u64::MAX);
        if response.content_length().is_some_and(|length| length > limit_u64) {
            return Err(TOO_LARGE);
        }
        let mut bytes = Vec::new();
        response.take(limit_u64.saturating_add(1)).read_to_end(&mut bytes).map_err(|_| SERVER_UNAVAILABLE)?;
        if bytes.len() > limit { Err(TOO_LARGE) } else { Ok(bytes) }
    }

    /// Fetches raw bytes (HTTPS, or HTTP on a loopback IP) without `X-Kotev-*` headers or redirects, bounded by `max_bytes`. Callers must verify any signature.
    pub fn fetch_signed_notice(url: &str, max_bytes: usize, timeout: Duration) -> PortResult<Vec<u8>> {
        let parsed = base_url_of(url)?;
        let client = build_client(timeout)?;
        let response = client.get(parsed).send().map_err(|_| SERVER_UNAVAILABLE)?;
        read_bounded(response, max_bytes)
    }

    impl Transport for HostedTransport {
        fn put(&self, workpack_id: WorkpackId, name: &ObjectName, bytes: &[u8]) -> PortResult<()> {
            let response = self.send(Method::PUT, self.object_url(workpack_id, name)?, bytes)?;
            match response.status() {
                StatusCode::CREATED | StatusCode::OK => Ok(()),
                _ => Err(refusal(&response)),
            }
        }

        fn list(&self, workpack_id: WorkpackId) -> PortResult<Vec<ObjectName>> {
            let mut names = Vec::new();
            let mut cursor: Option<String> = None;
            for _ in 0..MAX_INDEX_PAGES {
                let mut url = self.url(workpack_id, &["index"])?;
                if let Some(after) = &cursor {
                    url.query_pairs_mut().append_pair("after", after);
                }
                let page: IndexPage =
                    serde_json::from_slice(&self.get_bounded(url, MAX_INDEX_PAGE_BYTES)?).map_err(|_| BAD_INDEX)?;
                // A name of any other shape is not ours and is ignored, as in a shared folder.
                names.extend(page.items.iter().filter_map(|item| ObjectName::parse(&item.name)));
                cursor = page.next;
                if cursor.is_none() {
                    names.sort();
                    names.dedup();
                    return Ok(names);
                }
            }
            Err(BAD_INDEX)
        }

        fn get(&self, workpack_id: WorkpackId, name: &ObjectName) -> PortResult<Vec<u8>> {
            self.get_bounded(self.object_url(workpack_id, name)?, max_bytes(name))
        }

        fn set_aside(&self, workpack_id: WorkpackId, name: &ObjectName, seen: &[u8]) -> PortResult<()> {
            let mut url = self.object_url(workpack_id, name)?;
            url.query_pairs_mut().append_pair("seen", Sha256Digest.sha256(seen).as_str());
            let response = self.send(Method::DELETE, url, &[])?;
            if response.status() == StatusCode::NO_CONTENT { Ok(()) } else { Err(refusal(&response)) }
        }

        /// The server keeps no copy of what it sets aside.
        fn destroy(&self, workpack_id: WorkpackId, name: &ObjectName, seen: &[u8]) -> PortResult<()> {
            self.set_aside(workpack_id, name, seen)
        }
    }

    fn refusal(response: &Response) -> PortError {
        let is_challenged_with =
            |challenge: &str| response.headers().get(WWW_AUTHENTICATE).is_some_and(|value| value == challenge);
        match response.status() {
            StatusCode::UNAUTHORIZED if is_challenged_with(CLOCK_SKEW_CHALLENGE) => CLOCK_OFF,
            StatusCode::CONFLICT => SERVER_CONFLICT,
            StatusCode::PAYLOAD_TOO_LARGE => TOO_LARGE,
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => NOT_AUTHORISED,
            StatusCode::NOT_FOUND => NOT_ON_SERVER,
            StatusCode::TOO_MANY_REQUESTS | StatusCode::REQUEST_TIMEOUT => SERVER_UNAVAILABLE,
            status if status.is_client_error() => REFUSED,
            _ => SERVER_UNAVAILABLE,
        }
    }

    /// https, or plain http only to a loopback IP address. A host name such as `localhost`
    /// can resolve anywhere, so it does not count as loopback.
    fn base_url_of(text: &str) -> PortResult<Url> {
        let url = Url::parse(text).map_err(|_| BAD_BASE_URL)?;
        let loopback = url
            .host_str()
            .map(|host| host.trim_start_matches('[').trim_end_matches(']'))
            .and_then(|host| host.parse::<IpAddr>().ok())
            .is_some_and(|ip| ip.is_loopback());
        let secure = url.scheme() == "https" || (url.scheme() == "http" && loopback);
        let clean = url.has_host()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none();
        if secure && clean { Ok(url) } else { Err(BAD_BASE_URL) }
    }
}
