//! Starts the local llama-server sidecars when the verified model files and the binary are on this PC.
//!
//! Each server listens on 127.0.0.1, on a port picked for this run, and takes the session key from
//! the environment. The key never goes on the command line.
//!
//! Checking and loading the models takes a minute or more, so the window opens first and the
//! servers start behind it. Until they answer, drafting and search work without a model.

use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use kotev_ai::{API_KEY_ENV, ModelRole, Tier, llama_server_args, model_for, verify_model};
use kotev_crypto::{Entropy, OsEntropy};

const READY_WAIT: Duration = Duration::from_secs(180);

/// Where the servers of this run answer, and the key they ask for.
pub struct ModeAStart {
    pub generator_url: Option<String>,
    pub generator_model: Option<&'static str>,
    pub generator_pid: Option<u32>,
    pub embedder_url: Option<String>,
    pub embedder_pid: Option<u32>,
    pub session_key: String,
}

impl std::fmt::Debug for ModeAStart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModeAStart")
            .field("generator_url", &self.generator_url)
            .field("generator_model", &self.generator_model)
            .field("generator_pid", &self.generator_pid)
            .field("embedder_url", &self.embedder_url)
            .field("embedder_pid", &self.embedder_pid)
            .field("session_key", &"redacted")
            .finish()
    }
}

/// The model servers of this run. One thread starts them while another may stop them, so a
/// server is started and noted in one step, and none starts after [`Self::stop`].
#[derive(Debug, Default)]
pub struct ModelServers(Mutex<Running>);

#[derive(Debug, Default)]
struct Running {
    children: Vec<Child>,
    stopped: bool,
}

impl Running {
    fn stop_where(&mut self, chosen: impl Fn(&Child) -> bool) {
        self.children.retain_mut(|child| {
            if chosen(child) {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
            true
        });
    }
}

impl Drop for ModelServers {
    fn drop(&mut self) {
        self.stop();
    }
}

impl ModelServers {
    fn running(&self) -> MutexGuard<'_, Running> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ends every server, and any start under way.
    pub fn stop(&self) {
        let mut running = self.running();
        running.stopped = true;
        running.stop_where(|_| true);
    }

    /// Starts Mode A when `llama-server` and the pinned model files are present, and returns once
    /// the servers answer. A missing piece leaves Mode A off, and the core keeps its keyword path.
    pub fn start_if_ready(&self, data_dir: &Path) -> Option<ModeAStart> {
        let binary = find_llama_server()?;
        let models = data_dir.join("models");
        let tier = detected_hardware_tier();
        let generation =
            tier.fallback_order().iter().find_map(|&candidate| verified(&models, ModelRole::Generation(candidate)));
        let embedding = verified(&models, ModelRole::Embedding);
        if generation.is_none() && embedding.is_none() {
            return None;
        }
        let session_key = session_key()?;
        let selected_name = generation.as_ref().map(|model| model.entry().file_name);
        let (generator_url, generator_pid) =
            generation.and_then(|model| self.spawn(&binary, &model, &session_key)).unzip();
        let generator_model = generator_url.as_ref().and(selected_name);
        let (embedder_url, embedder_pid) =
            embedding.and_then(|model| self.spawn(&binary, &model, &session_key)).unzip();
        if generator_url.is_none() && embedder_url.is_none() {
            return None;
        }
        Some(ModeAStart { generator_url, generator_model, generator_pid, embedder_url, embedder_pid, session_key })
    }

    fn spawn(&self, binary: &Path, model: &kotev_ai::VerifiedModel, key: &str) -> Option<(String, u32)> {
        let port = free_port()?;
        let mut command = Command::new(binary);
        command
            .args(llama_server_args(model, port))
            .env(API_KEY_ENV, key)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let id = self.start_child(&mut command)?;
        if self.wait_ready(port, key) {
            return Some((format!("http://127.0.0.1:{port}/"), id));
        }
        self.running().stop_where(|child| child.id() == id);
        None
    }

    fn start_child(&self, command: &mut Command) -> Option<u32> {
        let mut running = self.running();
        if running.stopped {
            return None;
        }
        let child = command.spawn().ok()?;
        let id = child.id();
        running.children.push(child);
        Some(id)
    }

    fn wait_ready(&self, port: u16, key: &str) -> bool {
        let deadline = Instant::now() + READY_WAIT;
        while Instant::now() < deadline && !self.running().stopped {
            if health_ok(port, key) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        false
    }
}

pub(crate) fn detected_hardware_tier() -> Tier {
    static TIER: OnceLock<Tier> = OnceLock::new();
    *TIER.get_or_init(|| detect_system_ram_bytes().map_or(Tier::Ram16Gb, Tier::for_ram_bytes))
}

pub(crate) const fn worker_idle_timeout_for(tier: Tier) -> Duration {
    match tier {
        Tier::Ram8Gb => Duration::from_secs(60),
        Tier::Ram16Gb => Duration::from_secs(120),
        Tier::Ram32Gb => Duration::from_secs(300),
    }
}

pub(crate) const fn worker_conflicts_with_generator(tier: Tier) -> bool {
    matches!(tier, Tier::Ram8Gb | Tier::Ram16Gb)
}

fn detect_system_ram_bytes() -> Option<u64> {
    #[cfg(target_os = "linux")]
    if let Ok(text) = std::fs::read_to_string("/proc/meminfo") {
        return parse_meminfo_ram_bytes(&text);
    }
    None
}

#[cfg(any(target_os = "linux", test))]
fn parse_meminfo_ram_bytes(meminfo: &str) -> Option<u64> {
    let line = meminfo.lines().find(|line| line.starts_with("MemTotal:"))?;
    let kib: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    kib.checked_mul(1024)
}

fn verified(models: &Path, role: ModelRole) -> Option<kotev_ai::VerifiedModel> {
    let entry = model_for(role)?;
    let path = models.join(entry.file_name);
    verify_model(entry, &path).ok()
}

fn health_ok(port: u16, key: &str) -> bool {
    let Ok(addr) = format!("127.0.0.1:{port}").parse() else { return false };
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(200)) else { return false };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(400)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(400)));
    let request = format!(
        "GET /health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {key}\r\nConnection: close\r\n\r\n"
    );
    if stream.write_all(request.as_bytes()).is_err() {
        return false;
    }
    let mut buf = [0_u8; 32];
    let Ok(n) = stream.read(&mut buf) else { return false };
    let reply = String::from_utf8_lossy(&buf[..n]);
    reply.starts_with("HTTP/1.1 200") || reply.starts_with("HTTP/1.0 200")
}

