//! Production Sia decentralized blob client targeting Sia's `S3d` / `renterd` S3-compatible
//! gateway behind [`crate::sia_store::SiaStore`] (ADR-0056).
//!
//! Speaks path-style S3 HTTP(S) signed with AWS Signature Version 4 (`AWS4-HMAC-SHA256`) over
//! `reqwest` + `rustls` (`ring`). Enforces HTTPS off loopback, disables ambient proxies, uses
//! CSPRNG object IDs, retries transient `429`/`5xx` failures with bounded backoff, and switches
//! to S3 multipart upload above 16 MiB.

use std::fmt;
use std::io::{ErrorKind, Read as _};
use std::net::IpAddr;
use std::sync::Once;
use std::time::Duration;

use jiff::Timestamp;
use kotev_crypto::digest;
use kotev_domain::tender::Sha256Hex;
use reqwest::StatusCode;
use reqwest::blocking::Client;
use sha2::{Digest as _, Sha256};
use url::{Host, Url};
use zeroize::Zeroizing;

use crate::sia_store::{SiaBlobClient, SiaConfig, SiaObjectRef};
use crate::store::StoreError;

const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
const DEFAULT_REGION: &str = "us-east-1";
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);
const MULTIPART_THRESHOLD_BYTES: usize = 16 * 1024 * 1024;
const MULTIPART_PART_BYTES: usize = 16 * 1024 * 1024;
const MAX_RETRIES: u32 = 3;
const RETRY_BASE_MS: u64 = 150;

static TLS_PROVIDER: Once = Once::new();

fn install_tls() {
    TLS_PROVIDER.call_once(|| {
        #[expect(
            deprecated,
            reason = "ring lacks PQ key exchange; workspace keeps one TLS provider while desktop tauri-plugin-updater 2.14.1 enables rustls/ring"
        )]
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

/// Configuration for connecting [`SiaStore`](crate::sia_store::SiaStore) to a Sia `S3d` or
/// `renterd` S3-compatible gateway (ADR-0056).
#[derive(Clone)]
pub struct SiaS3dConfig {
    /// Base URL of the Sia `S3d` / `renterd` S3 gateway (e.g. `https://s3d.sia.internal` or `http://127.0.0.1:9980`).
    pub endpoint: String,
    /// Bucket name on the Sia gateway (e.g. `koteviq-workpacks`).
    pub bucket: String,
    /// Signing region for AWS `SigV4` (defaults to `us-east-1`).
    pub region: String,
    /// Optional object key prefix (e.g. `workpacks/`).
    pub prefix: String,
    /// S3 access key configured on `S3d` / `renterd` (zeroized on drop).
    pub access_key: Zeroizing<String>,
    /// S3 secret key configured on `S3d` / `renterd` (zeroized on drop).
    pub secret_key: Zeroizing<String>,
    /// Per-request HTTP timeout.
    pub timeout: Duration,
    /// Explicit opt-in for plaintext `http://` to non-loopback lab hosts (`KOTEV_SIA_ALLOW_INSECURE_HTTP=1`).
    pub allow_insecure_http: bool,
    /// Sia erasure-coding / packed-slab metadata recorded in object descriptors.
    pub sia_config: SiaConfig,
}

impl fmt::Debug for SiaS3dConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SiaS3dConfig")
            .field("endpoint", &self.endpoint)
            .field("bucket", &self.bucket)
            .field("region", &self.region)
            .field("prefix", &self.prefix)
            .field("access_key", &"<redacted>")
            .field("secret_key", &"<redacted>")
            .field("timeout", &self.timeout)
            .field("allow_insecure_http", &self.allow_insecure_http)
            .field("sia_config", &self.sia_config)
            .finish()
    }
}

