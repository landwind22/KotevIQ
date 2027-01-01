//! The worker process: started on first use, spoken to one request at a time, and replaced
//! whenever it dies, hangs or breaks the contract. A parser crash costs one request.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use kotev_app::ports::{DocumentParser, NormalizedBbox, ParsedDocument, PortError, PortErrorKind, PortResult};
use kotev_domain::tender::{PageNo, ReadabilityReport, Sha256Hex};
use serde::Serialize;
use serde_json::Value;

use crate::wire::{self, MAX_ID, MAX_PATH_CHARS, MAX_REPLY_BYTES, Method, ReplyError};

/// Who accepted a tracked insertion into the assembled `.docx` release (FR-36).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DocxInsertion {
    pub author: String,
    pub at: String,
}

/// One text run inside a `.docx` paragraph; `inserted` marks it as a Word tracked change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DocxRun {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inserted: Option<DocxInsertion>,
}

/// One paragraph in an assembled `.docx` release document (FR-36).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DocxParagraph {
    pub runs: Vec<DocxRun>,
}

/// A tracked-changes Word document returned by `build_docx` with verified SHA-256.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltDocx {
    pub bytes: Vec<u8>,
    pub sha256: Sha256Hex,
}

/// Which personal-data detector ran inside the worker for `redact_pii` (C-13).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RedactionEngine {
    Presidio,
    RuleBased,
}

/// A redacted excerpt returned by the worker before a Mode B preview (C-13).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RedactedExcerpt {
    pub text: String,
    pub redactions: u32,
    pub engine: RedactionEngine,
}

/// A bounded PNG crop rendered locally by `render_crop` for human source inspection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedCrop {
    pub png_bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub sha256: Sha256Hex,
}

/// How to start the worker: a program and fixed arguments, run directly with no shell.
///
/// The program must be the worker process itself (the packaged worker, or a Python
/// interpreter with `worker/main.py`), not a launcher such as `uv run`: a timeout kills this
/// process, and a launcher's own child would outlive it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerCommand {
    pub program: PathBuf,
    pub args: Vec<OsString>,
}

/// The parsing worker behind the [`DocumentParser`] port.
#[derive(Debug)]
pub struct WorkerClient {
    command: WorkerCommand,
    timeout: Duration,
    document_timeout: Duration,
    idle_timeout: Option<Duration>,
    session: Mutex<Session>,
}

#[derive(Debug, Default)]
struct Session {
    worker: Option<Worker>,
    last_id: u64,
    last_used: Option<Instant>,
}

#[derive(Debug)]
struct Worker {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<Line>,
}

#[derive(Debug)]
enum Line {
    Complete(Vec<u8>),
    TooLong,
    /// End of output, possibly in the middle of a line: the worker exited or crashed.
    Closed,
}

