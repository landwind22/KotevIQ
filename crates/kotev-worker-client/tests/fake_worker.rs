#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
#![allow(clippy::print_stderr, reason = "a skipped test says why on stderr")]
//! The client against a worker that misbehaves on purpose (`tests/fixtures/fake_worker.py`).
//! A buggy or compromised worker must never make the client panic or accept its reply.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use kotev_app::ports::{DocumentParser, PortError, PortErrorKind};
use kotev_worker_client::{WorkerClient, WorkerCommand};

fn python() -> Option<PathBuf> {
    let found = Command::new("python3").arg("--version").output().is_ok_and(|out| out.status.success());
    if !found {
        eprintln!("SKIPPED: python3 is not on PATH, so the fake worker cannot run");
    }
    found.then(|| PathBuf::from("python3"))
}

fn fake(mode: &str, record: Option<&Path>, timeout: Duration) -> Option<WorkerClient> {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake_worker.py");
    let mut args = vec![script.into_os_string(), mode.into()];
    args.extend(record.map(|path| path.as_os_str().to_owned()));
    Some(WorkerClient::new(WorkerCommand { program: python()?, args }, timeout))
}

/// Absolute on the host, so the client sends it unchanged.
const FILE: &str = if cfg!(windows) { r"C:\tmp\Client X\itt.pdf" } else { "/tmp/Client X/itt.pdf" };

fn corrupt(context: &'static str) -> PortError {
    PortError::new(PortErrorKind::Corrupt, context)
}

#[test]
fn a_well_behaved_worker_is_parsed_into_typed_values() {
    let Some(client) = fake("ok", None, Duration::from_secs(10)) else { return };
    let document = client.parse(Path::new(FILE)).unwrap();
    assert_eq!(document.pages.len(), 1);
    assert_eq!(document.pages[0].number.get(), 1);
    assert!(!client.preflight(Path::new(FILE)).unwrap().password_protected);
}

#[test]
fn garbage_is_refused_as_corrupt() {
    let Some(client) = fake("garbage", None, Duration::from_secs(10)) else { return };
    assert_eq!(client.parse(Path::new(FILE)), Err(corrupt("worker reply is not JSON")));
}

#[test]
fn a_reply_cut_off_by_a_crash_is_unavailable() {
    let Some(client) = fake("truncated", None, Duration::from_secs(10)) else { return };
    assert_eq!(client.parse(Path::new(FILE)), Err(PortError::new(PortErrorKind::Unavailable, "the worker exited")));
}

#[test]
fn a_crash_before_replying_is_unavailable() {
    let Some(client) = fake("crash", None, Duration::from_secs(10)) else { return };
    assert_eq!(client.preflight(Path::new(FILE)), Err(PortError::new(PortErrorKind::Unavailable, "the worker exited")));
}

#[test]
fn a_hung_worker_times_out_and_is_killed() {
    let Some(client) = fake("hang", None, Duration::from_millis(300)) else { return };
    let started = Instant::now();
    let error = client.parse(Path::new(FILE)).unwrap_err();
    assert_eq!(error, PortError::new(PortErrorKind::Unavailable, "the worker did not answer in time"));
    assert!(started.elapsed() < Duration::from_secs(5));
    // The killed worker is replaced, and the replacement hangs and times out the same way.
    assert_eq!(client.parse(Path::new(FILE)), Err(error));
}

