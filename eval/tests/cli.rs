//! CLI tests for `kotev-eval --llama-url` and `--embed-url` loopback enforcement and request counting.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

fn eval_bin() -> &'static str {
    env!("CARGO_BIN_EXE_kotev-eval")
}

#[test]
fn fr_71_cli_refuses_non_loopback_llama_url() {
    let out = Command::new(eval_bin())
        .args(["--set", "smoke", "--llama-url", "http://192.0.2.1:8080"])
        .env("LLAMA_API_KEY", "test-session-key")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("loopback"), "expected loopback refusal, got: {err}");
}

#[test]
fn cli_refuses_llama_url_without_api_key_env() {
    let out = Command::new(eval_bin())
        .args(["--set", "smoke", "--llama-url", "http://127.0.0.1:18080"])
        .env_remove("LLAMA_API_KEY")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("LLAMA_API_KEY"), "expected missing key error, got: {err}");
}

#[test]
fn cli_runs_smoke_set_against_a_loopback_llama_server_and_counts_calls() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let seen = Arc::new(AtomicUsize::new(0));

    let stop_srv = Arc::clone(&stop);
    let seen_srv = Arc::clone(&seen);
    let server = std::thread::spawn(move || {
        let reply_content =
            r#"{"department":"hse","mandatory":true,"pass_fail":false,"condition":null,"confidence":"high"}"#;
        let json_body = serde_json::json!({
            "choices": [{ "message": { "content": reply_content } }]
        })
        .to_string();
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            json_body.len(),
            json_body
        );
        while !stop_srv.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    stream.set_nonblocking(false).unwrap();
                    let mut buf = vec![0u8; 65_536];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    assert!(
                        req.contains("authorization: Bearer test-key-123")
                            || req.contains("Authorization: Bearer test-key-123"),
                        "missing bearer auth header"
                    );
                    seen_srv.fetch_add(1, Ordering::Relaxed);
                    let _ = stream.write_all(response.as_bytes());
                }
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });

    let out = Command::new(eval_bin())
        .args(["--set", "smoke", "--llama-url", &format!("http://{addr}"), "--llama-timeout-secs", "10"])
        .env("LLAMA_API_KEY", "test-key-123")
        .output()
        .unwrap();
    stop.store(true, Ordering::Relaxed);
    server.join().unwrap();

    // Exit code 1 is expected on the synthetic set because lexical answers miss 90%, never 2.
    assert_ne!(out.status.code(), Some(2), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let calls = seen.load(Ordering::Relaxed);
    assert!(calls >= 50, "server should receive all smoke candidate classifications, got {calls}");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let expected = format!("kotev-eval: model calls={calls} ok={calls} errors=0");
    assert!(stdout.contains(&expected), "expected `{expected}` in stdout:\n{stdout}");
}

#[test]
fn owasp_llm03_cli_refuses_tampered_model_file_when_verify_model_is_given() {
    let fake = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(fake.path(), b"not-qwen3-weights").unwrap();
    let out = Command::new(eval_bin())
        .args(["--set", "smoke", "--verify-model", fake.path().to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("model verification failed"), "expected verification failure, got: {err}");
}

#[test]
fn cli_refuses_zero_and_non_numeric_llama_timeout_secs() {
    for bad in ["0", "abc"] {
        let out = Command::new(eval_bin()).args(["--set", "smoke", "--llama-timeout-secs", bad]).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "bad={bad} stderr: {}", String::from_utf8_lossy(&out.stderr));
    }
}

#[test]
fn cli_refuses_malformed_llama_api_key_without_leaking_secret() {
    let secret = "bad secret token with spaces";
    let out = Command::new(eval_bin())
        .args(["--set", "smoke", "--llama-url", "http://127.0.0.1:18080"])
        .env("LLAMA_API_KEY", secret)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let stderr = String::from_utf8_lossy(&out.stderr);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(!stderr.contains(secret) && !stdout.contains(secret), "secret leaked to output");
}

#[test]
fn fr_71_cli_refuses_non_loopback_or_unkeyed_embed_url() {
    let out = Command::new(eval_bin())
        .args(["--set", "smoke", "--embed-url", "http://192.0.2.1:8080"])
        .env("LLAMA_API_KEY", "test-session-key")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert!(String::from_utf8_lossy(&out.stderr).contains("loopback"));

    let missing_key = Command::new(eval_bin())
        .args(["--set", "smoke", "--embed-url", "http://127.0.0.1:18090"])
        .env_remove("LLAMA_API_KEY")
        .output()
        .unwrap();
    assert_eq!(missing_key.status.code(), Some(2), "stderr: {}", String::from_utf8_lossy(&missing_key.stderr));
    assert!(String::from_utf8_lossy(&missing_key.stderr).contains("LLAMA_API_KEY"));
}

#[test]
fn cli_parses_no_embed_cache_flag_without_consuming_next_flag() {
    let out = Command::new(eval_bin())
        .args(["--no-embed-cache", "--set", "smoke", "--embed-url", "http://192.0.2.1:8080"])
        .env("LLAMA_API_KEY", "test-session-key")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("loopback"), "expected loopback refusal, got: {stderr}");

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop);
    let server = std::thread::spawn(move || {
        while !stop_srv.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    stream.set_nonblocking(false).unwrap();
                    let mut raw = Vec::new();
                    let mut buf = [0_u8; 4096];
                    let header_end = loop {
                        let n = stream.read(&mut buf).unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        raw.extend_from_slice(&buf[..n]);
                        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                            break pos + 4;
                        }
                    };
                    let headers = String::from_utf8_lossy(&raw[..header_end]).to_ascii_lowercase();
                    let content_len: usize = headers
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .unwrap()
                        .trim()
                        .parse()
                        .unwrap();
                    while raw.len() < header_end + content_len {
                        let n = stream.read(&mut buf).unwrap();
                        assert!(n > 0);
                        raw.extend_from_slice(&buf[..n]);
                    }
                    let parsed: serde_json::Value =
                        serde_json::from_slice(&raw[header_end..header_end + content_len]).unwrap();
                    let count = parsed["input"].as_array().unwrap().len();
                    let data: Vec<_> =
                        (0..count).map(|index| serde_json::json!({"index": index, "embedding": [1.0, 0.0]})).collect();
                    let body = serde_json::json!({ "data": data }).to_string();
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes());
                }
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });

    let off = Command::new(eval_bin())
        .args(["--set", "smoke", "--no-embed-cache", "--embed-url", &format!("http://{addr}")])
        .env("LLAMA_API_KEY", "test-key-cache")
        .output()
        .unwrap();
    let on = Command::new(eval_bin())
        .args(["--set", "smoke", "--embed-url", &format!("http://{addr}")])
        .env("LLAMA_API_KEY", "test-key-cache")
        .output()
        .unwrap();
    stop.store(true, Ordering::Relaxed);
    server.join().unwrap();

    assert_ne!(off.status.code(), Some(2), "stderr: {}", String::from_utf8_lossy(&off.stderr));
    assert_ne!(on.status.code(), Some(2), "stderr: {}", String::from_utf8_lossy(&on.stderr));
    assert!(String::from_utf8_lossy(&off.stdout).contains("cache=off"));
    assert!(String::from_utf8_lossy(&on.stdout).contains("cache=on"));
}
