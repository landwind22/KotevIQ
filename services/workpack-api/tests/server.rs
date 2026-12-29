//! The server program as an operator runs it: how it starts, and how it stops.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::http::Method;
use common::{Org, signed, team_workpack};
use kotev_workpack_api::{FsStore, MemoryStore, ObjectName, Store as _};

fn command(dir: &Path, listen: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_kotev-workpack-api"));
    command
        .env_clear()
        .env("KOTEV_DATA_DIR", dir.join("data"))
        .env("KOTEV_REGISTRY", dir.join("registry.json"))
        .env("KOTEV_LISTEN", listen)
        .stdout(Stdio::piped());
    command
}

fn registry_of(org: &Org) -> String {
    let devices: Vec<_> = [&org.authority, &org.bid_manager].iter().map(|d| d.identity.public().unwrap()).collect();
    let workpack = serde_json::json!({
        "workpack_id": team_workpack(),
        "authority_device_id": org.authority.id(),
        "team_device_ids": [org.bid_manager.id()],
    });
    serde_json::json!({ "devices": devices, "workpacks": [workpack] }).to_string()
}

/// Waits until the server says that it listens, and returns the rest of its log.
fn started(server: &mut Child) -> BufReader<std::process::ChildStdout> {
    let mut log = BufReader::new(server.stdout.take().unwrap());
    let mut line = String::new();
    while !line.contains("listening") {
        line.clear();
        assert_ne!(log.read_line(&mut line).unwrap(), 0, "the server ended before it listened");
    }
    log
}

#[test]
fn adr_0090_the_server_does_not_start_without_a_named_store() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("registry.json"), r#"{"devices":[],"workpacks":[]}"#).unwrap();
    for store in [None, Some(""), Some("postgres")] {
        let output =
            command(dir.path(), "127.0.0.1:0").envs(store.map(|store| ("KOTEV_STORE", store))).output().unwrap();
        let log = String::from_utf8(output.stdout).unwrap();
        assert!(!output.status.success() && log.contains("KOTEV_STORE"), "{store:?}: {log}");
    }
}

/// `podman stop` and `docker compose up` send `SIGTERM`. An upload that has begun is still stored.
#[test]
fn adr_0090_a_server_told_to_stop_finishes_the_upload_that_runs_and_takes_no_other() {
    let dir = tempfile::tempdir().unwrap();
    let org = Org::new(Arc::new(MemoryStore::new()));
    std::fs::write(dir.path().join("registry.json"), registry_of(&org)).unwrap();
    let listen = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string();
    let mut server = command(dir.path(), &listen).env("KOTEV_STORE", "fs").spawn().unwrap();
    let mut log = started(&mut server);

    let event = org.first_event();
    let sealed = org.seal(&event);
    let path = format!("/v1/workpacks/{}/events/{}", team_workpack(), event.meta.event_id);
    let now = u64::try_from(SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis()).unwrap();
    let request = signed(&org.bid_manager, Method::PUT, &path, sealed.clone(), now);
    let mut upload = TcpStream::connect(&listen).unwrap();
    write!(upload, "PUT {path} HTTP/1.1\r\nHost: localhost\r\nExpect: 100-continue\r\n").unwrap();
    for (name, value) in request.headers() {
        write!(upload, "{name}: {}\r\n", value.to_str().unwrap()).unwrap();
    }
    upload.write_all(b"\r\n").unwrap();
    // The server asks for the body only once it has accepted the request.
    let mut reply = BufReader::new(upload.try_clone().unwrap());
    let mut line = String::new();
    reply.read_line(&mut line).unwrap();
    assert!(line.starts_with("HTTP/1.1 100"), "{line}");
    reply.read_line(&mut line).unwrap();

    let term = Command::new("kill").args(["-TERM", &server.id().to_string()]).status().unwrap();
    assert!(term.success());
    line.clear();
    while !line.contains("stopping") {
        line.clear();
        assert_ne!(log.read_line(&mut line).unwrap(), 0, "the server ended at once");
    }
    let given_up = Instant::now() + Duration::from_secs(5);
    while TcpStream::connect(&listen).is_ok() {
        assert!(Instant::now() < given_up, "it still takes new connections");
        std::thread::sleep(Duration::from_millis(20));
    }

    upload.write_all(&sealed).unwrap();
    line.clear();
    reply.read_line(&mut line).unwrap();
    assert!(line.starts_with("HTTP/1.1 201"), "{line}");
    let _ = reply.read_to_end(&mut Vec::new());
    assert!(server.wait().unwrap().success());
    let stored = FsStore::open(&dir.path().join("data")).unwrap();
    assert_eq!(stored.get(team_workpack(), ObjectName::Event(event.meta.event_id)).unwrap(), Some(sealed));
}