#[test]
fn a_file_has_a_time_limit_of_its_own() {
    let Some(client) = fake("hang", None, Duration::from_secs(60)) else { return };
    let client = client.with_document_timeout(Duration::from_millis(300));
    let started = Instant::now();
    assert!(client.preflight(Path::new(FILE)).is_err());
    assert!(client.parse(Path::new(FILE)).is_err());
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[test]
fn a_reply_to_another_request_is_refused() {
    let Some(client) = fake("wrong-id", None, Duration::from_secs(10)) else { return };
    assert_eq!(client.parse(Path::new(FILE)), Err(corrupt("worker reply answers another request")));
}

#[test]
fn an_oversized_reply_is_refused_without_reading_it_all() {
    let Some(client) = fake("oversized", None, Duration::from_secs(30)) else { return };
    assert_eq!(client.parse(Path::new(FILE)), Err(corrupt("worker reply is too long")));
}

#[test]
fn c_03_a_page_numbered_zero_is_refused() {
    let Some(client) = fake("page-zero", None, Duration::from_secs(10)) else { return };
    assert_eq!(client.parse(Path::new(FILE)), Err(corrupt("worker result breaks its schema")));
}

#[test]
fn a_field_the_contract_does_not_name_is_refused() {
    let Some(client) = fake("injected-field", None, Duration::from_secs(10)) else { return };
    assert_eq!(client.preflight(Path::new(FILE)), Err(corrupt("worker result breaks its schema")));
}

#[test]
fn a_worker_error_becomes_a_fixed_port_error_without_the_worker_message() {
    let Some(client) = fake("error-with-path", None, Duration::from_secs(10)) else { return };
    let error = client.parse(Path::new(FILE)).unwrap_err();
    assert_eq!(error, PortError::new(PortErrorKind::Denied, "the file is password-protected"));
    assert!(!format!("{error} {error:?}").contains("Client X"));
}

#[test]
fn a_crashed_worker_is_started_again_on_the_next_request() {
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("requests.jsonl");
    let Some(client) = fake("crash-first", Some(&record), Duration::from_secs(10)) else { return };
    assert_eq!(client.parse(Path::new(FILE)).unwrap_err().kind, PortErrorKind::Unavailable);
    assert_eq!(client.parse(Path::new(FILE)).unwrap().pages.len(), 1);
}

#[test]
fn a_timed_out_worker_is_replaced_so_its_late_reply_never_answers_the_next_request() {
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("requests.jsonl");
    // The first reply comes after 6 s; a fresh worker gets the rest of the 3 s, even on a loaded machine.
    let Some(client) = fake("late-first", Some(&record), Duration::from_secs(3)) else { return };
    assert_eq!(client.parse(Path::new(FILE)).unwrap_err().context, "the worker did not answer in time");
    assert_eq!(client.parse(Path::new(FILE)).unwrap().pages.len(), 1);
}

#[test]
fn the_path_travels_only_inside_a_schema_valid_request() {
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("requests.jsonl");
    let Some(client) = fake("ok", Some(&record), Duration::from_secs(10)) else { return };
    client.preflight(Path::new("relative/itt.pdf")).unwrap();
    client.parse(Path::new(FILE)).unwrap();
    let schema: serde_json::Value = serde_json::from_str(include_str!("../../../worker/schema/request.json")).unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();
    let requests: Vec<serde_json::Value> =
        std::fs::read_to_string(&record).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    for request in &requests {
        assert!(validator.is_valid(request), "{request}");
    }
    let relative = requests[0]["params"]["path"].as_str().unwrap();
    assert!(Path::new(relative).is_absolute() && Path::new(relative).ends_with("relative/itt.pdf"));
    assert_eq!(requests[1]["params"]["path"], FILE);
    assert_ne!(requests[0]["id"], requests[1]["id"]);
}

#[test]
fn a_worker_that_cannot_start_is_unavailable() {
    let missing = WorkerCommand { program: PathBuf::from("/nonexistent/kotev-worker"), args: vec![] };
    let client = WorkerClient::new(missing, Duration::from_secs(1));
    assert_eq!(
        client.parse(Path::new(FILE)),
        Err(PortError::new(PortErrorKind::Unavailable, "the worker could not start"))
    );
}

#[test]
fn a_path_that_is_not_utf8_is_refused_before_any_request() {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let missing = WorkerCommand { program: PathBuf::from("/nonexistent/kotev-worker"), args: vec![] };
        let client = WorkerClient::new(missing, Duration::from_secs(1));
        let path = Path::new(std::ffi::OsStr::from_bytes(b"/tmp/\xff.pdf"));
        assert_eq!(client.parse(path), Err(PortError::new(PortErrorKind::Invalid, "path is not UTF-8")));
    }
}

#[test]
fn the_client_is_shareable_across_threads() {
    fn assert_port<T: DocumentParser>() {}
    assert_port::<WorkerClient>();
}

#[test]
fn worker_client_stop_worker_terminates_child_and_respawns_on_next_call() {
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("requests.jsonl");
    let Some(client) = fake("ok", Some(&record), Duration::from_secs(10)) else { return };
    assert!(!client.is_worker_running());
    let _ = client.preflight(Path::new(FILE)).unwrap();
    assert!(client.is_worker_running());
    assert!(client.stop_worker());
    assert!(!client.is_worker_running());
    assert!(!client.stop_worker());
    let doc = client.parse(Path::new(FILE)).unwrap();
    assert_eq!(doc.pages.len(), 1);
    assert!(client.is_worker_running());
    assert!(client.try_stop_worker());
    assert!(!client.is_worker_running());
    assert!(!client.try_stop_worker());
    assert!(!client.stop_worker());
}

#[test]
fn worker_client_evict_if_idle_stops_worker_only_after_idle_timeout() {
    let Some(client) = fake("ok", None, Duration::from_secs(10)) else { return };
    let client = client.with_idle_timeout(Duration::from_millis(80));
    let _ = client.preflight(Path::new(FILE)).unwrap();
    assert!(client.is_worker_running());
    assert!(!client.evict_if_idle());
    assert!(client.is_worker_running());
    std::thread::sleep(Duration::from_millis(120));
    assert!(client.evict_if_idle());
    assert!(!client.is_worker_running());
    assert!(!client.evict_if_idle());
}
