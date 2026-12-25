//! Starts the local llama-server sidecars when the verified model files and the binary are on this PC.
//!
//! Each server listens on 127.0.0.1, on a port picked for this run, and takes the session key from
//! the environment. The key never goes on the command line.

use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use kotev_ai::{API_KEY_ENV, ModelRole, Tier, llama_server_args, model_for, verify_model};
use kotev_crypto::{Entropy, OsEntropy};

const READY_WAIT: Duration = Duration::from_secs(180);

/// The servers this run started, and the loopback URLs the core should call.
pub struct ModeAStart {
    pub generator_url: Option<String>,
    pub embedder_url: Option<String>,
    pub session_key: String,
    children: Vec<Child>,
}

impl std::fmt::Debug for ModeAStart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModeAStart")
            .field("generator_url", &self.generator_url)
            .field("embedder_url", &self.embedder_url)
            .field("session_key", &"redacted")
            .field("children", &self.children.len())
            .finish()
    }
}

impl ModeAStart {
    pub fn stop(&mut self) {
        for child in &mut self.children {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.children.clear();
    }
}

impl Drop for ModeAStart {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Starts Mode A when `llama-server` and the pinned model files are present. A missing piece leaves
/// Mode A off, and the core keeps its keyword path.
pub fn start_if_ready(data_dir: &Path) -> Option<ModeAStart> {
    let binary = find_llama_server()?;
    let models = data_dir.join("models");
    let generation = verified(&models, ModelRole::Generation(Tier::Ram16Gb));
    let embedding = verified(&models, ModelRole::Embedding);
    if generation.is_none() && embedding.is_none() {
        return None;
    }
    let session_key = session_key()?;
    let mut children = Vec::new();
    let generator_url = generation.and_then(|model| spawn(&binary, &model, &session_key, &mut children));
    let embedder_url = embedding.and_then(|model| spawn(&binary, &model, &session_key, &mut children));
    if generator_url.is_none() && embedder_url.is_none() {
        return None;
    }
    Some(ModeAStart { generator_url, embedder_url, session_key, children })
}

fn verified(models: &Path, role: ModelRole) -> Option<kotev_ai::VerifiedModel> {
    let entry = model_for(role)?;
    let path = models.join(entry.file_name);
    verify_model(entry, &path).ok()
}

fn spawn(binary: &Path, model: &kotev_ai::VerifiedModel, key: &str, children: &mut Vec<Child>) -> Option<String> {
    let port = free_port()?;
    let args = llama_server_args(model, port);
    let child = Command::new(binary)
        .args(&args)
        .env(API_KEY_ENV, key)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    children.push(child);
    if wait_ready(port, key) {
        Some(format!("http://127.0.0.1:{port}/"))
    } else {
        if let Some(mut failed) = children.pop() {
            let _ = failed.kill();
            let _ = failed.wait();
        }
        None
    }
}

fn wait_ready(port: u16, key: &str) -> bool {
    let deadline = Instant::now() + READY_WAIT;
    while Instant::now() < deadline {
        if health_ok(port, key) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    false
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
        assert!(start_if_ready(dir.path()).is_none());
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
        let mut started = start_if_ready(&data).expect("models and llama-server are present");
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
        started.stop();
        assert!(
            reply.starts_with("HTTP/1.1 401") || reply.starts_with("HTTP/1.0 401"),
            "llama-server must refuse a request with no key, got {reply}"
        );
    }
}