impl Drop for Worker {
    fn drop(&mut self) {
        // The worker stops with the client, and with the app (spec: sidecars stop when the app exits).
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

const fn unavailable(context: &'static str) -> PortError {
    PortError::new(PortErrorKind::Unavailable, context)
}

impl WorkerClient {
    /// The worker starts on the first request, not here. `timeout` bounds each request,
    /// including a start: a parse with OCR can take minutes, so size it for the largest file.
    pub fn new(command: WorkerCommand, timeout: Duration) -> Self {
        Self {
            command,
            timeout,
            document_timeout: timeout,
            idle_timeout: None,
            session: Mutex::new(Session::default()),
        }
    }

    /// Gives a request that reads a file its own time, because a long PDF takes minutes.
    #[must_use]
    pub const fn with_document_timeout(mut self, timeout: Duration) -> Self {
        self.document_timeout = timeout;
        self
    }

    /// Marks the running worker eligible for eviction via [`Self::evict_if_idle`] after `timeout`.
    #[must_use]
    pub const fn with_idle_timeout(mut self, timeout: Duration) -> Self {
        self.idle_timeout = Some(timeout);
        self
    }

    /// Stops the child worker process if one is alive; returns `true` only when a live child was stopped.
    /// The next request starts a fresh worker.
    pub fn stop_worker(&self) -> bool {
        let mut session = self.session.lock().unwrap_or_else(PoisonError::into_inner);
        session.last_used = None;
        session.worker.take().is_some_and(|mut worker| worker.is_running())
    }

    /// Stops the child worker process without blocking on an active request.
    /// Returns `false` when the session lock is held or no live child was stopped.
    pub fn try_stop_worker(&self) -> bool {
        let mut session = match self.session.try_lock() {
            Ok(session) => session,
            Err(std::sync::TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return false,
        };
        session.last_used = None;
        session.worker.take().is_some_and(|mut worker| worker.is_running())
    }

    /// Stops the child worker process without blocking if it has been idle for at least `idle_timeout`.
    /// Returns `false` when the session lock is held by an active request or no live child was stopped.
    pub fn evict_if_idle(&self) -> bool {
        let Some(timeout) = self.idle_timeout else {
            return false;
        };
        let mut session = match self.session.try_lock() {
            Ok(session) => session,
            Err(std::sync::TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return false,
        };
        if session.last_used.is_some_and(|at| at.elapsed() >= timeout) {
            session.last_used = None;
            return session.worker.take().is_some_and(|mut worker| worker.is_running());
        }
        false
    }

    /// True when a spawned worker process is still alive.
    pub fn is_worker_running(&self) -> bool {
        let mut session = self.session.lock().unwrap_or_else(PoisonError::into_inner);
        session.worker.as_mut().is_some_and(Worker::is_running)
    }

    fn call<T>(&self, method: Method, file: &Path, decode: fn(Value) -> PortResult<T>) -> PortResult<T> {
        let path = request_path(file)?;
        self.call_within(self.document_timeout, method, &serde_json::json!({ "path": path }), decode)
    }

    fn call_params<T>(&self, method: Method, params: &Value, decode: fn(Value) -> PortResult<T>) -> PortResult<T> {
        self.call_within(self.timeout, method, params, decode)
    }

    fn call_within<T>(
        &self,
        timeout: Duration,
        method: Method,
        params: &Value,
        decode: fn(Value) -> PortResult<T>,
    ) -> PortResult<T> {
        let mut session = self.session.lock().unwrap_or_else(PoisonError::into_inner);
        let next_id = if session.last_id >= MAX_ID { 1 } else { session.last_id + 1 };
        let request = wire::params_request_line(next_id, method, params)?;
        session.last_id = next_id;
        let outcome = self.exchange(&mut session, &request, timeout).and_then(|line| {
            match wire::read_reply(&line, next_id, method) {
                Ok(result) => decode(result).map(Ok),
                Err(ReplyError::Declined(error)) => Ok(Err(error)),
                Err(ReplyError::Broken(error)) => Err(error),
            }
        });
        match outcome {
            Ok(value) => {
                session.last_used = Some(Instant::now());
                value
            }
            Err(error) => {
                tracing::warn!(method = method.name(), reason = error.context, "parsing worker replaced");
                session.worker = None;
                session.last_used = None;
                Err(error)
            }
        }
    }

    /// Assembles a `.docx` release document with OOXML tracked changes (`w:ins`) for every
    /// accepted Final Polish insertion (FR-36).
    pub fn build_docx(&self, paragraphs: &[DocxParagraph]) -> PortResult<BuiltDocx> {
        let params = wire::build_docx_params(paragraphs)?;
        self.call_params(Method::BuildDocx, &params, wire::built_docx)
    }

    /// Redacts personal data in an excerpt through the worker before Mode B preview (C-13).
    pub fn redact_pii(&self, text: &str) -> PortResult<RedactedExcerpt> {
        let params = wire::redact_pii_params(text)?;
        self.call_params(Method::RedactPii, &params, wire::redacted_excerpt)
    }

    /// Renders a local PNG crop (`max_width` in `64..=1600`, PNG `<= 2 MiB`) and verifies magic
    /// bytes, `IHDR` dimensions, and SHA-256. Uses `document_timeout` to cover cold model check
    /// and loading large PDFs.
    pub fn render_crop(
        &self,
        file: &Path,
        page: PageNo,
        bbox: NormalizedBbox,
        max_width: Option<u32>,
    ) -> PortResult<RenderedCrop> {
        let path = request_path(file)?;
        let params = wire::render_crop_params(&path, page, bbox, max_width)?;
        self.call_within(self.document_timeout, Method::RenderCrop, &params, wire::rendered_crop)
    }

    fn exchange(&self, session: &mut Session, request: &[u8], timeout: Duration) -> PortResult<Vec<u8>> {
        drop(session.worker.take_if(|worker| !worker.is_running()));
        let worker = match session.worker.take() {
            Some(worker) => worker,
            None => spawn(&self.command)?,
        };
        let worker = session.worker.insert(worker);
        worker
            .stdin
            .write_all(request)
            .and_then(|()| worker.stdin.flush())
            .map_err(|_| unavailable("the worker exited"))?;
        match worker.lines.recv_timeout(timeout) {
            Ok(Line::Complete(line)) => Ok(line),
            Ok(Line::TooLong) => Err(PortError::new(PortErrorKind::Corrupt, "worker reply is too long")),
            Ok(Line::Closed) | Err(RecvTimeoutError::Disconnected) => Err(unavailable("the worker exited")),
            Err(RecvTimeoutError::Timeout) => Err(unavailable("the worker did not answer in time")),
        }
    }
}

impl Worker {
    fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

impl DocumentParser for WorkerClient {
    fn preflight(&self, file: &Path) -> PortResult<ReadabilityReport> {
        self.call(Method::Preflight, file, wire::readability)
    }

    fn parse(&self, file: &Path) -> PortResult<ParsedDocument> {
        self.call(Method::Parse, file, wire::document)
    }
}

/// The absolute path as UTF-8, which JSON needs. It goes into the request and nowhere else.
fn request_path(file: &Path) -> PortResult<String> {
    let absolute =
        std::path::absolute(file).map_err(|_| PortError::new(PortErrorKind::Invalid, "path cannot be resolved"))?;
    let path = absolute
        .into_os_string()
        .into_string()
        .map_err(|_| PortError::new(PortErrorKind::Invalid, "path is not UTF-8"))?;
    if path.chars().count() > MAX_PATH_CHARS {
        return Err(PortError::new(PortErrorKind::Invalid, "path is too long for the worker"));
    }
    Ok(path)
}

fn read_lines(stdout: ChildStdout, lines: &SyncSender<Line>) {
    let mut reader = BufReader::new(stdout);
    loop {
        let mut line = Vec::new();
        let limit = u64::try_from(MAX_REPLY_BYTES).unwrap_or(u64::MAX).saturating_add(1);
        let message = match (&mut reader).take(limit).read_until(b'\n', &mut line) {
            Ok(_) if line.last() == Some(&b'\n') => Line::Complete(line),
            Ok(_) if line.len() > MAX_REPLY_BYTES => Line::TooLong,
            Ok(_) | Err(_) => Line::Closed,
        };
        let more = matches!(message, Line::Complete(_));
        // The channel holds one line, so a worker that floods stdout blocks instead of filling memory.
        if lines.send(message).is_err() || !more {
            return;
        }
    }
}

fn spawn(command: &WorkerCommand) -> PortResult<Worker> {
    let mut process = Command::new(&command.program);
    process.args(&command.args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: a console worker started by a desktop app would otherwise open a window.
        // BELOW_NORMAL_PRIORITY_CLASS: a long PDF keeps several cores busy, and the person's work goes first.
        process.creation_flags(0x0800_0000 | 0x0000_4000);
    }
    let mut child = process.spawn().map_err(|_| unavailable("the worker could not start"))?;
    let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(unavailable("the worker has no pipes"));
    };
    let (sender, lines) = mpsc::sync_channel(1);
    let reader = thread::Builder::new().name("kotev-worker-reader".into()).spawn(move || read_lines(stdout, &sender));
    let worker = Worker { child, stdin, lines };
    reader.map_err(|_| unavailable("the worker reader could not start"))?;
    Ok(worker)
}
