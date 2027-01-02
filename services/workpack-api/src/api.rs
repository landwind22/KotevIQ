//! The HTTP surface.
//!
//! Each handler checks, in this order: the path, the request signature, membership, and what
//! can be checked of the body without a key. Only then does it touch storage. A device that is
//! not a member gets the same `403` whether or not the Work Pack exists.

use std::collections::HashMap;
use std::fmt::{self, Write as _};
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::{Body, Bytes, HttpBody as _};
use axum::extract::rejection::PathRejection;
use axum::extract::{Path, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, put};
use http_body_util::BodyExt as _;
use http_body_util::channel::Channel;
use kotev_crypto::content_key::ContentKeyId;
use kotev_crypto::grant::GrantMeta;
use kotev_crypto::request::{CLOCK_SKEW_CHALLENGE, request_message_for};
use kotev_crypto::{digest, directory, envelope, grant, names, object, team_objects};
use kotev_domain::ids::{DeviceId, EventId, WorkpackId};
use kotev_domain::tender::Sha256Hex;
use kotev_domain::time::UtcMillis;
use sha2::{Digest as _, Sha256};
use subtle::ConstantTimeEq as _;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use zeroize::Zeroizing;

use crate::auth::{self, Claim, MAX_CLOCK_SKEW_MS};
use crate::canonical;
use crate::registry::{Registry, RegistrySource, Role};
use crate::store::{ObjectName, Put, Store, StoreError};

/// A request that takes longer than this is cut off with `408`. An upload gets more time by its
/// declared size: one second for every [`SLOWEST_LINK`] bytes.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);
/// Bytes a second of the slowest link on which a large upload or download still succeeds.
pub const SLOWEST_LINK: usize = 64 * 1024;
/// An upload of which no byte arrives for this long is cut off with `408`, and so is a reply of
/// which the client takes no byte.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(30);
/// Requests served at once, each until its reply is sent. Beyond this the server answers `503` at
/// once instead of queueing.
pub const MAX_CONCURRENT_REQUESTS: usize = 32;
/// The part of [`MAX_CONCURRENT_REQUESTS`] that one device may take, so that a stolen PC does not
/// hold up the others. A PC sends one request after another.
pub const REQUESTS_PER_DEVICE: usize = 8;
/// Memory for the large bodies, sent and received, that are held at once. A request for which
/// there is no room waits for [`ROOM_TIMEOUT`] until another one ends.
// shortcut: a body is held whole; stream it into and out of the store when Work Packs outgrow this.
pub const BODY_MEMORY: usize = 2 * object::MAX_OBJECT_BYTES;
/// A body up to this size takes no part of [`BODY_MEMORY`], so that a few large uploads never
/// hold up the events and keys of the other PCs.
pub const SMALL_BODY: usize = 1024 * 1024;
/// [`BODY_MEMORY`] is handed out in pieces of this many bytes.
const MEMORY_PIECE: usize = 1024;
/// Past this wait for memory the request gets `503`, before its PC gives up on an answer.
pub const ROOM_TIMEOUT: Duration = Duration::from_secs(20);
/// The part of [`BODY_MEMORY`] that one device may take: one body of the largest size.
const MEMORY_PER_DEVICE: usize = object::MAX_OBJECT_BYTES;
/// A longer reply is sent in pieces of this many bytes.
const REPLY_PIECE: usize = 64 * 1024;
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
    shares: Mutex<HashMap<DeviceId, Share>>,
    permits: Arc<Semaphore>,
    memory: Arc<Semaphore>,
    metrics: Metrics,
    metrics_token: Option<Zeroizing<String>>,
}

/// What one device may take of the server.
struct Share {
    /// The time from which its next request is within its rate (GCRA).
    free_at: u64,
    requests: Arc<Semaphore>,
    memory: Arc<Semaphore>,
}

impl Default for Share {
    fn default() -> Self {
        Self {
            free_at: 0,
            requests: Arc::new(Semaphore::new(REQUESTS_PER_DEVICE)),
            memory: Arc::new(Semaphore::new(MEMORY_PER_DEVICE / MEMORY_PIECE)),
        }
    }
}

/// A request whose signature is right, with its place among those that its device may have at once.
struct Caller {
    device_id: DeviceId,
    body_sha256: Sha256Hex,
    memory: Arc<Semaphore>,
    turn: Turn,
}

/// A device's place among the requests that it may have at once. Work on the disk goes on when the client hangs up, so
/// that work holds a copy.
type Turn = Arc<OwnedSemaphorePermit>;

