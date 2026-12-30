//! The HTTP surface.
//!
//! Each handler checks, in this order: the path, the request signature, membership, and what
//! can be checked of the body without a key. Only then does it touch storage. A device that is
//! not a member gets the same `403` whether or not the Work Pack exists.

use std::collections::HashMap;
use std::fmt::{self, Write as _};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::rejection::PathRejection;
use axum::extract::{Path, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, put};
use http_body_util::{BodyExt as _, LengthLimitError, Limited};
use kotev_crypto::content_key::ContentKeyId;
use kotev_crypto::grant::GrantMeta;
use kotev_crypto::request::request_message_with_sha256;
use kotev_crypto::{DevicePublic, digest, directory, envelope, grant, names, object};
use kotev_domain::ids::{DeviceId, EventId, WorkpackId};
use kotev_domain::tender::Sha256Hex;
use kotev_domain::time::UtcMillis;
use subtle::ConstantTimeEq as _;
use tokio::sync::Semaphore;
use zeroize::Zeroizing;

use crate::auth::{self, MAX_CLOCK_SKEW_MS};
use crate::canonical;
use crate::registry::{Registry, RegistrySource, Role};
use crate::store::{ObjectName, Put, Store, StoreError};

/// A request that takes longer than this, body upload included, is cut off with `408`.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);
/// Requests served at once. Beyond this the server answers `503` at once instead of queueing.
// shortcut: an accepted body is held in memory, so the worst case is this many 128 MiB
// uploads; stream bodies into the store once it is S3 (multipart upload).
pub const MAX_CONCURRENT_REQUESTS: usize = 32;
/// Index entries per page.
pub const INDEX_PAGE: usize = 1000;
/// A device may send one request per interval on average (50 a second) ...
const RATE_INTERVAL_MS: u64 = 20;
/// ... and this many at once, enough for a first sync of a large Work Pack.
const RATE_BURST: u64 = 1000;

/// The server clock: UTC milliseconds. Injected so tests are deterministic.
pub type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;

/// The state every request shares.
#[derive(Clone)]
pub struct App(Arc<Inner>);

const LATENCY_BOUNDS_MICROS: [u64; 12] =
    [5_000, 10_000, 25_000, 50_000, 100_000, 250_000, 500_000, 1_000_000, 2_500_000, 5_000_000, 10_000_000, 30_000_000];
const LATENCY_LABELS: [&str; 12] =
    ["0.005", "0.01", "0.025", "0.05", "0.1", "0.25", "0.5", "1.0", "2.5", "5.0", "10.0", "30.0"];
const BODY_BOUNDS_BYTES: [u64; 8] = [1_024, 16_384, 65_536, 262_144, 1_048_576, 4_194_304, 16_777_216, 67_108_864];
const BODY_LABELS: [&str; 8] = ["1024", "16384", "65536", "262144", "1048576", "4194304", "16777216", "67108864"];

struct FixedHistogram<const N: usize> {
    buckets: [AtomicU64; N],
    count: AtomicU64,
    sum: AtomicU64,
}

impl<const N: usize> Default for FixedHistogram<N> {
    fn default() -> Self {
        Self { buckets: std::array::from_fn(|_| AtomicU64::new(0)), count: AtomicU64::new(0), sum: AtomicU64::new(0) }
    }
}

impl<const N: usize> FixedHistogram<N> {
    fn observe(&self, bounds: &[u64; N], value: u64) {
        for (i, &bound) in bounds.iter().enumerate() {
            if value <= bound {
                self.buckets[i].fetch_add(1, Ordering::Relaxed);
                break;
            }
        }
        self.count.fetch_add(1, Ordering::Relaxed);
        self.sum.fetch_add(value, Ordering::Relaxed);
    }

