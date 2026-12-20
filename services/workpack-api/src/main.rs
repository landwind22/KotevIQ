//! Runs the hosted Work Pack API.
//!
//! Configuration comes from the environment:
//!
//! - `KOTEV_DATA_DIR`: the folder that holds the stored ciphertext (or the Sia index). Required.
//! - `KOTEV_REGISTRY`: the registry JSON file (see `kotev_workpack_api::registry`). Required.
//! - `KOTEV_LISTEN`: the address to listen on. Default `127.0.0.1:8080`.
//! - `KOTEV_STORE`: storage backend (`sia` / `sia-s3d` for production Sia `S3d`/`renterd` gateway
//!   behind `SiaStore`, `sia-sim` for the deterministic local Sia simulator, or `fs` for local
//!   filesystem storage, ADR-0056).
//! - When `KOTEV_STORE=sia` or `sia-s3d`: `KOTEV_SIA_ENDPOINT`, `KOTEV_SIA_BUCKET`,
//!   `KOTEV_SIA_ACCESS_KEY`, `KOTEV_SIA_SECRET_KEY` (and optional `KOTEV_SIA_REGION`, `KOTEV_SIA_PREFIX`).
//!
//! The server speaks plain HTTP. Run it behind a reverse proxy that terminates TLS, and pass
//! the request path and query through unchanged, because the signature covers them.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kotev_workpack_api::{
    App, FsStore, InMemorySiaClient, RegistrySource, SiaConfig, SiaS3dClient, SiaS3dConfig, SiaStore, Store,
    StoreError, router,
};

const PENDING_UNPIN_SWEEP_INTERVAL: Duration = Duration::from_secs(300);

struct SiaUnpinSweeper {
    stop_when_dropped: Sender<()>,
    thread: JoinHandle<()>,
}

impl SiaUnpinSweeper {
    fn start(store: Arc<SiaStore<SiaS3dClient>>, every: Duration) -> Result<Self, StartError> {
        let (stop_when_dropped, stopped) = mpsc::channel::<()>();
        let thread = thread::Builder::new()
            .name("kotev-sia-unpin-gc".into())
            .spawn(move || {
                while stopped.recv_timeout(every) == Err(RecvTimeoutError::Timeout) {
                    match store.drain_pending_unpins() {
                        Ok(0) => {}
                        Ok(cleared) => tracing::info!(cleared, "drained pending Sia unpins"),
                        Err(error) => tracing::warn!(%error, "periodic Sia pending-unpin drain failed"),
                    }
                }
            })
            .map_err(|error| StartError::Serve(error.kind()))?;
        Ok(Self { stop_when_dropped, thread })
    }

    fn stop(self) {
        drop(self.stop_when_dropped);
        let _ = self.thread.join();
    }
}

#[derive(Debug, thiserror::Error)]
enum StartError {
    #[error("environment variable {0} is not set")]
    Missing(&'static str),
    #[error("unknown KOTEV_STORE backend (expected sia, sia-s3d, sia-sim, or fs)")]
    UnknownStore,
    #[error("cannot load the registry file: {0}")]
    RegistryUnreadable(std::io::ErrorKind),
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

async fn serve(app: App, listen: String, backend: String) -> Result<(), StartError> {
    let listener = tokio::net::TcpListener::bind(&listen).await.map_err(|error| StartError::Serve(error.kind()))?;
    tracing::info!(%listen, %backend, "work pack api listening");
    axum::serve(listener, router(app)).await.map_err(|error| StartError::Serve(error.kind()))
}

fn run() -> Result<(), StartError> {
    let data_dir = required("KOTEV_DATA_DIR")?;
    let registry_file = required("KOTEV_REGISTRY")?;
    let listen = std::env::var("KOTEV_LISTEN").unwrap_or_else(|_| "127.0.0.1:8080".to_owned());

    let backend = std::env::var("KOTEV_STORE").unwrap_or_else(|_| "sia-sim".to_owned());
    // Construct blocking HTTP clients outside Tokio so reqwest::blocking neither initializes
    // nor drops an inner runtime on a Tokio worker thread.
    let (store, sia_gc): (Arc<dyn Store>, Option<Arc<SiaStore<SiaS3dClient>>>) = match backend.as_str() {
        "sia" | "sia-s3d" => {
            let cfg = SiaS3dConfig::from_env().map_err(StartError::Missing)?;
            let client = Arc::new(SiaS3dClient::new(cfg)?);
            let sia_store = Arc::new(SiaStore::open(&data_dir, client)?);
            let sia_gc = Arc::clone(&sia_store);
            (sia_store, Some(sia_gc))
        }
        "sia-sim" => (Arc::new(SiaStore::in_memory(Arc::new(InMemorySiaClient::new(SiaConfig::default())))?), None),
        "fs" => (Arc::new(FsStore::open(&data_dir)?), None),
        _ => return Err(StartError::UnknownStore),
    };
    let registry_source =
        RegistrySource::from_file(registry_file).map_err(|error| StartError::RegistryUnreadable(error.kind()))?;
    if let Some(sia_store) = &sia_gc {
        match sia_store.drain_pending_unpins() {
            Ok(0) => {}
            Ok(cleared) => tracing::info!(cleared, "drained pending Sia unpins on startup"),
            Err(error) => tracing::warn!(%error, "startup Sia pending-unpin drain failed"),
        }
    }
    let app = App::with_options(
        registry_source,
        Arc::clone(&store),
        Arc::new(system_clock),
        std::env::var("KOTEV_METRICS_TOKEN").ok(),
    );

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|error| StartError::Serve(error.kind()))?;
    let unpin_sweeper = sia_gc
        .as_ref()
        .map(|sia_store| SiaUnpinSweeper::start(Arc::clone(sia_store), PENDING_UNPIN_SWEEP_INTERVAL))
        .transpose()?;
    let result = rt.block_on(serve(app.clone(), listen, backend));
    drop(rt);
    if let Some(sweeper) = unpin_sweeper {
        sweeper.stop();
    }
    drop(app);
    drop(sia_gc);
    drop(store);
    result
}

fn main() -> ExitCode {
    tracing_subscriber::fmt().with_target(false).init();
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "work pack api stopped");
            ExitCode::FAILURE
        }
    }
}