/// Memory for one large body, of the device's part and of the whole.
type Room = [OwnedSemaphorePermit; 2];

/// A body with the room it takes, which is free again once the last copy of the bytes is gone.
struct Held {
    bytes: Vec<u8>,
    _room: Option<Room>,
    _turn: Option<Turn>,
}

impl AsRef<[u8]> for Held {
    fn as_ref(&self) -> &[u8] {
        &self.bytes
    }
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
            shares: Mutex::new(HashMap::new()),
            permits: Arc::new(Semaphore::new(MAX_CONCURRENT_REQUESTS)),
            memory: Arc::new(Semaphore::new(BODY_MEMORY / MEMORY_PIECE)),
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

    /// Every refusal here comes before a byte of the body is read, and the signature is checked
    /// before anything about membership is revealed.
    fn authenticate(&self, registry: &Registry, parts: &Parts) -> Result<Caller, ApiError> {
        let claim = auth::claim(&parts.headers).ok_or_else(|| self.refused("missing or malformed credentials"))?;
        let now = self.now();
        // Before the device is looked up, so that this answer, which has a text of its own, tells nobody which device is
        // listed.
        if now.abs_diff(claim.timestamp) > MAX_CLOCK_SKEW_MS {
            let _ = self.refused("timestamp outside the allowed skew");
            return Err(ApiError::ClockSkew);
        }
        let device = *registry.device(claim.device_id).ok_or_else(|| self.refused("unknown device"))?;
        let path = parts.uri.path_and_query().map_or("", |path| path.as_str());
        let signed_at = i64::try_from(claim.timestamp)
            .ok()
            .and_then(|millis| UtcMillis::new(millis).ok())
            .ok_or_else(|| self.refused("timestamp out of range"))?;
        let message = request_message_for(parts.method.as_str(), path, &claim.body_sha256, signed_at, claim.device_id);
        device.ed25519_public.verify(&message, &claim.signature).map_err(|_| self.refused("bad signature"))?;
        self.take_turn(&claim, now)
    }

    /// Authenticates a request that must carry no body.
    async fn authenticate_without_body(
        &self,
        registry: &Registry,
        parts: &Parts,
        body: Body,
    ) -> Result<Caller, ApiError> {
        let caller = self.authenticate(registry, parts)?;
        self.read_body(&parts.headers, body, 0, &caller).await?;
        Ok(caller)
    }

    fn refused(&self, reason: &'static str) -> ApiError {
        self.0.metrics.auth_failed.fetch_add(1, Ordering::Relaxed);
        tracing::info!(reason, "request refused");
        ApiError::Unauthenticated
    }

    /// Waits until there is memory for a body of `length` bytes. The device's own part comes first,
    /// so that its second body holds nothing while it waits for the first.
    async fn room_for(&self, caller: &Caller, length: usize) -> Result<Option<Room>, ApiError> {
        if length <= SMALL_BODY {
            return Ok(None);
        }
        let pieces = u32::try_from(length.div_ceil(MEMORY_PIECE)).map_err(|_| ApiError::TooLarge)?;
        let until = tokio::time::Instant::now() + ROOM_TIMEOUT;
        let take = async |memory: &Arc<Semaphore>| {
            let taken = tokio::time::timeout_at(until, Arc::clone(memory).acquire_many_owned(pieces)).await;
            taken.map_err(|_| self.busy())?.map_err(|_| ApiError::Internal)
        };
        let of_the_device = take(&caller.memory).await?;
        Ok(Some([of_the_device, take(&self.0.memory).await?]))
    }

    /// Reads the body, which must have the length that the request declares, at most `limit`, and
    /// the hash that the device signed. Its time grows with what arrived and not with what was
    /// declared, so a trickle does not hold the memory of a large body for long.
    async fn read_body(
        &self,
        headers: &HeaderMap,
        mut body: Body,
        limit: usize,
        caller: &Caller,
    ) -> Result<Bytes, ApiError> {
        let declared = match declared_length(headers) {
            None if limit == 0 => 0,
            None => return Err(ApiError::LengthRequired),
            Some(length) => usize::try_from(length).unwrap_or(usize::MAX),
        };
        if declared > limit {
            return Err(ApiError::TooLarge);
        }
        let room = self.room_for(caller, declared).await?;
        let mut bytes = Vec::with_capacity(declared);
        let mut hash = Sha256::new();
        let started = tokio::time::Instant::now();
        while let Some(frame) =
            tokio::time::timeout_at(next_by(started, bytes.len()), body.frame()).await.map_err(|_| self.timed_out())?
        {
            let Ok(data) = frame.map_err(|_| ApiError::BadRequest)?.into_data() else { continue };
            if data.len() > declared - bytes.len() {
                return Err(ApiError::TooLarge);
            }
            hash.update(&data);
            bytes.extend_from_slice(&data);
        }
        if Sha256Hex::from_digest(hash.finalize().into()) != caller.body_sha256 {
            return Err(self.refused("body does not match the signed hash"));
        }
        Ok(Bytes::from_owner(Held { bytes, _room: room, _turn: None }))
    }

