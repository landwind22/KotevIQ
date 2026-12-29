//! Runs the hosted Work Pack API.
//!
//! Configuration comes from the environment:
//!
//! - `KOTEV_DATA_DIR`: the folder that holds the stored ciphertext (or the Sia index). Required.
//! - `KOTEV_REGISTRY`: the registry JSON file (see `kotev_workpack_api::registry`). Required.
//! - `KOTEV_LISTEN`: the address to listen on. Default `127.0.0.1:8080`.
//! - `KOTEV_STORE`: storage backend. Required. `fs` for a local folder, `sia` / `sia-s3d` for a Sia
//!   `S3d`/`renterd` gateway behind `SiaStore`, or `sia-sim` for the local Sia simulator, which
//!   keeps everything in memory and loses it when the server stops (ADR-0056).
//! - `RUST_LOG`: `off`, `error`, `warn` or `info`. Default `info`, which is also the most it shows,
//!   because the finer messages of a library can name a path.
//! - When `KOTEV_STORE=sia` or `sia-s3d`: `KOTEV_SIA_ENDPOINT`, `KOTEV_SIA_BUCKET`,
//!   `KOTEV_SIA_ACCESS_KEY`, `KOTEV_SIA_SECRET_KEY` (and optional `KOTEV_SIA_REGION`, `KOTEV_SIA_PREFIX`).
//!
//! The server speaks plain HTTP. Run it behind a reverse proxy that terminates TLS, and pass
//! the request path and query through unchanged, because the signature covers them.
//!
//! On `SIGTERM` it takes no new request and gives those that run [`DRAIN_TIME`] to end.

use std::io::{Read as _, Write as _};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs as _};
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
use tokio::sync::oneshot;
use tracing_subscriber::filter::LevelFilter;

const PENDING_UNPIN_SWEEP_INTERVAL: Duration = Duration::from_secs(300);
const HEALTHCHECK_TIMEOUT: Duration = Duration::from_secs(2);
/// How long the running requests may go on after the order to stop. A PC repeats one that is cut off.
const DRAIN_TIME: Duration = Duration::from_secs(20);
/// How long the storage calls of the requests that were cut off may still take.
const STORE_TIME: Duration = Duration::from_secs(5);

fn healthcheck_target(listen: &str) -> Option<SocketAddr> {
    let addr = listen.parse::<SocketAddr>().ok().or_else(|| listen.to_socket_addrs().ok()?.next())?;
    let ip = match addr.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(ip) if ip.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        other => other,
    };
    Some(SocketAddr::new(ip, addr.port()))
}

fn check_health(listen: &str) -> bool {
    let Some(target) = healthcheck_target(listen) else {
        return false;
    };
    let Ok(mut stream) = TcpStream::connect_timeout(&target, HEALTHCHECK_TIMEOUT) else {
        return false;
    };
    if stream.set_read_timeout(Some(HEALTHCHECK_TIMEOUT)).is_err()
        || stream.set_write_timeout(Some(HEALTHCHECK_TIMEOUT)).is_err()
    {
        return false;
    }
    if stream.write_all(b"GET /healthz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").is_err() {
        return false;
    }
    let mut buf = [0u8; 32];
    let mut filled = 0usize;
    while filled < buf.len() {
        match stream.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => {
                filled += n;
                if buf[..filled].contains(&b'\n') {
                    break;
                }
            }
            Err(_) => {
                if buf[..filled].contains(&b'\n') {
                    break;
                }
                return false;
            }
        }
    }
    buf[..filled].starts_with(b"HTTP/1.1 200") || buf[..filled].starts_with(b"HTTP/1.0 200")
}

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
    std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from).ok_or(StartError::Missing(name))
}

fn system_clock() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
}

async fn serve(app: App, listen: String, backend: String) -> Result<(), StartError> {
    let listener = tokio::net::TcpListener::bind(&listen).await.map_err(|error| StartError::Serve(error.kind()))?;
    tracing::info!(%listen, %backend, "work pack api listening");
    let (stopping, stopped) = oneshot::channel();
    let server = axum::serve(listener, router(app)).with_graceful_shutdown(async move {
        stop_requested().await;
        tracing::info!("stopping: no new requests");
        let _ = stopping.send(());
    });
    let time_is_up = async {
        let _ = stopped.await;
        tokio::time::sleep(DRAIN_TIME).await;
    };
    tokio::select! {
        result = server.into_future() => result.map_err(|error| StartError::Serve(error.kind())),
        () = time_is_up => {
            tracing::warn!("requests were still running and were cut off");
            Ok(())
        }
    }
}

