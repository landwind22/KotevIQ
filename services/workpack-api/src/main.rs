//! Runs the hosted Work Pack API.
//!
//! Configuration comes from the environment:
//!
//! - `KOTEV_DATA_DIR`: the folder that holds the stored ciphertext (or the Sia index). Required.
//! - `KOTEV_REGISTRY`: the registry JSON file (see `kotev_workpack_api::registry`). Required.
//! - `KOTEV_LISTEN`: the address to listen on. Default `127.0.0.1:8080`.
//! - `KOTEV_STORE`: storage backend (`fs`, the default, or `sia-sim` for the ephemeral local Sia
//!   simulator behind `SiaStore`, ADR-0056).
//!
//! The server speaks plain HTTP. Run it behind a reverse proxy that terminates TLS, and pass
//! the request path and query through unchanged, because the signature covers them.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use kotev_workpack_api::registry::RegistryError;
use kotev_workpack_api::{App, FsStore, InMemorySiaClient, Registry, SiaConfig, SiaStore, Store, StoreError, router};

#[derive(Debug, thiserror::Error)]
enum StartError {
    #[error("environment variable {0} is not set")]
    Missing(&'static str),
    #[error("unknown KOTEV_STORE backend (expected fs or sia-sim)")]
    UnknownStore,
    #[error("cannot read the registry file: {0}")]
    RegistryUnreadable(std::io::ErrorKind),
    #[error(transparent)]
    Registry(#[from] RegistryError),
    #[error("cannot open the data folder: {0}")]
    Store(#[from] StoreError),
    #[error("server failed: {0}")]
    Serve(std::io::ErrorKind),
}

fn required(name: &'static str) -> Result<PathBuf, StartError> {
    std::env::var_os(name).map(PathBuf::from).ok_or(StartError::Missing(name))
}

fn system_clock() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
}

async fn run() -> Result<(), StartError> {
    let data_dir = required("KOTEV_DATA_DIR")?;
    let registry_file = required("KOTEV_REGISTRY")?;
    let listen = std::env::var("KOTEV_LISTEN").unwrap_or_else(|_| "127.0.0.1:8080".to_owned());

    let registry_bytes = std::fs::read(registry_file).map_err(|error| StartError::RegistryUnreadable(error.kind()))?;
    let registry = Registry::from_json(&registry_bytes)?;
    let backend = std::env::var("KOTEV_STORE").unwrap_or_else(|_| "fs".to_owned());
    let store: Arc<dyn Store> = match backend.as_str() {
        "fs" => Arc::new(FsStore::open(&data_dir)?),
        // `sia-sim` pairs an in-memory index with `InMemorySiaClient` so index and simulated blobs
        // share one ephemeral lifetime across restarts.
        "sia-sim" => Arc::new(SiaStore::in_memory(Arc::new(InMemorySiaClient::new(SiaConfig::default())))),
        _ => return Err(StartError::UnknownStore),
    };
    let app = App::new(registry, store, Arc::new(system_clock));

    let listener = tokio::net::TcpListener::bind(&listen).await.map_err(|error| StartError::Serve(error.kind()))?;
    tracing::info!(%listen, %backend, "work pack api listening");
    axum::serve(listener, router(app)).await.map_err(|error| StartError::Serve(error.kind()))
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt().with_target(false).init();
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "work pack api stopped");
            ExitCode::FAILURE
        }
    }
}