impl SiaS3dConfig {
    /// Reads Sia `S3d` / `renterd` gateway settings from environment variables:
    /// `KOTEV_SIA_ENDPOINT`, `KOTEV_SIA_BUCKET`, `KOTEV_SIA_ACCESS_KEY`, `KOTEV_SIA_SECRET_KEY`,
    /// plus optional `KOTEV_SIA_REGION`, `KOTEV_SIA_PREFIX`, and `KOTEV_SIA_ALLOW_INSECURE_HTTP`.
    pub fn from_env() -> Result<Self, &'static str> {
        let req_env = |name: &'static str| {
            std::env::var(name).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty()).ok_or(name)
        };
        let allow_insecure_http =
            std::env::var("KOTEV_SIA_ALLOW_INSECURE_HTTP").is_ok_and(|v| matches!(v.trim(), "1" | "true" | "TRUE"));
        Ok(Self {
            endpoint: req_env("KOTEV_SIA_ENDPOINT")?,
            bucket: req_env("KOTEV_SIA_BUCKET")?,
            region: std::env::var("KOTEV_SIA_REGION")
                .ok()
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| DEFAULT_REGION.to_owned()),
            prefix: std::env::var("KOTEV_SIA_PREFIX").unwrap_or_default().trim_matches('/').to_owned(),
            access_key: Zeroizing::new(req_env("KOTEV_SIA_ACCESS_KEY")?),
            secret_key: Zeroizing::new(req_env("KOTEV_SIA_SECRET_KEY")?),
            timeout: DEFAULT_TIMEOUT,
            allow_insecure_http,
            sia_config: SiaConfig::default(),
        })
    }
}

/// Live HTTP(S) [`SiaBlobClient`] speaking AWS `SigV4` path-style S3 to a Sia `S3d` or `renterd`
/// gateway.
pub struct SiaS3dClient {
    config: SiaS3dConfig,
    base_url: String,
    host_header: String,
    http: Client,
    multipart_threshold: usize,
    multipart_part_size: usize,
}

impl fmt::Debug for SiaS3dClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SiaS3dClient")
            .field("endpoint", &self.base_url)
            .field("bucket", &self.config.bucket)
            .field("region", &self.config.region)
            .finish_non_exhaustive()
    }
}

