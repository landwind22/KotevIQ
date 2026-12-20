//! The HTTP surface.
//!
//! Each handler checks, in this order: the path, the request signature, membership, and what
//! can be checked of the body without a key. Only then does it touch storage. A device that is
//! not a member gets the same `403` whether or not the Work Pack exists.

use std::collections::HashMap;
use std::fmt;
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

#[derive(Default)]
struct Metrics {
    requests: AtomicU64,
    auth_failed: AtomicU64,
    rate_limited: AtomicU64,
    puts_created: AtomicU64,
    gets_ok: AtomicU64,
    deletes_ok: AtomicU64,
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
        let metrics_token = metrics_token.filter(|t| !t.trim().is_empty()).map(Zeroizing::new);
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
                tracing::error!(%error, "storage failed");
                Err(ApiError::Internal)
            }
            Err(_) => {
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
        .layer(middleware::from_fn_with_state(app.clone(), security_headers_guard))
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
    match app.0.permits.try_acquire() {
        Err(_) => ApiError::Busy.into_response(),
        Ok(_permit) => tokio::time::timeout(REQUEST_TIMEOUT, next.run(request))
            .await
            .unwrap_or_else(|_| ApiError::Timeout.into_response()),
    }
}

async fn security_headers_guard(State(app): State<App>, request: Request, next: Next) -> Response {
    let started = Instant::now();
    let method = request.method().clone();
    app.0.metrics.requests.fetch_add(1, Ordering::Relaxed);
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

async fn metrics(State(app): State<App>, headers: HeaderMap) -> Response {
    if let Some(expected) = &app.0.metrics_token {
        let provided = headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|raw| raw.strip_prefix("Bearer "));
        if !provided.is_some_and(|token| bool::from(token.as_bytes().ct_eq(expected.as_bytes()))) {
            return ApiError::Unauthenticated.into_response();
        }
    }
    let m = &app.0.metrics;
    let body = format!(
        "# TYPE kotev_workpack_requests_total counter\n\
         kotev_workpack_requests_total {}\n\
         # TYPE kotev_workpack_auth_failed_total counter\n\
         kotev_workpack_auth_failed_total {}\n\
         # TYPE kotev_workpack_rate_limited_total counter\n\
         kotev_workpack_rate_limited_total {}\n\
         # TYPE kotev_workpack_puts_created_total counter\n\
         kotev_workpack_puts_created_total {}\n\
         # TYPE kotev_workpack_gets_ok_total counter\n\
         kotev_workpack_gets_ok_total {}\n\
         # TYPE kotev_workpack_deletes_ok_total counter\n\
         kotev_workpack_deletes_ok_total {}\n\
         # TYPE kotev_workpack_registry_reload_errors_total counter\n\
         kotev_workpack_registry_reload_errors_total {}\n",
        m.requests.load(Ordering::Relaxed),
        m.auth_failed.load(Ordering::Relaxed),
        m.rate_limited.load(Ordering::Relaxed),
        m.puts_created.load(Ordering::Relaxed),
        m.gets_ok.load(Ordering::Relaxed),
        m.deletes_ok.load(Ordering::Relaxed),
        app.0.registry.reload_errors(),
    );
    ([(header::CONTENT_TYPE, "text/plain; version=0.0.4; charset=utf-8")], body).into_response()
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
    let now = app.now();
    let outcome = app.store(move |store| store.put_with_sha256(workpack_id, name, &bytes, &body_sha256, now)).await?;
    tracing::info!(%workpack_id, device_id = %device.device_id, object = %name, ?outcome, "put");
    match outcome {
        Put::Created => {
            app.0.metrics.puts_created.fetch_add(1, Ordering::Relaxed);
            Ok(StatusCode::CREATED)
        }
        Put::AlreadyStored => Ok(StatusCode::OK),
        Put::Conflict => Err(ApiError::Conflict),
        Put::WorkpackDeleted => Err(ApiError::Gone),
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
    App::role(&registry, workpack_id, device.device_id)?;
    if !matches!(name, ObjectName::KeyGrant { device_id, .. } if device_id == device.device_id) {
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