    fn write_openmetrics(&self, out: &mut String, name: &str, labels: &[&str; N], sum_divisor: Option<f64>) {
        let mut cumulative = 0u64;
        for (i, label) in labels.iter().enumerate() {
            cumulative = cumulative.saturating_add(self.buckets[i].load(Ordering::Relaxed));
            let _ = writeln!(out, "{name}_bucket{{le=\"{label}\"}} {cumulative}");
        }
        let total = self.count.load(Ordering::Relaxed);
        let _ = writeln!(out, "{name}_bucket{{le=\"+Inf\"}} {total}");
        let raw_sum = self.sum.load(Ordering::Relaxed);
        if let Some(div) = sum_divisor {
            #[expect(clippy::cast_precision_loss, reason = "OpenMetrics histogram sum is an f64 second total")]
            let scaled = (raw_sum as f64) / div;
            let _ = writeln!(out, "{name}_sum {scaled:.6}");
        } else {
            let _ = writeln!(out, "{name}_sum {raw_sum}");
        }
        let _ = writeln!(out, "{name}_count {total}");
    }
}

struct InFlightGuard<'a>(&'a AtomicU64);

impl Drop for InFlightGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

#[derive(Default)]
struct Metrics {
    requests: AtomicU64,
    in_flight: AtomicU64,
    auth_failed: AtomicU64,
    rate_limited: AtomicU64,
    concurrency_rejected: AtomicU64,
    timeouts: AtomicU64,
    store_errors: AtomicU64,
    puts_created: AtomicU64,
    puts_duplicate: AtomicU64,
    puts_conflict: AtomicU64,
    puts_gone: AtomicU64,
    gets_ok: AtomicU64,
    deletes_ok: AtomicU64,
    request_duration_micros: FixedHistogram<12>,
    body_bytes: FixedHistogram<8>,
}

struct Inner {
    registry: RegistrySource,
    store: Arc<dyn Store>,
    clock: Clock,
    /// Per device, the time from which its next request is within its rate (GCRA).
    free_at: Mutex<HashMap<DeviceId, u64>>,
    permits: Semaphore,
    metrics: Metrics,
    metrics_token: Option<Zeroizing<String>>,
}

impl fmt::Debug for App {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("App").field("registry", &self.0.registry).finish_non_exhaustive()
    }
}

impl App {
    /// Wires a static registry, the store and the clock together.
    pub fn new(registry: Registry, store: Arc<dyn Store>, clock: Clock) -> Self {
        Self::with_options(RegistrySource::from_static(registry), store, clock, None)
    }

    /// Wires a hot-reloading registry file, the store and the clock together.
    pub fn with_registry_file(
        registry_path: PathBuf,
        store: Arc<dyn Store>,
        clock: Clock,
    ) -> Result<Self, std::io::Error> {
        Ok(Self::with_options(RegistrySource::from_file(registry_path)?, store, clock, None))
    }