fn free_port() -> Option<u16> {
    let listener = TcpListener::bind("127.0.0.1:0").ok()?;
    Some(listener.local_addr().ok()?.port())
}

fn session_key() -> Option<String> {
    let mut bytes = [0_u8; 32];
    OsEntropy.fill(&mut bytes).ok()?;
    Some(hex::encode(bytes))
}

fn find_llama_server() -> Option<PathBuf> {
    if let Some(explicit) = std::env::var_os("KOTEV_LLAMA_SERVER") {
        let path = PathBuf::from(explicit);
        if path.is_file() {
            return Some(path);
        }
    }
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let bin = if cfg!(windows) { "llama-server.exe" } else { "llama-server" };
    let beside = [exe_dir.join(bin), exe_dir.join("resources").join(bin)];
    if let Some(found) = beside.into_iter().find(|path| path.is_file()) {
        return Some(found);
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|dir| dir.join(bin)).find(|candidate| candidate.is_file())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]
mod tests {
    use super::*;

    #[test]
    fn mode_a_stays_off_when_the_model_folder_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert!(ModelServers::default().start_if_ready(dir.path()).is_none());
    }

    #[test]
    fn meminfo_ram_parser_reads_kib_and_rejects_missing_or_bad_lines() {
        let sample = "MemTotal:       16384000 kB\nMemFree:         8000000 kB\n";
        assert_eq!(parse_meminfo_ram_bytes(sample), Some(16_384_000 * 1024));
        assert_eq!(parse_meminfo_ram_bytes("MemFree: 100 kB\n"), None);
        assert_eq!(parse_meminfo_ram_bytes("MemTotal: bad kB\n"), None);
    }

    #[test]
    fn tier_policy_sets_idle_timeouts_and_generator_mutual_exclusion() {
        assert_eq!(worker_idle_timeout_for(Tier::Ram8Gb), Duration::from_secs(60));
        assert_eq!(worker_idle_timeout_for(Tier::Ram16Gb), Duration::from_secs(120));
        assert_eq!(worker_idle_timeout_for(Tier::Ram32Gb), Duration::from_secs(300));
        assert!(worker_conflicts_with_generator(Tier::Ram8Gb));
        assert!(worker_conflicts_with_generator(Tier::Ram16Gb));
        assert!(!worker_conflicts_with_generator(Tier::Ram32Gb));
    }

    #[cfg(unix)]
    #[test]
    fn mode_a_closing_the_window_ends_a_server_that_is_still_loading_and_lets_no_other_start() {
        let servers = ModelServers::default();
        let mut slow = Command::new("sleep");
        slow.arg("600");
        std::thread::scope(|scope| {
            let loading = scope.spawn(|| servers.start_child(&mut slow).is_some() && servers.wait_ready(1, "key"));
            while servers.running().children.is_empty() {
                std::thread::sleep(Duration::from_millis(5));
            }
            servers.stop();
            assert!(!loading.join().unwrap(), "the wait for the server ends with it");
        });
        assert!(servers.running().children.is_empty());
        assert_eq!(servers.start_child(&mut Command::new("sleep")), None);
    }

    #[test]
    fn mode_a_starts_loopback_servers_that_refuse_a_missing_key() {
        let Some(home) = std::env::var_os("HOME") else { return };
        let data = PathBuf::from(home).join(".local/share/KotevIQ");
        if !data.join("models").join("bge-m3-q8_0.gguf").is_file() {
            return;
        }
        if find_llama_server().is_none() {
            return;
        }
        let servers = ModelServers::default();
        let started = servers.start_if_ready(&data).expect("models and llama-server are present");
        let url = started.embedder_url.clone().or(started.generator_url.clone()).expect("a sidecar URL");
        assert!(url.starts_with("http://127.0.0.1:"), "{url}");
        let port: u16 = url.trim_start_matches("http://127.0.0.1:").trim_end_matches('/').parse().unwrap();
        let addr = format!("127.0.0.1:{port}").parse().unwrap();
        let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).unwrap();
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        stream.write_all(b"GET /v1/models HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n").unwrap();
        let mut buf = [0_u8; 32];
        let n = stream.read(&mut buf).unwrap();
        let reply = String::from_utf8_lossy(&buf[..n]);
        servers.stop();
        assert!(
            reply.starts_with("HTTP/1.1 401") || reply.starts_with("HTTP/1.0 401"),
            "llama-server must refuse a request with no key, got {reply}"
        );
    }
}