impl SiaS3dClient {
    /// Builds a new Sia `S3d` gateway client after validating URL scheme, loopback/TLS policy,
    /// credentials, bucket name, and prefix.
    pub fn new(config: SiaS3dConfig) -> Result<Self, StoreError> {
        install_tls();
        if config.access_key.trim().is_empty() || config.secret_key.trim().is_empty() {
            return Err(StoreError(ErrorKind::InvalidInput));
        }
        let (base_url, host_header) = parse_and_validate_endpoint(&config.endpoint, config.allow_insecure_http)
            .ok_or(StoreError(ErrorKind::InvalidInput))?;
        if config.bucket.is_empty()
            || config.bucket.contains('/')
            || config.bucket.contains("..")
            || config.bucket.bytes().any(|b| b.is_ascii_control() || b == b' ')
        {
            return Err(StoreError(ErrorKind::InvalidInput));
        }
        let trimmed_prefix = config.prefix.trim_matches('/');
        if !trimmed_prefix.is_empty()
            && trimmed_prefix.split('/').any(|seg| {
                seg.is_empty() || seg == "." || seg == ".." || seg.bytes().any(|b| b.is_ascii_control() || b == b' ')
            })
        {
            return Err(StoreError(ErrorKind::InvalidInput));
        }
        let http = Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(10))
            .timeout(config.timeout)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| StoreError(ErrorKind::Other))?;
        Ok(Self {
            config,
            base_url,
            host_header,
            http,
            multipart_threshold: MULTIPART_THRESHOLD_BYTES,
            multipart_part_size: MULTIPART_PART_BYTES,
        })
    }

    #[cfg(test)]
    fn with_multipart_limits(mut self, threshold: usize, part_size: usize) -> Self {
        self.multipart_threshold = threshold.max(1);
        self.multipart_part_size = part_size.max(1);
        self
    }

    fn raw_object_path(&self, id: &Sha256Hex) -> String {
        let prefix = self.config.prefix.trim_matches('/');
        if prefix.is_empty() {
            format!("/{}/{}", self.config.bucket, id.as_str())
        } else {
            format!("/{}/{prefix}/{}", self.config.bucket, id.as_str())
        }
    }

    fn object_url(&self, raw_path: &str, canonical_query: &str) -> String {
        let encoded = encode_uri_path(raw_path);
        if canonical_query.is_empty() {
            format!("{}{encoded}", self.base_url)
        } else {
            format!("{}{encoded}?{canonical_query}", self.base_url)
        }
    }

    fn sign_headers(
        &self,
        method: &str,
        raw_path: &str,
        canonical_query: &str,
        payload_sha256: &str,
    ) -> (String, String) {
        let now = Timestamp::now();
        let amz_date = now.strftime("%Y%m%dT%H%M%SZ").to_string();
        let auth = sigv4_authorization(&SigV4Request {
            access_key: self.config.access_key.as_str(),
            secret_key: self.config.secret_key.as_str(),
            region: &self.config.region,
            method,
            canonical_uri: raw_path,
            canonical_query,
            host: &self.host_header,
            extra_headers: &[],
            payload_sha256,
            amz_date: &amz_date,
        });
        (amz_date, auth)
    }

    fn send_with_retry<F>(mut make_req: F) -> Result<reqwest::blocking::Response, StoreError>
    where
        F: FnMut() -> reqwest::blocking::RequestBuilder,
    {
        let mut attempt = 0u32;
        loop {
            match make_req().send() {
                Ok(resp) if resp.status().is_success() || resp.status() == StatusCode::NOT_FOUND => return Ok(resp),
                Ok(resp) if is_retryable_status(resp.status()) && attempt < MAX_RETRIES => {
                    backoff_sleep(attempt);
                    attempt += 1;
                }
                Ok(resp) => return Err(map_http_status(resp.status())),
                Err(err) if is_retryable_error(&err) && attempt < MAX_RETRIES => {
                    backoff_sleep(attempt);
                    attempt += 1;
                }
                Err(err) => return Err(map_reqwest_error(&err)),
            }
        }
    }

    fn upload_single(&self, path: &str, bytes: &[u8], content_sha256: &Sha256Hex) -> Result<(), StoreError> {
        let url = self.object_url(path, "");
        let resp = Self::send_with_retry(|| {
            let (amz_date, authorization) = self.sign_headers("PUT", path, "", content_sha256.as_str());
            self.http
                .put(&url)
                .header("content-type", "application/octet-stream")
                .header("x-amz-content-sha256", content_sha256.as_str())
                .header("x-amz-date", &amz_date)
                .header("authorization", &authorization)
                .body(bytes.to_vec())
        })?;
        if resp.status().is_success() { Ok(()) } else { Err(map_http_status(resp.status())) }
    }

    fn upload_multipart(&self, path: &str, bytes: &[u8]) -> Result<(), StoreError> {
        let init_query = "uploads=";
        let init_url = self.object_url(path, init_query);
        let init_resp = Self::send_with_retry(|| {
            let (amz_date, authorization) = self.sign_headers("POST", path, init_query, EMPTY_SHA256);
            self.http
                .post(&init_url)
                .header("x-amz-content-sha256", EMPTY_SHA256)
                .header("x-amz-date", &amz_date)
                .header("authorization", &authorization)
        })?;
        if !init_resp.status().is_success() {
            return Err(map_http_status(init_resp.status()));
        }
        let init_xml = init_resp.text().map_err(|_| StoreError(ErrorKind::InvalidData))?;
        let upload_id = extract_xml_tag(&init_xml, "UploadId").ok_or(StoreError(ErrorKind::InvalidData))?;
        let encoded_upload_id = encode_uri_component(&upload_id);

        let mut etags: Vec<(usize, String)> = Vec::new();
        for (idx, chunk) in bytes.chunks(self.multipart_part_size).enumerate() {
            let part_number = idx + 1;
            let part_sha = hex::encode(digest::sha256(chunk));
            let query = format!("partNumber={part_number}&uploadId={encoded_upload_id}");
            let url = self.object_url(path, &query);
            let res = Self::send_with_retry(|| {
                let (amz_date, authorization) = self.sign_headers("PUT", path, &query, &part_sha);
                self.http
                    .put(&url)
                    .header("x-amz-content-sha256", &part_sha)
                    .header("x-amz-date", &amz_date)
                    .header("authorization", &authorization)
                    .body(chunk.to_vec())
            });
            match res {
                Ok(resp) if resp.status().is_success() => {
                    let etag = resp
                        .headers()
                        .get("etag")
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_owned)
                        .ok_or(StoreError(ErrorKind::InvalidData))?;
                    etags.push((part_number, etag));
                }
                Ok(resp) => {
                    self.abort_multipart(path, &encoded_upload_id);
                    return Err(map_http_status(resp.status()));
                }
                Err(err) => {
                    self.abort_multipart(path, &encoded_upload_id);
                    return Err(err);
                }
            }
        }

        let mut complete_xml = String::from("<CompleteMultipartUpload>");
        for (part_number, etag) in &etags {
            complete_xml.push_str("<Part><PartNumber>");
            complete_xml.push_str(&part_number.to_string());
            complete_xml.push_str("</PartNumber><ETag>");
            complete_xml.push_str(etag);
            complete_xml.push_str("</ETag></Part>");
        }
        complete_xml.push_str("</CompleteMultipartUpload>");
        let complete_sha = hex::encode(digest::sha256(complete_xml.as_bytes()));
        let complete_query = format!("uploadId={encoded_upload_id}");
        let complete_url = self.object_url(path, &complete_query);
        let resp = Self::send_with_retry(|| {
            let (amz_date, authorization) = self.sign_headers("POST", path, &complete_query, &complete_sha);
            self.http
                .post(&complete_url)
                .header("content-type", "application/xml")
                .header("x-amz-content-sha256", &complete_sha)
                .header("x-amz-date", &amz_date)
                .header("authorization", &authorization)
                .body(complete_xml.clone())
        });
        match resp {
            Ok(r) if r.status().is_success() => Ok(()),
            Ok(r) => {
                self.abort_multipart(path, &encoded_upload_id);
                Err(map_http_status(r.status()))
            }
            Err(err) => {
                self.abort_multipart(path, &encoded_upload_id);
                Err(err)
            }
        }
    }

    fn abort_multipart(&self, path: &str, encoded_upload_id: &str) {
        let query = format!("uploadId={encoded_upload_id}");
        let url = self.object_url(path, &query);
        let (amz_date, authorization) = self.sign_headers("DELETE", path, &query, EMPTY_SHA256);
        let _ = self
            .http
            .delete(&url)
            .header("x-amz-content-sha256", EMPTY_SHA256)
            .header("x-amz-date", &amz_date)
            .header("authorization", &authorization)
            .send();
    }
}