    /// Wires a registry source, store, clock, and optional bearer token protecting `/metrics`.
    pub fn with_options(
        registry: RegistrySource,
        store: Arc<dyn Store>,
        clock: Clock,
        metrics_token: Option<String>,
    ) -> Self {
        let metrics_token = metrics_token.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()).map(Zeroizing::new);
        Self(Arc::new(Inner {
            registry,
            store,
            clock,
            free_at: Mutex::new(HashMap::new()),
            permits: Semaphore::new(MAX_CONCURRENT_REQUESTS),
            metrics: Metrics::default(),
            metrics_token,
        }))
    }

    async fn registry(&self) -> Arc<Registry> {
        self.0.registry.current_async().await
    }

    fn now(&self) -> u64 {
        (self.0.clock)()
    }

    /// The cheap refusals come before the body is read, and the signature is checked before
    /// anything about membership is revealed.
    async fn authenticate(
        &self,
        registry: &Registry,
        parts: &Parts,
        body: Body,
        limit: usize,
    ) -> Result<(DevicePublic, Bytes, Sha256Hex), ApiError> {
        let auth_err = |reason: &'static str| {
            self.0.metrics.auth_failed.fetch_add(1, Ordering::Relaxed);
            unauthenticated(reason)
        };
        let claim = auth::claim(&parts.headers).ok_or_else(|| auth_err("missing or malformed credentials"))?;
        let device = *registry.device(claim.device_id).ok_or_else(|| auth_err("unknown device"))?;
        let now = self.now();
        if now.abs_diff(claim.timestamp) > MAX_CLOCK_SKEW_MS {
            return Err(auth_err("timestamp outside the allowed skew"));
        }
        let body = read_body(&parts.headers, body, limit).await?;
        let path = parts.uri.path_and_query().map_or("", |path| path.as_str());
        let signed_at = i64::try_from(claim.timestamp)
            .ok()
            .and_then(|millis| UtcMillis::new(millis).ok())
            .ok_or_else(|| auth_err("timestamp out of range"))?;
        let (message, body_sha256) =
            request_message_with_sha256(parts.method.as_str(), path, &body, signed_at, claim.device_id);
        device.ed25519_public.verify(&message, &claim.signature).map_err(|_| auth_err("bad signature"))?;
        if !self.within_rate(claim.device_id, now) {
            self.0.metrics.rate_limited.fetch_add(1, Ordering::Relaxed);
            return Err(ApiError::RateLimited);
        }
        Ok((device, body, body_sha256))
    }

    fn within_rate(&self, device_id: DeviceId, now: u64) -> bool {
        let mut free_at = self.0.free_at.lock().unwrap_or_else(PoisonError::into_inner);
        if free_at.len() > 1024 {
            free_at.retain(|_, &mut ready| ready > now);
        }
        let free_at = free_at.entry(device_id).or_insert(0);
        let next = (*free_at).max(now).saturating_add(RATE_INTERVAL_MS);
        let allowed = next - now <= RATE_BURST * RATE_INTERVAL_MS;
        if allowed {
            *free_at = next;
        }
        allowed
    }

    fn role(registry: &Registry, workpack_id: WorkpackId, device_id: DeviceId) -> Result<Role, ApiError> {
        registry.role(workpack_id, device_id).ok_or(ApiError::Forbidden)
    }

    /// Runs a store call on a blocking thread.
    async fn store<T: Send + 'static>(
        &self,
        call: impl FnOnce(&dyn Store) -> Result<T, StoreError> + Send + 'static,
    ) -> Result<T, ApiError> {
        let store = Arc::clone(&self.0.store);
        match tokio::task::spawn_blocking(move || call(store.as_ref())).await {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(error)) => {
                self.0.metrics.store_errors.fetch_add(1, Ordering::Relaxed);
                tracing::error!(%error, "storage failed");
                Err(ApiError::Internal)
            }
            Err(_) => {
                self.0.metrics.store_errors.fetch_add(1, Ordering::Relaxed);
                tracing::error!("storage task failed");
                Err(ApiError::Internal)
            }
        }
    }
}

/// The API as a router. Tests drive it with `tower::ServiceExt::oneshot`; `main` serves it.
pub fn router(app: App) -> Router {
    let sync_routes = Router::new()
        .route("/v1/workpacks/{workpack_id}", delete(delete_workpack))
        .route("/v1/workpacks/{workpack_id}/index", get(get_index))
        .route("/v1/workpacks/{workpack_id}/{*object}", put(put_object).get(get_object).delete(set_aside_grant))
        .layer(middleware::from_fn_with_state(app.clone(), concurrency_guard));

    Router::new()
        .route("/healthz", get(healthz))
        .route("/metrics", get(metrics))
        .merge(sync_routes)
        .fallback(|| async { ApiError::NotFound })
        .method_not_allowed_fallback(|| async { ApiError::MethodNotAllowed })
        .layer(middleware::from_fn(security_headers_guard))
        .with_state(app)
}

/// Every refusal. The body names the kind of refusal and nothing else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ApiError {
    BadRequest,
    Unauthenticated,
    Forbidden,
    NotFound,
    MethodNotAllowed,
    Timeout,
    Conflict,
    Gone,
    TooLarge,
    RateLimited,
    Internal,
    Busy,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, code) = match self {
            Self::BadRequest => (StatusCode::BAD_REQUEST, "bad_request"),
            Self::Unauthenticated => (StatusCode::UNAUTHORIZED, "unauthenticated"),
            Self::Forbidden => (StatusCode::FORBIDDEN, "forbidden"),
            Self::NotFound => (StatusCode::NOT_FOUND, "not_found"),
            Self::MethodNotAllowed => (StatusCode::METHOD_NOT_ALLOWED, "method_not_allowed"),
            Self::Timeout => (StatusCode::REQUEST_TIMEOUT, "timeout"),
            Self::Conflict => (StatusCode::CONFLICT, "conflict"),
            Self::Gone => (StatusCode::GONE, "gone"),
            Self::TooLarge => (StatusCode::PAYLOAD_TOO_LARGE, "too_large"),
            Self::RateLimited => (StatusCode::TOO_MANY_REQUESTS, "rate_limited"),
            Self::Internal => (StatusCode::INTERNAL_SERVER_ERROR, "internal"),
            Self::Busy => (StatusCode::SERVICE_UNAVAILABLE, "busy"),
        };
        let mut response =
            (status, [(header::CONTENT_TYPE, "application/json")], format!(r#"{{"error":"{code}"}}"#)).into_response();
        let headers = response.headers_mut();
        match self {
            Self::Unauthenticated => {
                headers.insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("KotevSignature"));
            }
            Self::RateLimited | Self::Busy => {
                headers.insert(header::RETRY_AFTER, HeaderValue::from_static("1"));
            }
            _ => {}
        }
        response
    }
}

