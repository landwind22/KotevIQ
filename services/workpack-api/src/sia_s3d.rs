//! Production Sia decentralized blob client targeting Sia's `S3d` / `renterd` S3-compatible
//! gateway behind [`crate::sia_store::SiaStore`] (ADR-0056).
//!
//! Speaks path-style S3 HTTP(S) signed with AWS Signature Version 4 (`AWS4-HMAC-SHA256`) over
//! `reqwest` + `rustls` (`ring`). All payloads are already end-to-end encrypted Work Pack
//! ciphertexts; `SiaStore` independently re-verifies SHA-256 integrity on every download.

use std::fmt;
use std::io::{ErrorKind, Read as _};
use std::sync::Once;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use jiff::Timestamp;
use kotev_crypto::digest;
use kotev_domain::tender::Sha256Hex;
use reqwest::StatusCode;
use reqwest::blocking::Client;
use sha2::{Digest as _, Sha256};
use zeroize::Zeroizing;

use crate::sia_store::{SiaBlobClient, SiaConfig, SiaObjectRef};
use crate::store::StoreError;

const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
const DEFAULT_REGION: &str = "us-east-1";
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);

static TLS_PROVIDER: Once = Once::new();

fn install_tls() {
    TLS_PROVIDER.call_once(|| {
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
    /// S3 access key configured on `S3d` / `renterd`.
    pub access_key: String,
    /// S3 secret key configured on `S3d` / `renterd` (zeroized on drop).
    pub secret_key: Zeroizing<String>,
    /// Per-request HTTP timeout.
    pub timeout: Duration,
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
            .field("sia_config", &self.sia_config)
            .finish()
    }
}

impl SiaS3dConfig {
    /// Reads Sia `S3d` / `renterd` gateway settings from environment variables:
    /// `KOTEV_SIA_ENDPOINT`, `KOTEV_SIA_BUCKET`, `KOTEV_SIA_ACCESS_KEY`, `KOTEV_SIA_SECRET_KEY`,
    /// plus optional `KOTEV_SIA_REGION` and `KOTEV_SIA_PREFIX`.
    pub fn from_env() -> Result<Self, &'static str> {
        let req_env = |name: &'static str| {
            std::env::var(name).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty()).ok_or(name)
        };
        Ok(Self {
            endpoint: req_env("KOTEV_SIA_ENDPOINT")?,
            bucket: req_env("KOTEV_SIA_BUCKET")?,
            region: std::env::var("KOTEV_SIA_REGION")
                .ok()
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| DEFAULT_REGION.to_owned()),
            prefix: std::env::var("KOTEV_SIA_PREFIX").unwrap_or_default().trim_matches('/').to_owned(),
            access_key: req_env("KOTEV_SIA_ACCESS_KEY")?,
            secret_key: Zeroizing::new(req_env("KOTEV_SIA_SECRET_KEY")?),
            timeout: DEFAULT_TIMEOUT,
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
    nonce_counter: AtomicU64,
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
    /// Builds a new Sia `S3d` gateway client after validating the endpoint URL and bucket name.
    pub fn new(config: SiaS3dConfig) -> Result<Self, StoreError> {
        install_tls();
        let base_url = config.endpoint.trim_end_matches('/').to_owned();
        let host_header = extract_host_header(&base_url).ok_or(StoreError(ErrorKind::InvalidInput))?;
        if config.bucket.is_empty() || config.bucket.contains('/') || config.bucket.contains("..") {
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
            .timeout(config.timeout)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| StoreError(ErrorKind::Other))?;
        Ok(Self { config, base_url, host_header, http, nonce_counter: AtomicU64::new(0) })
    }

    fn canonical_path(&self, id: &Sha256Hex) -> String {
        let prefix = self.config.prefix.trim_matches('/');
        if prefix.is_empty() {
            format!("/{}/{}", self.config.bucket, id.as_str())
        } else {
            format!("/{}/{prefix}/{}", self.config.bucket, id.as_str())
        }
    }

    fn object_url(&self, canonical_path: &str) -> String {
        format!("{}{canonical_path}", self.base_url)
    }

    fn sign_headers(&self, method: &str, canonical_path: &str, payload_sha256: &str) -> (String, String) {
        let now = Timestamp::now();
        let amz_date = now.strftime("%Y%m%dT%H%M%SZ").to_string();
        let auth = sigv4_authorization(&SigV4Request {
            access_key: &self.config.access_key,
            secret_key: self.config.secret_key.as_str(),
            region: &self.config.region,
            method,
            canonical_uri: canonical_path,
            host: &self.host_header,
            payload_sha256,
            amz_date: &amz_date,
        });
        (amz_date, auth)
    }
}