impl SiaBlobClient for SiaS3dClient {
    fn upload_and_pin_with_sha256(&self, bytes: &[u8], content_sha256: &Sha256Hex) -> Result<SiaObjectRef, StoreError> {
        let mut rand_id = [0u8; 32];
        getrandom::fill(&mut rand_id).map_err(|_| StoreError(ErrorKind::Other))?;
        let id = Sha256Hex::from_digest(rand_id);

        let path = self.raw_object_path(&id);
        if bytes.len() > self.multipart_threshold {
            self.upload_multipart(&path, bytes)?;
        } else {
            self.upload_single(&path, bytes, content_sha256)?;
        }

        let descriptor = serde_json::to_vec(&(
            "sia-s3d-v1",
            self.config.bucket.as_str(),
            self.config.sia_config.data_shards,
            self.config.sia_config.parity_shards,
        ))
        .map_err(|_| StoreError(ErrorKind::InvalidData))?;
        Ok(SiaObjectRef {
            id,
            size: u64::try_from(bytes.len()).unwrap_or(u64::MAX),
            content_sha256: content_sha256.clone(),
            descriptor,
        })
    }

    fn upload_and_pin(&self, bytes: &[u8]) -> Result<SiaObjectRef, StoreError> {
        let content_sha256 = Sha256Hex::from_digest(digest::sha256(bytes));
        self.upload_and_pin_with_sha256(bytes, &content_sha256)
    }

    fn download(&self, object: &SiaObjectRef) -> Result<Vec<u8>, StoreError> {
        let path = self.raw_object_path(&object.id);
        let url = self.object_url(&path, "");
        let response = Self::send_with_retry(|| {
            let (amz_date, authorization) = self.sign_headers("GET", &path, "", EMPTY_SHA256);
            self.http
                .get(&url)
                .header("x-amz-content-sha256", EMPTY_SHA256)
                .header("x-amz-date", &amz_date)
                .header("authorization", &authorization)
        })?;
        if !response.status().is_success() {
            return Err(map_http_status(response.status()));
        }
        let max_bytes = object.size.saturating_add(1);
        let prealloc = usize::try_from(object.size).unwrap_or(0).min(128 * 1024 * 1024);
        let mut bytes = Vec::with_capacity(prealloc);
        response.take(max_bytes).read_to_end(&mut bytes).map_err(|_| StoreError(ErrorKind::UnexpectedEof))?;
        if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > object.size {
            return Err(StoreError(ErrorKind::InvalidData));
        }
        Ok(bytes)
    }