fn unauthenticated(reason: &'static str) -> ApiError {
    tracing::info!(reason, "request refused");
    ApiError::Unauthenticated
}

async fn concurrency_guard(State(app): State<App>, request: Request, next: Next) -> Response {
    let started = Instant::now();
    app.0.metrics.requests.fetch_add(1, Ordering::Relaxed);
    let response = match app.0.permits.try_acquire() {
        Err(_) => {
            app.0.metrics.concurrency_rejected.fetch_add(1, Ordering::Relaxed);
            ApiError::Busy.into_response()
        }
        Ok(_permit) => {
            app.0.metrics.in_flight.fetch_add(1, Ordering::Relaxed);
            let _guard = InFlightGuard(&app.0.metrics.in_flight);
            if let Ok(resp) = tokio::time::timeout(REQUEST_TIMEOUT, next.run(request)).await {
                resp
            } else {
                app.0.metrics.timeouts.fetch_add(1, Ordering::Relaxed);
                ApiError::Timeout.into_response()
            }
        }
    };
    let micros = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
    app.0.metrics.request_duration_micros.observe(&LATENCY_BOUNDS_MICROS, micros);
    response
}

async fn security_headers_guard(request: Request, next: Next) -> Response {
    let started = Instant::now();
    let method = request.method().clone();
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    for (name, value) in [
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CACHE_CONTROL, "no-store"),
        (header::CONTENT_SECURITY_POLICY, "default-src 'none'; frame-ancestors 'none'"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::X_FRAME_OPTIONS, "DENY"),
        (header::STRICT_TRANSPORT_SECURITY, "max-age=31536000; includeSubDomains"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    // Method, status and time only: never a path, a header value or a body.
    tracing::info!(%method, status = response.status().as_u16(), elapsed_ms = started.elapsed().as_millis(), "request");
    response
}

/// Reads at most `limit` bytes. A declared length over the limit is refused before any byte
/// is read, and an undeclared one is cut off as soon as it passes the limit.
async fn read_body(headers: &HeaderMap, body: Body, limit: usize) -> Result<Bytes, ApiError> {
    let declared = headers.get(header::CONTENT_LENGTH).and_then(|value| value.to_str().ok()?.parse::<u64>().ok());
    if declared.is_some_and(|length| length > u64::try_from(limit).unwrap_or(u64::MAX)) {
        return Err(ApiError::TooLarge);
    }
    match Limited::new(body, limit).collect().await {
        Ok(collected) => Ok(collected.to_bytes()),
        Err(error) if error.is::<LengthLimitError>() => Err(ApiError::TooLarge),
        Err(_) => Err(ApiError::BadRequest),
    }
}

type Segments<T> = Result<Path<T>, PathRejection>;

fn workpack_path(path: Segments<String>) -> Result<WorkpackId, ApiError> {
    let Path(workpack) = path.map_err(|_| ApiError::BadRequest)?;
    canonical(&workpack).ok_or(ApiError::BadRequest)
}

fn object_path(path: Segments<(String, String)>) -> Result<(WorkpackId, ObjectName), ApiError> {
    let Path((workpack, object)) = path.map_err(|_| ApiError::BadRequest)?;
    let workpack_id = canonical(&workpack).ok_or(ApiError::BadRequest)?;
    Ok((workpack_id, ObjectName::from_route(&object).ok_or(ApiError::BadRequest)?))
}

/// What the server can check of an object without any key, and who may store it.
fn check_contents(
    registry: &Registry,
    workpack_id: WorkpackId,
    name: ObjectName,
    uploader: &DevicePublic,
    bytes: &[u8],
) -> Result<Option<EventId>, ApiError> {
    match name {
        // The author is the only device in the directory, so an envelope signed by any other
        // device does not verify: a device cannot upload another device's envelope.
        // The fields must hash to the name in the path, so one name never holds two events.
        ObjectName::Event(event_id) => {
            match envelope::verify(bytes, workpack_id, event_id, std::slice::from_ref(uploader)) {
                Ok(_) => Ok(None),
                Err(error) if error == envelope::UNKNOWN_DEVICE => Err(ApiError::Forbidden),
                Err(_) => Err(ApiError::BadRequest),
            }
        }
        ObjectName::KeyGrant { .. } | ObjectName::RecoveryGrant { .. } => {
            match grant::verify(bytes, &name.as_client_name(), workpack_id, &registry.members(workpack_id)) {
                Ok(grant) => may_grant(registry, &grant),
                Err(error) if error == grant::UNKNOWN_GRANTER => Err(ApiError::Forbidden),
                Err(_) => Err(ApiError::BadRequest),
            }
        }
        ObjectName::Directory { serial } => {
            let authority = registry.authority(workpack_id).ok_or(ApiError::Forbidden)?;
            match directory::verify(bytes, &authority.ed25519_public, 0) {
                Ok(verified) if verified.serial() == serial => Ok(None),
                _ => Err(ApiError::BadRequest),
            }
        }
        // A section version is named by the hash of its bytes, which needs no key to check.
        ObjectName::SectionVersion(version_id) => {
            object::check_name(bytes, version_id).map(|()| None).map_err(|_| ApiError::BadRequest)
        }
    }
}

/// The rule every PC applies before it keeps a granted key (`grant::may_grant`), with the
/// registry's Authority device in place of the directory's. The PC that created the Work Pack
/// grants epoch 1 with its creation event's hash, and only until that event is stored, so nobody
/// holding its key fills the first slot of a PC added later.
///
/// One case differs since ADR-0053. A PC also keeps a later key that any active device granted
/// to the Authority device's own slot. The server still refuses that grant, so here a new
/// Authority PC gets a later key from the recovery slot alone.
fn may_grant(registry: &Registry, grant: &GrantMeta) -> Result<Option<EventId>, ApiError> {
    let (workpack_id, epoch, granter) = (grant.workpack_id, grant.epoch, grant.granted_by);
    if epoch == 0 {
        return Err(ApiError::Forbidden);
    }
    if registry.role(workpack_id, granter) == Some(Role::Authority) {
        return Ok(None);
    }
    match grant.creation {
        Some(content)
            if epoch == ContentKeyId::FIRST_EPOCH
                && names::creation_workpack(epoch, granter, content) == workpack_id =>
        {
            Ok(Some(names::event_id(workpack_id, epoch, granter, content)))
        }
        _ => Err(ApiError::Forbidden),
    }
}

async fn healthz() -> StatusCode {
    StatusCode::OK
}

fn write_sia_metrics(out: &mut String, sia: crate::store::StoreMetricsSnapshot) {
    out.push_str(
        "# HELP kotev_workpack_sia_pending_unpins Queued Sia blob unpins awaiting retry.\n\
         # TYPE kotev_workpack_sia_pending_unpins gauge\n",
    );
    if let Some(pending) = sia.pending_unpins {
        let _ = writeln!(out, "kotev_workpack_sia_pending_unpins {pending}");
    }
    let _ = write!(
        out,
        "# HELP kotev_workpack_sia_gc_drained Total queued Sia blob unpins drained by GC.\n\
         # TYPE kotev_workpack_sia_gc_drained counter\n\
         kotev_workpack_sia_gc_drained_total {}\n\
         # HELP kotev_workpack_sia_tamper_detected Total ciphertext integrity mismatches detected on Sia download.\n\
         # TYPE kotev_workpack_sia_tamper_detected counter\n\
         kotev_workpack_sia_tamper_detected_total {}\n",
        sia.gc_drained_total, sia.tamper_detected_total
    );
}

async fn metrics(State(app): State<App>, headers: HeaderMap) -> Response {
    if let Some(expected) = &app.0.metrics_token {
        let provided = headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|raw| raw.strip_prefix("Bearer "));
        if !provided.is_some_and(|token| bool::from(token.as_bytes().ct_eq(expected.as_bytes()))) {
            let mut resp = ApiError::Unauthenticated.into_response();
            resp.headers_mut().insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
            return resp;
        }
    }
    let m = &app.0.metrics;
    let mut body = String::with_capacity(2_048);
    let _ = write!(
        body,
        "# HELP kotev_workpack_requests Total authenticated/sync HTTP requests (excludes /healthz and /metrics).\n\
         # TYPE kotev_workpack_requests counter\n\
         kotev_workpack_requests_total {}\n\
         # HELP kotev_workpack_in_flight_requests Currently executing sync HTTP requests.\n\
         # TYPE kotev_workpack_in_flight_requests gauge\n\
         kotev_workpack_in_flight_requests {}\n\
         # HELP kotev_workpack_auth_failed Total rejected authentication attempts.\n\
         # TYPE kotev_workpack_auth_failed counter\n\
         kotev_workpack_auth_failed_total {}\n\
         # HELP kotev_workpack_rate_limited Total requests rejected by per-device GCRA rate limiting.\n\
         # TYPE kotev_workpack_rate_limited counter\n\
         kotev_workpack_rate_limited_total {}\n\
         # HELP kotev_workpack_concurrency_rejected Total requests shed with 503 when concurrency semaphore is full.\n\
         # TYPE kotev_workpack_concurrency_rejected counter\n\
         kotev_workpack_concurrency_rejected_total {}\n\
         # HELP kotev_workpack_request_timeouts Total requests aborted with 408 timeout.\n\
         # TYPE kotev_workpack_request_timeouts counter\n\
         kotev_workpack_request_timeouts_total {}\n\
         # HELP kotev_workpack_store_errors Total backend storage I/O or integrity errors.\n\
         # TYPE kotev_workpack_store_errors counter\n\
         kotev_workpack_store_errors_total {}\n\
         # HELP kotev_workpack_puts_created Total immutable ciphertext objects created.\n\
         # TYPE kotev_workpack_puts_created counter\n\
         kotev_workpack_puts_created_total {}\n\
         # HELP kotev_workpack_put_outcomes Total PUT outcomes broken down by deduplication and conflict state.\n\
         # TYPE kotev_workpack_put_outcomes counter\n\
         kotev_workpack_put_outcomes_total{{outcome=\"created\"}} {}\n\
         kotev_workpack_put_outcomes_total{{outcome=\"duplicate\"}} {}\n\
         kotev_workpack_put_outcomes_total{{outcome=\"conflict\"}} {}\n\
         kotev_workpack_put_outcomes_total{{outcome=\"gone\"}} {}\n\
         # HELP kotev_workpack_gets_ok Total ciphertext objects served.\n\
         # TYPE kotev_workpack_gets_ok counter\n\
         kotev_workpack_gets_ok_total {}\n\
         # HELP kotev_workpack_deletes_ok Total Work Packs deleted.\n\
         # TYPE kotev_workpack_deletes_ok counter\n\
         kotev_workpack_deletes_ok_total {}\n\
         # HELP kotev_workpack_registry_reload_errors Total failed hot-reload attempts for the device registry.\n\
         # TYPE kotev_workpack_registry_reload_errors counter\n\
         kotev_workpack_registry_reload_errors_total {}\n\
         # HELP kotev_workpack_registry_last_reload_timestamp_seconds Unix epoch seconds of last successful registry reload.\n\
         # TYPE kotev_workpack_registry_last_reload_timestamp_seconds gauge\n\
         # UNIT kotev_workpack_registry_last_reload_timestamp_seconds seconds\n\
         kotev_workpack_registry_last_reload_timestamp_seconds {}\n\
         # HELP kotev_workpack_http_request_duration_seconds End-to-end sync request duration in seconds.\n\
         # TYPE kotev_workpack_http_request_duration_seconds histogram\n\
         # UNIT kotev_workpack_http_request_duration_seconds seconds\n",
        m.requests.load(Ordering::Relaxed),
        m.in_flight.load(Ordering::Relaxed),
        m.auth_failed.load(Ordering::Relaxed),
        m.rate_limited.load(Ordering::Relaxed),
        m.concurrency_rejected.load(Ordering::Relaxed),
        m.timeouts.load(Ordering::Relaxed),
        m.store_errors.load(Ordering::Relaxed),
        m.puts_created.load(Ordering::Relaxed),
        m.puts_created.load(Ordering::Relaxed),
        m.puts_duplicate.load(Ordering::Relaxed),
        m.puts_conflict.load(Ordering::Relaxed),
        m.puts_gone.load(Ordering::Relaxed),
        m.gets_ok.load(Ordering::Relaxed),
        m.deletes_ok.load(Ordering::Relaxed),
        app.0.registry.reload_errors(),
        app.0.registry.last_reload_timestamp_seconds(),
    );
    m.request_duration_micros.write_openmetrics(
        &mut body,
        "kotev_workpack_http_request_duration_seconds",
        &LATENCY_LABELS,
        Some(1_000_000.0),
    );
    body.push_str(
        "# HELP kotev_workpack_http_body_bytes Ciphertext payload sizes uploaded via PUT.\n\
         # TYPE kotev_workpack_http_body_bytes histogram\n\
         # UNIT kotev_workpack_http_body_bytes bytes\n",
    );
    m.body_bytes.write_openmetrics(&mut body, "kotev_workpack_http_body_bytes", &BODY_LABELS, None);
    let store = Arc::clone(&app.0.store);
    if let Ok(Some(sia)) = tokio::task::spawn_blocking(move || store.metrics_snapshot()).await {
        write_sia_metrics(&mut body, sia);
    }
    body.push_str("# EOF\n");
    ([(header::CONTENT_TYPE, "application/openmetrics-text; version=1.0.0; charset=utf-8")], body).into_response()
}