    fn timed_out(&self) -> ApiError {
        self.0.metrics.timeouts.fetch_add(1, Ordering::Relaxed);
        ApiError::Timeout
    }

    /// Holds the device to its rate, and to its part of the requests that are served at once.
    fn take_turn(&self, claim: &Claim, now: u64) -> Result<Caller, ApiError> {
        let mut shares = self.0.shares.lock().unwrap_or_else(PoisonError::into_inner);
        if shares.len() > 1024 {
            // Each request that still runs holds a copy of `requests`.
            shares.retain(|_, share| share.free_at > now || Arc::strong_count(&share.requests) > 1);
        }
        let share = shares.entry(claim.device_id).or_default();
        let next = share.free_at.max(now).saturating_add(RATE_INTERVAL_MS);
        if next - now > RATE_BURST * RATE_INTERVAL_MS {
            self.0.metrics.rate_limited.fetch_add(1, Ordering::Relaxed);
            return Err(ApiError::RateLimited);
        }
        share.free_at = next;
        let turn = Arc::clone(&share.requests).try_acquire_owned().map_err(|_| self.busy())?;
        Ok(Caller {
            device_id: claim.device_id,
            body_sha256: claim.body_sha256.clone(),
            memory: Arc::clone(&share.memory),
            turn: Arc::new(turn),
        })
    }

    fn busy(&self) -> ApiError {
        self.0.metrics.concurrency_rejected.fetch_add(1, Ordering::Relaxed);
        ApiError::Busy
    }

    fn role(registry: &Registry, workpack_id: WorkpackId, device_id: DeviceId) -> Result<Role, ApiError> {
        registry.role(workpack_id, device_id).ok_or(ApiError::Forbidden)
    }

    /// Runs a store call on a blocking thread.
    async fn store<T: Send + 'static>(
        &self,
        caller: &Caller,
        call: impl FnOnce(&dyn Store) -> Result<T, StoreError> + Send + 'static,
    ) -> Result<T, ApiError> {
        let (store, turn) = (Arc::clone(&self.0.store), Arc::clone(&caller.turn));
        let call = move || {
            let _turn = turn;
            call(store.as_ref())
        };
        match tokio::task::spawn_blocking(call).await {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(StoreError(ErrorKind::StorageFull | ErrorKind::QuotaExceeded))) => {
                self.0.metrics.store_errors.fetch_add(1, Ordering::Relaxed);
                tracing::error!("the storage is full");
                Err(ApiError::Full)
            }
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
        .route("/readyz", get(readyz))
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
    ClockSkew,
    Forbidden,
    NotFound,
    MethodNotAllowed,
    Timeout,
    Conflict,
    Gone,
    LengthRequired,
    TooLarge,
    RateLimited,
    Internal,
    Busy,
    Full,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, code) = match self {
            Self::BadRequest => (StatusCode::BAD_REQUEST, "bad_request"),
            Self::Unauthenticated => (StatusCode::UNAUTHORIZED, "unauthenticated"),
            Self::ClockSkew => (StatusCode::UNAUTHORIZED, "clock_skew"),
            Self::Forbidden => (StatusCode::FORBIDDEN, "forbidden"),
            Self::NotFound => (StatusCode::NOT_FOUND, "not_found"),
            Self::MethodNotAllowed => (StatusCode::METHOD_NOT_ALLOWED, "method_not_allowed"),
            Self::Timeout => (StatusCode::REQUEST_TIMEOUT, "timeout"),
            Self::Conflict => (StatusCode::CONFLICT, "conflict"),
            Self::Gone => (StatusCode::GONE, "gone"),
            Self::LengthRequired => (StatusCode::LENGTH_REQUIRED, "length_required"),
            Self::TooLarge => (StatusCode::PAYLOAD_TOO_LARGE, "too_large"),
            Self::RateLimited => (StatusCode::TOO_MANY_REQUESTS, "rate_limited"),
            Self::Internal => (StatusCode::INTERNAL_SERVER_ERROR, "internal"),
            Self::Busy => (StatusCode::SERVICE_UNAVAILABLE, "busy"),
            Self::Full => (StatusCode::INSUFFICIENT_STORAGE, "full"),
        };
        let mut response =
            (status, [(header::CONTENT_TYPE, "application/json")], format!(r#"{{"error":"{code}"}}"#)).into_response();
        let headers = response.headers_mut();
        match self {
            Self::Unauthenticated => {
                headers.insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("KotevSignature"));
            }
            Self::ClockSkew => {
                headers.insert(header::WWW_AUTHENTICATE, HeaderValue::from_static(CLOCK_SKEW_CHALLENGE));
            }
            Self::RateLimited | Self::Busy => {
                headers.insert(header::RETRY_AFTER, HeaderValue::from_static("1"));
            }
            _ => {}
        }
        response
    }
}