    fn delete(&self, object: &SiaObjectRef) -> Result<(), StoreError> {
        let path = self.raw_object_path(&object.id);
        let url = self.object_url(&path, "");
        let response = Self::send_with_retry(|| {
            let (amz_date, authorization) = self.sign_headers("DELETE", &path, "", EMPTY_SHA256);
            self.http
                .delete(&url)
                .header("x-amz-content-sha256", EMPTY_SHA256)
                .header("x-amz-date", &amz_date)
                .header("authorization", &authorization)
        })?;
        if response.status().is_success() || response.status() == StatusCode::NOT_FOUND {
            Ok(())
        } else {
            Err(map_http_status(response.status()))
        }
    }
}

fn is_retryable_status(status: StatusCode) -> bool {
    matches!(
        status,
        StatusCode::TOO_MANY_REQUESTS
            | StatusCode::INTERNAL_SERVER_ERROR
            | StatusCode::BAD_GATEWAY
            | StatusCode::SERVICE_UNAVAILABLE
            | StatusCode::GATEWAY_TIMEOUT
    )
}

fn is_retryable_error(err: &reqwest::Error) -> bool {
    err.is_timeout() || err.is_connect() || err.is_body() || err.is_request()
}

fn backoff_sleep(attempt: u32) {
    let shift = attempt.min(6);
    let base = RETRY_BASE_MS.saturating_mul(1u64 << shift);
    let mut jitter_buf = [0u8; 1];
    let _ = getrandom::fill(&mut jitter_buf);
    let jitter = u64::from(jitter_buf[0]) % 75;
    std::thread::sleep(Duration::from_millis(base.saturating_add(jitter)));
}

fn map_reqwest_error(err: &reqwest::Error) -> StoreError {
    if err.is_timeout() {
        StoreError(ErrorKind::TimedOut)
    } else if err.is_connect() {
        StoreError(ErrorKind::ConnectionRefused)
    } else {
        StoreError(ErrorKind::Other)
    }
}

fn map_http_status(status: StatusCode) -> StoreError {
    match status {
        StatusCode::NOT_FOUND => StoreError(ErrorKind::NotFound),
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => StoreError(ErrorKind::PermissionDenied),
        StatusCode::REQUEST_TIMEOUT | StatusCode::GATEWAY_TIMEOUT => StoreError(ErrorKind::TimedOut),
        _ => StoreError(ErrorKind::Other),
    }
}

fn parse_and_validate_endpoint(raw: &str, allow_insecure_http: bool) -> Option<(String, String)> {
    let trimmed = raw.trim().trim_end_matches('/');
    let url = Url::parse(trimmed).ok()?;
    let scheme = url.scheme();
    if scheme != "https" && scheme != "http" {
        return None;
    }
    if !url.username().is_empty() || url.password().is_some() || url.query().is_some() || url.fragment().is_some() {
        return None;
    }
    if url.path() != "/" && !url.path().is_empty() {
        return None;
    }
    let host = url.host()?;
    let is_loopback = match &host {
        Host::Domain(d) => d.eq_ignore_ascii_case("localhost"),
        Host::Ipv4(ip) => IpAddr::V4(*ip).is_loopback(),
        Host::Ipv6(ip) => IpAddr::V6(*ip).is_loopback(),
    };
    if scheme == "http" && !is_loopback && !allow_insecure_http {
        return None;
    }
    let host_str = match &host {
        Host::Domain(d) => d.to_ascii_lowercase(),
        Host::Ipv4(ip) => ip.to_string(),
        Host::Ipv6(ip) => format!("[{ip}]"),
    };
    let port_suffix = match url.port() {
        Some(p) => format!(":{p}"),
        None => String::new(),
    };
    let host_header = format!("{host_str}{port_suffix}");
    let base_url = format!("{scheme}://{host_header}");
    Some((base_url, host_header))
}

fn encode_uri_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        if is_rfc3986_unreserved(byte) || byte == b'/' {
            out.push(char::from(byte));
        } else {
            push_percent_encoded(&mut out, byte);
        }
    }
    out
}

fn encode_uri_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        if is_rfc3986_unreserved(byte) {
            out.push(char::from(byte));
        } else {
            push_percent_encoded(&mut out, byte);
        }
    }
    out
}

const fn is_rfc3986_unreserved(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~')
}