async fn put_object(
    State(app): State<App>,
    path: Segments<(String, String)>,
    request: Request,
) -> Result<StatusCode, ApiError> {
    let (workpack_id, name) = object_path(path)?;
    let (parts, body) = request.into_parts();
    let registry = app.registry().await;
    let (device, bytes, body_sha256) = app.authenticate(&registry, &parts, body, name.max_bytes()).await?;
    App::role(&registry, workpack_id, device.device_id)?;
    if let Some(creation) = check_contents(&registry, workpack_id, name, &device, &bytes)?
        && app.store(move |store| store.get(workpack_id, ObjectName::Event(creation))).await?.is_some()
    {
        return Err(ApiError::Forbidden);
    }
    let payload_len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    app.0.metrics.body_bytes.observe(&BODY_BOUNDS_BYTES, payload_len);
    let now = app.now();
    let outcome = app.store(move |store| store.put_with_sha256(workpack_id, name, &bytes, &body_sha256, now)).await?;
    tracing::info!(%workpack_id, device_id = %device.device_id, object = %name, ?outcome, "put");
    match outcome {
        Put::Created => {
            app.0.metrics.puts_created.fetch_add(1, Ordering::Relaxed);
            Ok(StatusCode::CREATED)
        }
        Put::AlreadyStored => {
            app.0.metrics.puts_duplicate.fetch_add(1, Ordering::Relaxed);
            Ok(StatusCode::OK)
        }
        Put::Conflict => {
            app.0.metrics.puts_conflict.fetch_add(1, Ordering::Relaxed);
            Err(ApiError::Conflict)
        }
        Put::WorkpackDeleted => {
            app.0.metrics.puts_gone.fetch_add(1, Ordering::Relaxed);
            Err(ApiError::Gone)
        }
    }
}