fn declared_length(headers: &HeaderMap) -> Option<u64> {
    headers.get(header::CONTENT_LENGTH)?.to_str().ok()?.parse().ok()
}

/// How long a body of `length` bytes may take: longer for a large one, so that a slow link can finish it.
fn time_for(length: u64) -> Duration {
    let largest = u64::try_from(object::MAX_OBJECT_BYTES).unwrap_or(u64::MAX);
    REQUEST_TIMEOUT + Duration::from_secs(length.min(largest) / u64::try_from(SLOWEST_LINK).unwrap_or(u64::MAX))
}

/// When the next piece of a body has to be there, after `done` bytes of it since `started`.
fn next_by(started: tokio::time::Instant, done: usize) -> tokio::time::Instant {
    let in_time = started + time_for(u64::try_from(done).unwrap_or(u64::MAX));
    in_time.min(tokio::time::Instant::now() + IDLE_TIMEOUT)
}

/// Sends a reply of more than one piece on in pieces, and keeps `permit` until the client has taken
/// the last one. A client that takes nothing, or takes too long, gets no more, so its reply frees
/// the memory.
fn send_in_time(response: Response, permit: OwnedSemaphorePermit) -> Response {
    let (mut parts, mut body) = response.into_parts();
    let length = body.size_hint().exact().unwrap_or(0);
    if length <= u64::try_from(REPLY_PIECE).unwrap_or(u64::MAX) {
        return Response::from_parts(parts, body);
    }
    parts.headers.insert(header::CONTENT_LENGTH, length.into());
    let (mut sender, pieces) = Channel::<Bytes, axum::Error>::new(1);
    tokio::spawn(async move {
        let _permit = permit;
        let (started, mut taken) = (tokio::time::Instant::now(), 0);
        while let Some(Ok(frame)) = body.frame().await {
            for piece in frame.data_ref().map_or(&[][..], AsRef::as_ref).chunks(REPLY_PIECE) {
                // A copy, because a part of the whole would keep the whole in memory.
                let sending = sender.send_data(Bytes::copy_from_slice(piece));
                let sent = tokio::time::timeout_at(next_by(started, taken), sending).await;
                if !matches!(sent, Ok(Ok(()))) {
                    return sender.abort(axum::Error::new(std::io::Error::from(ErrorKind::TimedOut)));
                }
                taken += piece.len();
            }
        }
    });
    Response::from_parts(parts, Body::new(pieces))
}