fn push_percent_encoded(out: &mut String, b: u8) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    out.push('%');
    out.push(char::from(HEX[usize::from(b >> 4)]));
    out.push(char::from(HEX[usize::from(b & 0x0f)]));
}

fn extract_xml_tag(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)? + start;
    let val = xml[start..end].trim();
    (!val.is_empty()).then(|| val.to_owned())
}

pub(crate) struct SigV4Request<'a> {
    pub(crate) access_key: &'a str,
    pub(crate) secret_key: &'a str,
    pub(crate) region: &'a str,
    pub(crate) method: &'a str,
    pub(crate) canonical_uri: &'a str,
    pub(crate) canonical_query: &'a str,
    pub(crate) host: &'a str,
    pub(crate) extra_headers: &'a [(&'a str, &'a str)],
    pub(crate) payload_sha256: &'a str,
    pub(crate) amz_date: &'a str,
}

pub(crate) fn sigv4_authorization(req: &SigV4Request<'_>) -> String {
    let date_stamp = req.amz_date.get(..8).unwrap_or("");
    let host_lower = req.host.trim().to_ascii_lowercase();
    let mut headers: Vec<(String, String)> = Vec::with_capacity(3 + req.extra_headers.len());
    headers.push(("host".to_owned(), host_lower));
    headers.push(("x-amz-content-sha256".to_owned(), req.payload_sha256.trim().to_owned()));
    headers.push(("x-amz-date".to_owned(), req.amz_date.trim().to_owned()));
    for (k, v) in req.extra_headers {
        headers.push((k.trim().to_ascii_lowercase(), v.trim().to_owned()));
    }
    headers.sort_by(|a, b| a.0.cmp(&b.0));

    let mut canonical_headers = String::new();
    let mut signed_headers = String::new();
    for (i, (k, v)) in headers.iter().enumerate() {
        canonical_headers.push_str(k);
        canonical_headers.push(':');
        canonical_headers.push_str(v);
        canonical_headers.push('\n');
        if i > 0 {
            signed_headers.push(';');
        }
        signed_headers.push_str(k);
    }

    let canonical_uri = encode_uri_path(req.canonical_uri);
    let canonical_request = format!(
        "{}\n{canonical_uri}\n{}\n{canonical_headers}\n{signed_headers}\n{}",
        req.method, req.canonical_query, req.payload_sha256
    );
    let request_hash = hex::encode(Sha256::digest(canonical_request.as_bytes()));
    let scope = format!("{date_stamp}/{}/s3/aws4_request", req.region);
    let string_to_sign = format!("AWS4-HMAC-SHA256\n{}\n{scope}\n{request_hash}", req.amz_date);

    let k_secret = Zeroizing::new(format!("AWS4{}", req.secret_key));
    let k_date = Zeroizing::new(hmac_sha256(k_secret.as_bytes(), date_stamp.as_bytes()));
    let k_region = Zeroizing::new(hmac_sha256(k_date.as_slice(), req.region.as_bytes()));
    let k_service = Zeroizing::new(hmac_sha256(k_region.as_slice(), b"s3"));
    let k_signing = Zeroizing::new(hmac_sha256(k_service.as_slice(), b"aws4_request"));
    let signature = hex::encode(hmac_sha256(k_signing.as_slice(), string_to_sign.as_bytes()));

    format!(
        "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed_headers}, Signature={signature}",
        req.access_key
    )
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut padded = Zeroizing::new([0u8; 64]);
    if key.len() > 64 {
        padded[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        padded[..key.len()].copy_from_slice(key);
    }
    let mut ipad = Zeroizing::new([0x36u8; 64]);
    let mut opad = Zeroizing::new([0x5cu8; 64]);
    for i in 0..64 {
        ipad[i] ^= padded[i];
        opad[i] ^= padded[i];
    }
    let inner = Sha256::new().chain_update(*ipad).chain_update(data).finalize();
    Sha256::new().chain_update(*opad).chain_update(inner).finalize().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_official_aws_s3_sigv4_specification_test_vector() {
        let req = SigV4Request {
            access_key: "AKIAIOSFODNN7EXAMPLE",
            secret_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
            region: "us-east-1",
            method: "GET",
            canonical_uri: "/test.txt",
            canonical_query: "",
            host: "examplebucket.s3.amazonaws.com",
            extra_headers: &[("range", "bytes=0-9")],
            payload_sha256: EMPTY_SHA256,
            amz_date: "20130524T000000Z",
        };
        let auth = sigv4_authorization(&req);
        assert_eq!(
            auth,
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request, SignedHeaders=host;range;x-amz-content-sha256;x-amz-date, Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
        );
    }

    #[test]
    fn enforces_https_off_loopback_rejects_empty_creds_and_normalizes_uri_and_host() {
        let base_cfg = || SiaS3dConfig {
            endpoint: "http://127.0.0.1:9980".to_owned(),
            bucket: "kotev".to_owned(),
            region: "us-east-1".to_owned(),
            prefix: String::new(),
            access_key: Zeroizing::new("ak".to_owned()),
            secret_key: Zeroizing::new("sk".to_owned()),
            timeout: Duration::from_secs(5),
            allow_insecure_http: false,
            sia_config: SiaConfig::default(),
        };

        let mut remote_http = base_cfg();
        remote_http.endpoint = "http://s3d.example.com:9980".to_owned();
        assert_eq!(SiaS3dClient::new(remote_http.clone()).unwrap_err().0, ErrorKind::InvalidInput);
        remote_http.allow_insecure_http = true;
        assert!(SiaS3dClient::new(remote_http).is_ok());

        let mut upper_https = base_cfg();
        upper_https.endpoint = "https://S3D.EXAMPLE.COM:443".to_owned();
        let client = SiaS3dClient::new(upper_https).unwrap();
        assert_eq!(client.host_header, "s3d.example.com");

        let mut empty_ak = base_cfg();
        empty_ak.access_key = Zeroizing::new(String::new());
        assert_eq!(SiaS3dClient::new(empty_ak).unwrap_err().0, ErrorKind::InvalidInput);

        let mut bad_endpoint = base_cfg();
        bad_endpoint.endpoint = "https://s3d.example.com/subpath".to_owned();
        assert_eq!(SiaS3dClient::new(bad_endpoint).unwrap_err().0, ErrorKind::InvalidInput);

        for bad_prefix in ["../escape", "a/../b", "a//b", "has space"] {
            let mut cfg = base_cfg();
            cfg.prefix = bad_prefix.to_owned();
            assert_eq!(SiaS3dClient::new(cfg).unwrap_err().0, ErrorKind::InvalidInput, "{bad_prefix}");
        }

        assert_eq!(encode_uri_path("/bucket/a+b:c@d~e"), "/bucket/a%2Bb%3Ac%40d~e");
    }

    #[test]
    fn multipart_upload_completes_when_payload_exceeds_threshold() {
        use std::io::{BufRead as _, BufReader, Write as _};
        use std::net::TcpListener;
        use std::sync::{Arc, Mutex};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen_srv = seen.clone();

        let srv = std::thread::spawn(move || {
            for _ in 0..4 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut req_line = String::new();
                reader.read_line(&mut req_line).unwrap();
                let mut content_len = 0usize;
                loop {
                    let mut h = String::new();
                    reader.read_line(&mut h).unwrap();
                    if h.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                        content_len = v.trim().parse().unwrap_or(0);
                    }
                }
                let mut body = vec![0u8; content_len];
                if content_len > 0 {
                    reader.read_exact(&mut body).unwrap();
                }
                seen_srv.lock().unwrap().push(req_line.trim().to_owned());
                if req_line.contains("?uploads=") {
                    let xml =
                        "<InitiateMultipartUploadResult><UploadId>up-42</UploadId></InitiateMultipartUploadResult>";
                    let resp = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{xml}", xml.len());
                    stream.write_all(resp.as_bytes()).unwrap();
                } else if req_line.contains("partNumber=") {
                    stream.write_all(b"HTTP/1.1 200 OK\r\nETag: \"etag-part\"\r\nContent-Length: 0\r\n\r\n").unwrap();
                } else {
                    let xml = "<CompleteMultipartUploadResult/>";
                    let resp = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{xml}", xml.len());
                    stream.write_all(resp.as_bytes()).unwrap();
                }
            }
        });

        let client = SiaS3dClient::new(SiaS3dConfig {
            endpoint: format!("http://{addr}"),
            bucket: "kotev".to_owned(),
            region: "us-east-1".to_owned(),
            prefix: String::new(),
            access_key: Zeroizing::new("ak".to_owned()),
            secret_key: Zeroizing::new("sk".to_owned()),
            timeout: Duration::from_secs(5),
            allow_insecure_http: false,
            sia_config: SiaConfig::default(),
        })
        .unwrap()
        .with_multipart_limits(10, 6);

        let payload = b"0123456789AB";
        let obj = client.upload_and_pin(payload).unwrap();
        assert_eq!(obj.size, 12);
        srv.join().unwrap();
        let reqs = seen.lock().unwrap();
        assert_eq!(reqs.len(), 4);
        assert!(reqs[0].starts_with("POST ") && reqs[0].contains("?uploads="));
        assert!(reqs[1].starts_with("PUT ") && reqs[1].contains("partNumber=1&uploadId=up-42"));
        assert!(reqs[2].starts_with("PUT ") && reqs[2].contains("partNumber=2&uploadId=up-42"));
        assert!(reqs[3].starts_with("POST ") && reqs[3].contains("uploadId=up-42"));
    }

    #[test]
    fn special_prefix_characters_are_encoded_once_in_wire_url_and_sigv4() {
        use std::io::{BufRead as _, BufReader, Write as _};
        use std::net::TcpListener;
        use std::sync::{Arc, Mutex};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let captured = Arc::new(Mutex::new((String::new(), String::new(), String::new())));
        let captured_srv = captured.clone();

        let srv = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut req_line = String::new();
            reader.read_line(&mut req_line).unwrap();
            let mut amz_date = String::new();
            let mut auth = String::new();
            let mut content_len = 0usize;
            loop {
                let mut h = String::new();
                reader.read_line(&mut h).unwrap();
                if h.trim().is_empty() {
                    break;
                }
                if let Some((k, v)) = h.split_once(':') {
                    match k.trim().to_ascii_lowercase().as_str() {
                        "x-amz-date" => amz_date = v.trim().to_owned(),
                        "authorization" => auth = v.trim().to_owned(),
                        "content-length" => content_len = v.trim().parse().unwrap_or(0),
                        _ => {}
                    }
                }
            }
            let mut body = vec![0u8; content_len];
            if content_len > 0 {
                reader.read_exact(&mut body).unwrap();
            }
            *captured_srv.lock().unwrap() = (req_line.trim().to_owned(), amz_date, auth);
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n").unwrap();
        });

        let client = SiaS3dClient::new(SiaS3dConfig {
            endpoint: format!("http://{addr}"),
            bucket: "kotev".to_owned(),
            region: "us-east-1".to_owned(),
            prefix: "pilot+v1:a".to_owned(),
            access_key: Zeroizing::new("ak".to_owned()),
            secret_key: Zeroizing::new("sk".to_owned()),
            timeout: Duration::from_secs(5),
            allow_insecure_http: false,
            sia_config: SiaConfig::default(),
        })
        .unwrap();

        let payload = b"ciphertext-blob";
        let payload_sha = hex::encode(digest::sha256(payload));
        let obj = client.upload_and_pin(payload).unwrap();
        srv.join().unwrap();

        let (req_line, amz_date, actual_auth) = captured.lock().unwrap().clone();
        let expected_wire_path = format!("/kotev/pilot%2Bv1%3Aa/{}", obj.id.as_str());
        assert_eq!(req_line, format!("PUT {expected_wire_path} HTTP/1.1"));
        assert!(!req_line.contains("%252B"));

        let raw_path = format!("/kotev/pilot+v1:a/{}", obj.id.as_str());
        let expected_single_encoded = sigv4_authorization(&SigV4Request {
            access_key: "ak",
            secret_key: "sk",
            region: "us-east-1",
            method: "PUT",
            canonical_uri: &raw_path,
            canonical_query: "",
            host: &addr.to_string(),
            extra_headers: &[],
            payload_sha256: &payload_sha,
            amz_date: &amz_date,
        });
        let wrong_double_encoded = sigv4_authorization(&SigV4Request {
            access_key: "ak",
            secret_key: "sk",
            region: "us-east-1",
            method: "PUT",
            canonical_uri: &expected_wire_path,
            canonical_query: "",
            host: &addr.to_string(),
            extra_headers: &[],
            payload_sha256: &payload_sha,
            amz_date: &amz_date,
        });
        assert_eq!(actual_auth, expected_single_encoded);
        assert_ne!(actual_auth, wrong_double_encoded);
    }
}