async fn get_object(
    State(app): State<App>,
    path: Segments<(String, String)>,
    request: Request,
) -> Result<Response, ApiError> {
    let (workpack_id, name) = object_path(path)?;
    let (parts, body) = request.into_parts();
    let registry = app.registry().await;
    let (device, _, _) = app.authenticate(&registry, &parts, body, 0).await?;
    App::role(&registry, workpack_id, device.device_id)?;
    let bytes = app.store(move |store| store.get(workpack_id, name)).await?.ok_or(ApiError::NotFound)?;
    app.0.metrics.gets_ok.fetch_add(1, Ordering::Relaxed);
    Ok(([(header::CONTENT_TYPE, "application/octet-stream")], bytes).into_response())
}

async fn set_aside_grant(
    State(app): State<App>,
    path: Segments<(String, String)>,
    request: Request,
) -> Result<StatusCode, ApiError> {
    let (workpack_id, name) = object_path(path)?;
    let seen = request.uri().query().and_then(|query| query.strip_prefix("seen="));
    let seen = seen.and_then(|hex| Sha256Hex::parse(hex).ok()).ok_or(ApiError::BadRequest)?;
    let (parts, body) = request.into_parts();
    let registry = app.registry().await;
    let (device, _, _) = app.authenticate(&registry, &parts, body, 0).await?;
    let role = App::role(&registry, workpack_id, device.device_id)?;
    let may = match name {
        // The Authority's PC takes out what is left of a PC that the registry no longer lists here (ADR-0086).
        ObjectName::KeyGrant { device_id, .. } => {
            device_id == device.device_id
                || role == Role::Authority && App::role(&registry, workpack_id, device_id).is_err()
        }
        // Nobody holds the recovery key day to day, so its grant follows a change of the kit through the PC that
        // writes it (ADR-0085).
        ObjectName::RecoveryGrant { .. } => role == Role::Authority,
        _ => false,
    };
    if !may {
        return Err(ApiError::Forbidden);
    }
    let set_aside = app
        .store(move |store| match store.get(workpack_id, name)? {
            Some(stored) if Sha256Hex::from_digest(digest::sha256(&stored)) == seen => {
                store.set_aside(workpack_id, name, &stored).map(|()| true)
            }
            _ => Ok(false),
        })
        .await?;
    if set_aside {
        tracing::info!(%workpack_id, device_id = %device.device_id, object = %name, "set aside");
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn get_index(State(app): State<App>, path: Segments<String>, request: Request) -> Result<Response, ApiError> {
    let workpack_id = workpack_path(path)?;
    let after = match request.uri().query() {
        None => None,
        Some(query) => Some(query.strip_prefix("after=").and_then(canonical).ok_or(ApiError::BadRequest)?),
    };
    let (parts, body) = request.into_parts();
    let registry = app.registry().await;
    let (device, _, _) = app.authenticate(&registry, &parts, body, 0).await?;
    App::role(&registry, workpack_id, device.device_id)?;
    let mut entries = app.store(move |store| store.index(workpack_id, after, INDEX_PAGE + 1)).await?;
    let more = entries.len() > INDEX_PAGE;
    entries.truncate(INDEX_PAGE);
    let next = entries.last().filter(|_| more).map(|last| last.stored_at.to_string());
    let items: Vec<_> = entries
        .iter()
        .map(|entry| serde_json::json!({ "name": entry.name.to_string(), "size": entry.size, "stored_at": entry.stored_at }))
        .collect();
    let body =
        serde_json::to_vec(&serde_json::json!({ "items": items, "next": next })).map_err(|_| ApiError::Internal)?;
    Ok(([(header::CONTENT_TYPE, "application/json")], body).into_response())
}

async fn delete_workpack(
    State(app): State<App>,
    path: Segments<String>,
    request: Request,
) -> Result<StatusCode, ApiError> {
    let workpack_id = workpack_path(path)?;
    let (parts, body) = request.into_parts();
    let registry = app.registry().await;
    let (device, _, _) = app.authenticate(&registry, &parts, body, 0).await?;
    if App::role(&registry, workpack_id, device.device_id)? != Role::Authority {
        return Err(ApiError::Forbidden);
    }
    app.store(move |store| store.delete(workpack_id)).await?;
    app.0.metrics.deletes_ok.fetch_add(1, Ordering::Relaxed);
    tracing::info!(%workpack_id, device_id = %device.device_id, "work pack deleted");
    Ok(StatusCode::NO_CONTENT)
}