async fn concurrency_guard(State(app): State<App>, request: Request, next: Next) -> Response {
    let started = Instant::now();
    app.0.metrics.requests.fetch_add(1, Ordering::Relaxed);
    let response = match Arc::clone(&app.0.permits).try_acquire_owned() {
        Err(_) => app.busy().into_response(),
        Ok(permit) => {
            app.0.metrics.in_flight.fetch_add(1, Ordering::Relaxed);
            let _guard = InFlightGuard(&app.0.metrics.in_flight);
            let allowed = time_for(declared_length(request.headers()).unwrap_or(0));
            match tokio::time::timeout(allowed, next.run(request)).await {
                Ok(response) => send_in_time(response, permit),
                Err(_) => app.timed_out().into_response(),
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
    caller_device_id: DeviceId,
    name: ObjectName,
    bytes: &[u8],
) -> Result<Option<EventId>, ApiError> {
    match name {
        // Any member may bring an envelope that a device of the Work Pack signed: after a restore
        // the PCs that hold the events of a lost PC put them back (ADR-0090). The fields must
        // hash to the name in the path, so one name never holds two events.
        ObjectName::Event(event_id) => {
            match envelope::verify(bytes, workpack_id, event_id, &registry.authors(workpack_id)) {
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
        ObjectName::Offers { device_id, written_at } => {
            if caller_device_id != device_id {
                return Err(ApiError::Forbidden);
            }
            team_objects::verify_offers(bytes, workpack_id, device_id, written_at, &registry.members(workpack_id))
                .map(|_| None)
                .map_err(team_object_error)
        }
        ObjectName::AlertAddress { device_id, saved_at } => {
            if caller_device_id != device_id {
                return Err(ApiError::Forbidden);
            }
            team_objects::verify_alert_address(bytes, device_id, saved_at, &registry.members(workpack_id))
                .map(|_| None)
                .map_err(team_object_error)
        }
        ObjectName::StandbyPc { updated_at } => {
            let authority = registry.authority(workpack_id).ok_or(ApiError::Forbidden)?;
            if caller_device_id != authority.device_id {
                return Err(ApiError::Forbidden);
            }
            let file = team_objects::verify_standby_pc(bytes, updated_at, authority).map_err(team_object_error)?;
            if let Some(named) = file.device_id
                && !registry.is_team_member_of_authority(authority.device_id, named)
            {
                return Err(ApiError::BadRequest);
            }
            Ok(None)
        }
        ObjectName::StandbyDelivery { device_id, updated_at } => {
            let authority = registry.authority(workpack_id).ok_or(ApiError::Forbidden)?;
            if caller_device_id != authority.device_id {
                return Err(ApiError::Forbidden);
            }
            let file = team_objects::verify_standby_delivery(bytes, device_id, updated_at, authority)
                .map_err(team_object_error)?;
            if registry.role(workpack_id, file.device_id) != Some(Role::Team) {
                return Err(ApiError::BadRequest);
            }
            Ok(None)
        }
        ObjectName::ReminderAttempts { device_id, updated_at } => {
            if caller_device_id != device_id {
                return Err(ApiError::Forbidden);
            }
            team_objects::verify_sealed_attempts(
                bytes,
                workpack_id,
                device_id,
                updated_at,
                &registry.members(workpack_id),
            )
            .map(|_| None)
            .map_err(team_object_error)
        }
        ObjectName::DecisionTrail { device_id, written_at } => {
            if caller_device_id != device_id {
                return Err(ApiError::Forbidden);
            }
            team_objects::verify_decision_trail(
                bytes,
                workpack_id,
                device_id,
                written_at,
                &registry.members(workpack_id),
            )
            .map(|_| None)
            .map_err(team_object_error)
        }
    }
}

const fn team_object_error(error: kotev_crypto::PortError) -> ApiError {
    if matches!(error.kind, kotev_crypto::PortErrorKind::Denied) { ApiError::Forbidden } else { ApiError::BadRequest }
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

/// Whether an upload would be stored now. A monitor asks this, because `/healthz` stays `200`
/// while the storage is full or gone.
async fn readyz(State(app): State<App>) -> StatusCode {
    let store = Arc::clone(&app.0.store);
    match tokio::task::spawn_blocking(move || store.ready()).await {
        Ok(Ok(())) => StatusCode::OK,
        _ => StatusCode::SERVICE_UNAVAILABLE,
    }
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

fn write_free_space(body: &mut String, free: u64) {
    let _ = write!(
        body,
        "# HELP kotev_workpack_store_free_bytes Free space on the storage.\n\
         # TYPE kotev_workpack_store_free_bytes gauge\n\
         # UNIT kotev_workpack_store_free_bytes bytes\n\
         kotev_workpack_store_free_bytes {free}\n"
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
    let store = tokio::task::spawn_blocking(move || (store.free_bytes(), store.metrics_snapshot())).await;
    let (free, sia) = store.unwrap_or_default();
    free.inspect(|free| write_free_space(&mut body, *free));
    sia.inspect(|sia| write_sia_metrics(&mut body, *sia));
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
    let caller = app.authenticate(&registry, &parts)?;
    App::role(&registry, workpack_id, caller.device_id)?;
    let bytes = app.read_body(&parts.headers, body, name.max_bytes(), &caller).await?;
    // The upload can have taken half an hour, and the PC can have left the team meanwhile.
    let registry = app.registry().await;
    App::role(&registry, workpack_id, caller.device_id)?;
    if let Some(creation) = check_contents(&registry, workpack_id, caller.device_id, name, &bytes)?
        && app.store(&caller, move |store| store.get(workpack_id, ObjectName::Event(creation))).await?.is_some()
    {
        return Err(ApiError::Forbidden);
    }
    let payload_len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    app.0.metrics.body_bytes.observe(&BODY_BOUNDS_BYTES, payload_len);
    let now = app.now();
    let (device_id, body_sha256) = (caller.device_id, caller.body_sha256.clone());
    let outcome =
        app.store(&caller, move |store| store.put_with_sha256(workpack_id, name, &bytes, &body_sha256, now)).await?;
    tracing::info!(%workpack_id, %device_id, object = %name, ?outcome, "put");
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
    let caller = app.authenticate_without_body(&registry, &parts, body).await?;
    App::role(&registry, workpack_id, caller.device_id)?;
    let size = app.store(&caller, move |store| store.size(workpack_id, name)).await?.ok_or(ApiError::NotFound)?;
    let room = app.room_for(&caller, usize::try_from(size).unwrap_or(usize::MAX)).await?;
    let turn = Arc::clone(&caller.turn);
    let hold = move |bytes| Held { bytes, _room: room, _turn: Some(turn) };
    let stored = app.store(&caller, move |store| Ok(store.get(workpack_id, name)?.map(hold))).await?;
    let bytes = Bytes::from_owner(stored.ok_or(ApiError::NotFound)?);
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
    let caller = app.authenticate_without_body(&registry, &parts, body).await?;
    let role = App::role(&registry, workpack_id, caller.device_id)?;
    let may = match name {
        // The Authority's PC takes out what is left of a PC that the registry no longer lists here (ADR-0086).
        ObjectName::KeyGrant { device_id, .. } => {
            device_id == caller.device_id
                || role == Role::Authority && App::role(&registry, workpack_id, device_id).is_err()
        }
        // Nobody holds the recovery key day to day (ADR-0085), and standby deliveries are sealed by the Authority, so
        // both follow the PC that writes them.
        ObjectName::RecoveryGrant { .. } | ObjectName::StandbyDelivery { .. } => role == Role::Authority,
        _ => false,
    };
    if !may {
        return Err(ApiError::Forbidden);
    }
    let set_aside = app
        .store(&caller, move |store| match store.get(workpack_id, name)? {
            Some(stored) if Sha256Hex::from_digest(digest::sha256(&stored)) == seen => {
                store.set_aside(workpack_id, name, &stored).map(|()| true)
            }
            _ => Ok(false),
        })
        .await?;
    if set_aside {
        tracing::info!(%workpack_id, device_id = %caller.device_id, object = %name, "set aside");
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
    let caller = app.authenticate_without_body(&registry, &parts, body).await?;
    App::role(&registry, workpack_id, caller.device_id)?;
    let turn = Arc::clone(&caller.turn);
    let mut entries = app.store(&caller, move |store| store.index(workpack_id, after, INDEX_PAGE + 1)).await?;
    let more = entries.len() > INDEX_PAGE;
    entries.truncate(INDEX_PAGE);
    let next = entries.last().filter(|_| more).map(|last| last.stored_at.to_string());
    let items: Vec<_> = entries
        .iter()
        .map(|entry| serde_json::json!({ "name": entry.name.to_string(), "size": entry.size, "stored_at": entry.stored_at }))
        .collect();
    let body =
        serde_json::to_vec(&serde_json::json!({ "items": items, "next": next })).map_err(|_| ApiError::Internal)?;
    // The request counts until its reply was read, or one PC could fill all the places with replies that it leaves.
    let bytes = Bytes::from_owner(Held { bytes: body, _room: None, _turn: Some(turn) });
    Ok(([(header::CONTENT_TYPE, "application/json")], bytes).into_response())
}

async fn delete_workpack(
    State(app): State<App>,
    path: Segments<String>,
    request: Request,
) -> Result<StatusCode, ApiError> {
    let workpack_id = workpack_path(path)?;
    let (parts, body) = request.into_parts();
    let registry = app.registry().await;
    let caller = app.authenticate_without_body(&registry, &parts, body).await?;
    if App::role(&registry, workpack_id, caller.device_id)? != Role::Authority {
        return Err(ApiError::Forbidden);
    }
    app.store(&caller, move |store| store.delete(workpack_id)).await?;
    app.0.metrics.deletes_ok.fetch_add(1, Ordering::Relaxed);
    tracing::info!(%workpack_id, device_id = %caller.device_id, "work pack deleted");
    Ok(StatusCode::NO_CONTENT)
}