impl SiaBlobClient for SiaS3dClient {
    fn upload_and_pin(&self, bytes: &[u8]) -> Result<SiaObjectRef, StoreError> {
        let content_sha256 = Sha256Hex::from_digest(digest::sha256(bytes));
        let seq = self.nonce_counter.fetch_add(1, Ordering::Relaxed);
        let now_nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0u128, |d| d.as_nanos());

        let mut id_input = Vec::with_capacity(16 + 8 + 32);
        id_input.extend_from_slice(&now_nanos.to_be_bytes());
        id_input.extend_from_slice(&seq.to_be_bytes());
        id_input.extend_from_slice(&digest::sha256(bytes));
        let id = Sha256Hex::from_digest(digest::sha256(&id_input));

        let path = self.canonical_path(&id);
        let (amz_date, authorization) = self.sign_headers("PUT", &path, content_sha256.as_str());
        let response = self
            .http
            .put(self.object_url(&path))
            .header("host", &self.host_header)
            .header("content-type", "application/octet-stream")
            .header("x-amz-content-sha256", content_sha256.as_str())
            .header("x-amz-date", &amz_date)
            .header("authorization", &authorization)
            .body(bytes.to_vec())
            .send()
            .map_err(|_| StoreError(ErrorKind::ConnectionRefused))?;

        if !response.status().is_success() {
            return Err(map_http_status(response.status()));
        }
        let descriptor = serde_json::to_vec(&(
            "sia-s3d-v1",
            self.config.bucket.as_str(),
            self.config.sia_config.data_shards,
            self.config.sia_config.parity_shards,
        ))
        .map_err(|_| StoreError(ErrorKind::InvalidData))?;
        Ok(SiaObjectRef { id, size: u64::try_from(bytes.len()).unwrap_or(u64::MAX), content_sha256, descriptor })
    }

    fn download(&self, object: &SiaObjectRef) -> Result<Vec<u8>, StoreError> {
        let path = self.canonical_path(&object.id);
        let (amz_date, authorization) = self.sign_headers("GET", &path, EMPTY_SHA256);
        let response = self
            .http
            .get(self.object_url(&path))
            .header("host", &self.host_header)
            .header("x-amz-content-sha256", EMPTY_SHA256)
            .header("x-amz-date", &amz_date)
            .header("authorization", &authorization)
            .send()
            .map_err(|_| StoreError(ErrorKind::ConnectionRefused))?;

        if !response.status().is_success() {
            return Err(map_http_status(response.status()));
        }
        let max_bytes = object.size.saturating_add(1);
        let mut bytes = Vec::with_capacity(usize::try_from(object.size).unwrap_or(0).min(1 << 20));
        response.take(max_bytes).read_to_end(&mut bytes).map_err(|_| StoreError(ErrorKind::UnexpectedEof))?;
        if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > object.size {
            return Err(StoreError(ErrorKind::InvalidData));
        }
        Ok(bytes)
    }

    fn delete(&self, object: &SiaObjectRef) -> Result<(), StoreError> {
        let path = self.canonical_path(&object.id);
        let (amz_date, authorization) = self.sign_headers("DELETE", &path, EMPTY_SHA256);
        let response = self
            .http
            .delete(self.object_url(&path))
            .header("host", &self.host_header)
            .header("x-amz-content-sha256", EMPTY_SHA256)
            .header("x-amz-date", &amz_date)
            .header("authorization", &authorization)
            .send()
            .map_err(|_| StoreError(ErrorKind::ConnectionRefused))?;

        if response.status().is_success() || response.status() == StatusCode::NOT_FOUND {
            Ok(())
        } else {
            Err(map_http_status(response.status()))
        }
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

fn extract_host_header(base_url: &str) -> Option<String> {
    let without_scheme = base_url.strip_prefix("https://").or_else(|| base_url.strip_prefix("http://"))?;
    if without_scheme.is_empty() || without_scheme.contains(['/', '?', '#', '@']) {
        return None;
    }
    Some(without_scheme.to_owned())
}

pub(crate) struct SigV4Request<'a> {
    pub(crate) access_key: &'a str,
    pub(crate) secret_key: &'a str,
    pub(crate) region: &'a str,
    pub(crate) method: &'a str,
    pub(crate) canonical_uri: &'a str,
    pub(crate) host: &'a str,
    pub(crate) payload_sha256: &'a str,
    pub(crate) amz_date: &'a str,
}