/// Waits for `SIGTERM`, with which a container is stopped, or for Ctrl+C. As the first process of a
/// container the server must handle the signal itself, or it is killed in the middle of its work.
async fn stop_requested() {
    let interrupt = async {
        if tokio::signal::ctrl_c().await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signals) => drop(signals.recv().await),
            Err(_) => std::future::pending().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = interrupt => {}
        () = terminate => {}
    }
}

fn run() -> Result<(), StartError> {
    let data_dir = required("KOTEV_DATA_DIR")?;
    let registry_file = required("KOTEV_REGISTRY")?;
    let listen = std::env::var("KOTEV_LISTEN").unwrap_or_else(|_| "127.0.0.1:8080".to_owned());

    let backend = required("KOTEV_STORE")?.to_string_lossy().into_owned();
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
        "sia-sim" => {
            tracing::warn!("the simulator keeps everything in memory: all of it is lost when the server stops");
            (Arc::new(SiaStore::in_memory(Arc::new(InMemorySiaClient::new(SiaConfig::default())))?), None)
        }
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
    rt.shutdown_timeout(STORE_TIME);
    if let Some(sweeper) = unpin_sweeper {
        sweeper.stop();
    }
    drop(app);
    drop(sia_gc);
    drop(store);
    result
}

fn main() -> ExitCode {
    if std::env::args().nth(1).as_deref() == Some("--healthcheck") {
        let listen = std::env::var("KOTEV_LISTEN").unwrap_or_else(|_| "127.0.0.1:8080".to_owned());
        return if check_health(&listen) { ExitCode::SUCCESS } else { ExitCode::FAILURE };
    }
    let level = std::env::var("RUST_LOG").ok().and_then(|text| text.parse::<LevelFilter>().ok());
    let level = level.unwrap_or(LevelFilter::INFO).min(LevelFilter::INFO);
    tracing_subscriber::fmt().with_target(false).with_max_level(level).init();
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "work pack api stopped");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};
    use std::net::{Shutdown, TcpListener};
    use std::thread;

    use super::{check_health, healthcheck_target};

    #[test]
    fn healthcheck_target_maps_wildcard_binds_to_loopback() {
        assert_eq!(healthcheck_target("0.0.0.0:8080").map(|a| a.to_string()).as_deref(), Some("127.0.0.1:8080"));
        assert_eq!(healthcheck_target("[::]:8080").map(|a| a.to_string()).as_deref(), Some("[::1]:8080"));
        assert_eq!(healthcheck_target("127.0.0.1:9090").map(|a| a.to_string()).as_deref(), Some("127.0.0.1:9090"));
        assert_eq!(healthcheck_target("not-an-addr"), None);
    }

    #[test]
    fn check_health_verifies_http_200_and_rejects_503() -> std::io::Result<()> {
        let ok_listener = TcpListener::bind("127.0.0.1:0")?;
        let ok_addr = ok_listener.local_addr()?;
        let ok_thread = thread::spawn(move || {
            if let Ok((mut s, _)) = ok_listener.accept() {
                let mut req = [0u8; 256];
                let _ = s.read(&mut req);
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
                let _ = s.flush();
                let _ = s.shutdown(Shutdown::Write);
            }
        });
        assert!(check_health(&ok_addr.to_string()));
        let _ = ok_thread.join();

        let err_listener = TcpListener::bind("127.0.0.1:0")?;
        let err_addr = err_listener.local_addr()?;
        let err_thread = thread::spawn(move || {
            if let Ok((mut s, _)) = err_listener.accept() {
                let mut req = [0u8; 256];
                let _ = s.read(&mut req);
                let _ = s.write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n");
                let _ = s.flush();
                let _ = s.shutdown(Shutdown::Write);
            }
        });
        assert!(!check_health(&err_addr.to_string()));
        let _ = err_thread.join();
        Ok(())
    }
}
