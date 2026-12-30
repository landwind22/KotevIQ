//! End-to-end verification of production Sia storage via Sia's `S3d` / `renterd` S3-compatible
//! gateway (`SiaS3dClient` + `SiaStore`), hot-reloadable `RegistrySource`, per-WorkPack `FsStore`
//! locking, and Prometheus `/metrics` exposition (ADR-0056).
#![allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

use std::collections::HashMap;
use std::io::ErrorKind;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::put;
use kotev_crypto::DeviceIdentity;
use kotev_crypto::entropy::SeededEntropy;
use kotev_domain::ids::{DeviceId, EventId, WorkpackId};
use kotev_testkit::fixtures::{id, workpack};
use kotev_workpack_api::{
    App, ObjectName, Put, RegistrySource, SiaConfig, SiaS3dClient, SiaS3dConfig, SiaStore, Store as _, router,
};
use serde_json::json;
use tokio::net::TcpListener;
use tower::ServiceExt as _;
use zeroize::Zeroizing;

#[derive(Default)]
struct MockS3dState {
    objects: Mutex<HashMap<String, Vec<u8>>>,
    puts: Mutex<u64>,
    deletes: Mutex<u64>,
}

async fn mock_put(
    State(state): State<Arc<MockS3dState>>,
    Path((bucket, key)): Path<(String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> StatusCode {
    let auth = headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or_default();
    let hash = headers.get("x-amz-content-sha256").and_then(|v| v.to_str().ok()).unwrap_or_default();
    if !auth.starts_with("AWS4-HMAC-SHA256 Credential=sia-test-access/") || hash.len() != 64 {
        return StatusCode::FORBIDDEN;
    }
    state.objects.lock().unwrap().insert(format!("{bucket}/{key}"), body.to_vec());
    *state.puts.lock().unwrap() += 1;
    StatusCode::OK
}

async fn mock_get(
    State(state): State<Arc<MockS3dState>>,
    Path((bucket, key)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Bytes, StatusCode> {
    let auth = headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or_default();
    if !auth.starts_with("AWS4-HMAC-SHA256 Credential=sia-test-access/") {
        return Err(StatusCode::FORBIDDEN);
    }
    state.objects.lock().unwrap().get(&format!("{bucket}/{key}")).cloned().map(Bytes::from).ok_or(StatusCode::NOT_FOUND)
}

async fn mock_delete(
    State(state): State<Arc<MockS3dState>>,
    Path((bucket, key)): Path<(String, String)>,
    headers: HeaderMap,
) -> StatusCode {
    let auth = headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or_default();
    if !auth.starts_with("AWS4-HMAC-SHA256 Credential=sia-test-access/") {
        return StatusCode::FORBIDDEN;
    }
    state.objects.lock().unwrap().remove(&format!("{bucket}/{key}"));
    *state.deletes.lock().unwrap() += 1;
    StatusCode::NO_CONTENT
}

async fn spawn_mock_s3d() -> (String, Arc<MockS3dState>) {
    let state = Arc::new(MockS3dState::default());
    let app = Router::new()
        .route("/{bucket}/{*key}", put(mock_put).get(mock_get).delete(mock_delete))
        .with_state(Arc::clone(&state));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{addr}"), state)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn adr_0056_sia_s3d_store_roundtrips_restarts_detects_tampering_and_unpins_on_delete() {
    let (endpoint, mock) = spawn_mock_s3d().await;
    let index_dir = tempfile::tempdir().unwrap();
    let cfg = SiaS3dConfig {
        endpoint: endpoint.clone(),
        bucket: "kotev-workpacks".to_owned(),
        region: "us-east-1".to_owned(),
        prefix: "pilot".to_owned(),
        access_key: Zeroizing::new("sia-test-access".to_owned()),
        secret_key: Zeroizing::new("sia-test-secret-key".to_owned()),
        timeout: Duration::from_secs(10),
        allow_insecure_http: false,
        sia_config: SiaConfig::default(),
    };
    let index_path = index_dir.path().to_path_buf();
    let mock_for_tamper = Arc::clone(&mock);

    tokio::task::spawn_blocking(move || {
        let client = Arc::new(SiaS3dClient::new(cfg.clone()).unwrap());
        let store = SiaStore::open(&index_path, Arc::clone(&client)).unwrap();
        let wp: WorkpackId = workpack(77);
        let obj = ObjectName::Event(EventId::from_bytes([0x42; 32]));
        let payload = b"encrypted-workpack-ciphertext-payload";

        assert_eq!(store.put(wp, obj, payload, 1_000).unwrap(), Put::Created);
        assert_eq!(store.put(wp, obj, payload, 1_001).unwrap(), Put::AlreadyStored);
        assert_eq!(store.put(wp, obj, b"different-ciphertext", 1_002).unwrap(), Put::Conflict);
        assert_eq!(store.get(wp, obj).unwrap().as_deref(), Some(&payload[..]));
        assert_eq!(*mock_for_tamper.puts.lock().unwrap(), 1);

        let reopened = SiaStore::open(&index_path, Arc::clone(&client)).unwrap();
        assert_eq!(reopened.get(wp, obj).unwrap().as_deref(), Some(&payload[..]));

        {
            let mut map = mock_for_tamper.objects.lock().unwrap();
            for val in map.values_mut() {
                val[0] ^= 0xFF;
            }
        }
        let err = reopened.get(wp, obj).unwrap_err();
        assert_eq!(err.0, ErrorKind::InvalidData);

        {
            let mut map = mock_for_tamper.objects.lock().unwrap();
            for val in map.values_mut() {
                val.resize(payload.len() + 64, 0xAA);
            }
        }
        let err = reopened.get(wp, obj).unwrap_err();
        assert_eq!(err.0, ErrorKind::InvalidData);

        reopened.delete(wp).unwrap();
        assert!(reopened.get(wp, obj).unwrap().is_none());
        assert_eq!(reopened.put(wp, obj, payload, 2_000).unwrap(), Put::WorkpackDeleted);
        assert_eq!(*mock_for_tamper.deletes.lock().unwrap(), 1);
    })
    .await
    .unwrap();
}

/// The operator has to know that a PC is out before anybody uses it again.
#[tokio::test]
async fn adr_0090_a_request_without_a_signature_makes_the_server_read_a_changed_registry() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("registry.json");
    std::fs::write(&path, br#"{"devices":[],"workpacks":[]}"#).unwrap();
    let store = Arc::new(kotev_workpack_api::MemoryStore::default());
    let service = router(App::with_registry_file(path.clone(), store, Arc::new(|| 1_700_000_000_000)).unwrap());
    let get = async |uri: &str| {
        let request = axum::http::Request::builder().uri(uri).body(axum::body::Body::empty()).unwrap();
        let response = service.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let body = http_body_util::BodyExt::collect(response.into_body()).await.unwrap().to_bytes();
        (status, String::from_utf8(body.to_vec()).unwrap())
    };
    std::fs::write(&path, br#"{"devices":["#).unwrap();
    let errors = "kotev_workpack_registry_reload_errors_total";
    assert!(get("/metrics").await.1.contains(&format!("{errors} 0\n")), "nobody asked for a Work Pack yet");
    let read_again = async |refused: u32| {
        let (status, _) = get(&format!("/v1/workpacks/{}/index", "0".repeat(64))).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let metrics = get("/metrics").await.1;
        assert!(metrics.contains(&format!("{errors} {refused}\n")), "{metrics}");
    };
    // The guide for the operator compares the number before a request with the one after it.
    read_again(1).await;
    read_again(2).await;
    std::fs::write(&path, br#"{"devices":[], "workpacks":[]}"#).unwrap();
    read_again(2).await;
}

#[tokio::test]
async fn registry_hot_reloads_on_disk_change_and_metrics_exposes_counters() {
    let dir = tempfile::tempdir().unwrap();
    let reg_path = dir.path().join("registry.json");
    let dev_a = DeviceIdentity::generate(id(101), &SeededEntropy::new(101)).unwrap().public().unwrap();
    let dev_b = DeviceIdentity::generate(id(102), &SeededEntropy::new(102)).unwrap().public().unwrap();
    let wp = workpack(88);

    let initial = json!({
        "devices": [dev_a],
        "workpacks": [{ "workpack_id": wp, "authority_device_id": id::<DeviceId>(101), "team_device_ids": [] }]
    });
    std::fs::write(&reg_path, serde_json::to_vec(&initial).unwrap()).unwrap();

    let source = RegistrySource::from_file(reg_path.clone()).unwrap();
    assert!(source.current().device(id(102)).is_none());

    let updated = json!({
        "devices": [dev_a, dev_b],
        "workpacks": [{ "workpack_id": wp, "authority_device_id": id::<DeviceId>(101), "team_device_ids": [id::<DeviceId>(102)] }]
    });
    std::fs::write(&reg_path, serde_json::to_vec(&updated).unwrap()).unwrap();
    assert!(source.current().device(id(102)).is_some());

    std::fs::write(&reg_path, b"{broken json").unwrap();
    assert!(source.current().device(id(102)).is_some());

    std::fs::write(&reg_path, serde_json::to_vec(&updated).unwrap()).unwrap();
    let store = Arc::new(kotev_workpack_api::MemoryStore::default());
    let app = App::with_registry_file(reg_path, store, Arc::new(|| 1_700_000_000_000)).unwrap();
    let svc = router(app);

    let health = svc
        .clone()
        .oneshot(axum::http::Request::builder().uri("/healthz").body(axum::body::Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(health.status(), StatusCode::OK);

    let metrics_resp = svc
        .oneshot(axum::http::Request::builder().uri("/metrics").body(axum::body::Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(metrics_resp.status(), StatusCode::OK);
    assert_eq!(
        metrics_resp.headers().get(axum::http::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()),
        Some("application/openmetrics-text; version=1.0.0; charset=utf-8")
    );
    let body = http_body_util::BodyExt::collect(metrics_resp.into_body()).await.unwrap().to_bytes();
    let text = String::from_utf8(body.to_vec()).unwrap();
    // /healthz and /metrics must not pollute kotev_workpack_requests_total.
    assert!(text.contains("kotev_workpack_requests_total 0\n"), "{text}");
    assert!(text.contains("kotev_workpack_puts_created_total 0\n"));
    assert!(text.contains("kotev_workpack_registry_reload_errors_total 0\n"));
    assert!(text.contains("kotev_workpack_http_request_duration_seconds_count 0\n"));
    assert!(text.contains("kotev_workpack_http_body_bytes_count 0\n"));
    assert!(text.ends_with("# EOF\n"));

    let guarded_app = App::with_options(
        RegistrySource::from_static(
            kotev_workpack_api::Registry::from_json(&serde_json::to_vec(&updated).unwrap()).unwrap(),
        ),
        Arc::new(kotev_workpack_api::MemoryStore::default()),
        Arc::new(|| 1_700_000_000_000),
        Some("scrape-secret-2026".to_owned()),
    );
    let guarded = router(guarded_app);
    let unauth = guarded
        .clone()
        .oneshot(axum::http::Request::builder().uri("/metrics").body(axum::body::Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);
    let authed = guarded
        .oneshot(
            axum::http::Request::builder()
                .uri("/metrics")
                .header("authorization", "Bearer scrape-secret-2026")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(authed.status(), StatusCode::OK);

    // SiaStore surfaces Sia GC and tamper counters on /metrics.
    let sia_client = Arc::new(kotev_workpack_api::sia_store::InMemorySiaClient::new(
        kotev_workpack_api::sia_store::SiaConfig::default(),
    ));
    let sia_store = Arc::new(kotev_workpack_api::sia_store::SiaStore::in_memory(sia_client).unwrap());
    let sia_app = App::new(
        kotev_workpack_api::Registry::from_json(&serde_json::to_vec(&updated).unwrap()).unwrap(),
        sia_store,
        Arc::new(|| 1_700_000_000_000),
    );
    let sia_metrics = router(sia_app)
        .oneshot(axum::http::Request::builder().uri("/metrics").body(axum::body::Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(sia_metrics.status(), StatusCode::OK);
    let sia_text =
        String::from_utf8(http_body_util::BodyExt::collect(sia_metrics.into_body()).await.unwrap().to_bytes().to_vec())
            .unwrap();
    assert!(sia_text.contains("kotev_workpack_sia_pending_unpins 0\n"));
    assert!(sia_text.contains("kotev_workpack_sia_gc_drained_total 0\n"));
    assert!(sia_text.contains("kotev_workpack_sia_tamper_detected_total 0\n"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn adr_0056_workpack_api_binary_starts_with_kotev_store_sia_without_tokio_panic() {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    let (endpoint, _mock) = spawn_mock_s3d().await;
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("data");
    let reg_path = dir.path().join("registry.json");
    std::fs::write(&reg_path, br#"{"devices":[],"workpacks":[]}"#).unwrap();

    let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let listen_addr = probe.local_addr().unwrap();
    drop(probe);

    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_kotev-workpack-api"))
        .env("KOTEV_DATA_DIR", &data_dir)
        .env("KOTEV_REGISTRY", &reg_path)
        .env("KOTEV_LISTEN", listen_addr.to_string())
        .env("KOTEV_STORE", "sia")
        .env("KOTEV_SIA_ENDPOINT", &endpoint)
        .env("KOTEV_SIA_BUCKET", "kotev-workpacks")
        .env("KOTEV_SIA_ACCESS_KEY", "sia-test-access")
        .env("KOTEV_SIA_SECRET_KEY", "sia-test-secret-key")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();

    let mut healthy = false;
    for _ in 0..600 {
        if let Ok(Some(status)) = child.try_wait() {
            let mut stderr = String::new();
            if let Some(mut pipe) = child.stderr.take() {
                let _ = std::io::Read::read_to_string(&mut pipe, &mut stderr);
            }
            panic!("kotev-workpack-api exited prematurely with {status}: {stderr}");
        }
        if let Ok(mut stream) = tokio::net::TcpStream::connect(listen_addr).await {
            let req = format!("GET /healthz HTTP/1.1\r\nHost: {listen_addr}\r\nConnection: close\r\n\r\n");
            if stream.write_all(req.as_bytes()).await.is_ok() {
                let mut resp = String::new();
                if stream.read_to_string(&mut resp).await.is_ok() && resp.starts_with("HTTP/1.1 200") {
                    healthy = true;
                    break;
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let _ = child.kill();
    let _ = child.wait();
    assert!(healthy, "kotev-workpack-api did not answer HTTP 200 on /healthz under KOTEV_STORE=sia");
}