pub(crate) fn sigv4_authorization(req: &SigV4Request<'_>) -> String {
    let date_stamp = req.amz_date.get(..8).unwrap_or("");
    let signed_headers = "host;x-amz-content-sha256;x-amz-date";
    let canonical_headers =
        format!("host:{}\nx-amz-content-sha256:{}\nx-amz-date:{}\n", req.host, req.payload_sha256, req.amz_date);
    let canonical_request = format!(
        "{}\n{}\n\n{canonical_headers}\n{signed_headers}\n{}",
        req.method, req.canonical_uri, req.payload_sha256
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
    fn sigv4_signature_is_deterministic_and_binds_uri_payload_and_secret() {
        let base = SigV4Request {
            access_key: "AKIAEXAMPLE",
            secret_key: "secret-key-1",
            region: "us-east-1",
            method: "PUT",
            canonical_uri: "/koteviq/abc",
            host: "127.0.0.1:9980",
            payload_sha256: EMPTY_SHA256,
            amz_date: "20261220T000000Z",
        };
        let a = sigv4_authorization(&base);
        let same = sigv4_authorization(&base);
        let diff_uri = sigv4_authorization(&SigV4Request { canonical_uri: "/koteviq/xyz", ..base });
        let diff_secret = sigv4_authorization(&SigV4Request { secret_key: "secret-key-2", ..base });
        assert!(a.starts_with("AWS4-HMAC-SHA256 Credential=AKIAEXAMPLE/20261220/us-east-1/s3/aws4_request,"));
        assert_eq!(a, same);
        assert_ne!(a, diff_uri);
        assert_ne!(a, diff_secret);
    }

    #[test]
    fn rejects_path_suffixed_endpoints_and_traversal_prefixes() {
        let base_cfg = || SiaS3dConfig {
            endpoint: "http://127.0.0.1:9980".to_owned(),
            bucket: "kotev".to_owned(),
            region: "us-east-1".to_owned(),
            prefix: String::new(),
            access_key: "ak".to_owned(),
            secret_key: Zeroizing::new("sk".to_owned()),
            timeout: Duration::from_secs(5),
            sia_config: SiaConfig::default(),
        };
        let mut bad_endpoint = base_cfg();
        bad_endpoint.endpoint = "https://s3d.example.com/subpath".to_owned();
        assert_eq!(SiaS3dClient::new(bad_endpoint).unwrap_err().0, ErrorKind::InvalidInput);

        for bad_prefix in ["../escape", "a/../b", "a//b", "has space"] {
            let mut cfg = base_cfg();
            cfg.prefix = bad_prefix.to_owned();
            assert_eq!(SiaS3dClient::new(cfg).unwrap_err().0, ErrorKind::InvalidInput, "{bad_prefix}");
        }
    }
}
