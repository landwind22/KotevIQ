//! The diagnostic log: a small file on this PC that says what KotevIQ did and what failed, for
//! whoever helps the person at it (ADR-0063).
//!
//! It holds times, versions, the names of commands and error codes. An [`Event`] has no field
//! for run-time text, so no tender text, file name, folder or person can reach the file. Nothing
//! sends the file anywhere: the person reads it in the window and decides whom to give it to.

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};

use serde::Serialize;

use crate::app::App;
use crate::error::{CommandError, ErrorCode};

pub(crate) const LOG_FILE: &str = "diagnostics.log";
pub(crate) const EARLIER_LOG_FILE: &str = "diagnostics.1.log";
/// The log turns over at this size, so the two files stay under half a megabyte together.
const MAX_LOG_BYTES: u64 = 256 * 1024;
const SHOWN_LINES: usize = 200;

/// Something worth telling a helper. Every text field is fixed when the app is built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Started,
    ReminderRunStarted,
    StartRefused(&'static str),
    CommandFailed {
        command: &'static str,
        code: ErrorCode,
    },
    /// What the sync and reminder pass came to, when it differs from the pass before.
    Pass(Option<ErrorCode>),
    LocalModels {
        generator: bool,
        embedder: bool,
    },
    UpdateFailed(&'static str),
    UpdateInstalled,
}

impl std::fmt::Display for Event {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Started => write!(f, "started {} on {}", env!("CARGO_PKG_VERSION"), std::env::consts::OS),
            Self::ReminderRunStarted => write!(f, "reminder run started {}", env!("CARGO_PKG_VERSION")),
            Self::StartRefused(why) => write!(f, "start refused: {why}"),
            Self::CommandFailed { command, code } => write!(f, "command failed: {command} {code:?}"),
            Self::Pass(None) => write!(f, "sync and reminders: working"),
            Self::Pass(Some(code)) => write!(f, "sync and reminders: failing {code:?}"),
            Self::LocalModels { generator, embedder } => {
                write!(f, "local models: drafting {}, search {}", on_off(*generator), on_off(*embedder))
            }
            Self::UpdateFailed(why) => write!(f, "update failed: {why}"),
            Self::UpdateInstalled => write!(f, "update installed"),
        }
    }
}

const fn on_off(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

#[derive(Debug, Default)]
struct Written {
    last: Option<Event>,
    /// How often `last` came again since its line was written.
    again: u32,
    /// The files went with the rest of this PC's data, and must not come back.
    closed: bool,
}

/// The log of one data folder.
#[derive(Debug)]
pub struct Diagnostics {
    dir: PathBuf,
    written: Mutex<Written>,
}

impl Diagnostics {
    pub fn in_folder(dir: &Path) -> Self {
        Self { dir: dir.to_owned(), written: Mutex::default() }
    }

    /// Adds a line. An event that only repeats the one before is counted, not written, so a PC
    /// that is offline for a week does not push the start of the trouble out of the file. A log
    /// that cannot be written is dropped: it must never stop the work it describes.
    pub fn record(&self, event: Event) {
        let mut written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        if written.closed {
            return;
        }
        if written.last == Some(event) {
            written.again += 1;
            return;
        }
        let mut lines = String::new();
        if written.again > 0 {
            lines.push_str(&stamped(&format!("the line above came {} more times", written.again)));
        }
        lines.push_str(&stamped(&event.to_string()));
        written.last = Some(event);
        written.again = 0;
        let _ = self.append(&lines);
    }

    fn append(&self, lines: &str) -> io::Result<()> {
        let path = self.dir.join(LOG_FILE);
        if fs::metadata(&path).is_ok_and(|file| file.len() >= MAX_LOG_BYTES) {
            fs::rename(&path, self.dir.join(EARLIER_LOG_FILE))?;
        }
        let mut options = fs::OpenOptions::new();
        options.append(true).create(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(path)?.write_all(lines.as_bytes())
    }

    /// The newest lines, oldest first.
    pub fn newest(&self) -> Vec<String> {
        let written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        let mut lines: Vec<String> = [EARLIER_LOG_FILE, LOG_FILE]
            .iter()
            .filter_map(|name| fs::read_to_string(self.dir.join(name)).ok())
            .flat_map(|text| text.lines().map(str::to_owned).collect::<Vec<_>>())
            .collect();
        if written.again > 0 {
            lines.push(format!("the line above came {} more times", written.again));
        }
        lines.split_off(lines.len().saturating_sub(SHOWN_LINES))
    }

    /// Deletes the files and writes no more, because this PC's local data was destroyed.
    pub(crate) fn destroy(&self) -> io::Result<()> {
        let mut written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        written.closed = true;
        for name in [LOG_FILE, EARLIER_LOG_FILE] {
            match fs::remove_file(self.dir.join(name)) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        Ok(())
    }
}

fn stamped(line: &str) -> String {
    format!("{:.0} {line}\n", jiff::Timestamp::now())
}

/// The function a command's closure was written in, such as `rename_key`. The compiler makes the
/// text, so it says nothing about what the command was given.
pub fn command_name<T: ?Sized>(command: &T) -> &'static str {
    std::any::type_name_of_val(command)
        .rsplit("::")
        .find(|part| part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
        .unwrap_or("command")
}

/// The part of a source path below its crate, so a line does not name the folder of the machine
/// that built the app.
fn below_the_crate(file: &str) -> &str {
    file.rfind("src/").or_else(|| file.rfind("src\\")).map_or("dependency", |at| &file[at..])
}

/// Makes every later panic leave a line in the log of `dir`, before the usual report on stderr.
/// The line says where the bug is. It leaves the message out, because a message can quote what the
/// code was working on.
pub fn record_panics(dir: &Path) {
    static LOG: OnceLock<Diagnostics> = OnceLock::new();
    if LOG.set(Diagnostics::in_folder(dir)).is_err() {
        return;
    }
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let (Some(log), Some(at)) = (LOG.get(), info.location()) {
            let _ = log.append(&stamped(&format!("internal error at {}:{}", below_the_crate(at.file()), at.line())));
        }
        usual(info);
    }));
}

/// The log as the window shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiagnosticLogView {
    pub app_version: &'static str,
    pub os: &'static str,
    pub lines: Vec<String>,
}

impl App {
    pub fn diagnostic_log_view(&self) -> Result<DiagnosticLogView, CommandError> {
        Ok(DiagnosticLogView {
            app_version: env!("CARGO_PKG_VERSION"),
            os: std::env::consts::OS,
            lines: self.diagnostics().newest(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OFFLINE: Event = Event::Pass(Some(ErrorCode::Unavailable));

    fn log() -> (tempfile::TempDir, Diagnostics) {
        let dir = tempfile::tempdir().unwrap();
        let log = Diagnostics::in_folder(dir.path());
        (dir, log)
    }

    #[test]
    fn adr_0063_a_line_holds_a_time_and_fixed_words_only() {
        let (_dir, log) = log();
        log.record(Event::CommandFailed { command: "rename_key", code: ErrorCode::NotAllowed });
        let lines = log.newest();
        let (at, rest) = lines[0].split_once(' ').unwrap();
        assert!(at.ends_with('Z') && at.parse::<jiff::Timestamp>().is_ok(), "{at}");
        assert_eq!(rest, "command failed: rename_key NotAllowed");
    }

    #[test]
    fn adr_0063_a_week_offline_is_one_line_and_a_count() {
        let (_dir, log) = log();
        log.record(Event::Started);
        for _ in 0..10_000 {
            log.record(OFFLINE);
        }
        log.record(Event::Pass(None));
        let lines = log.newest();
        assert_eq!(lines.len(), 4, "{lines:?}");
        assert!(lines[2].ends_with("the line above came 9999 more times"), "{lines:?}");
        assert!(lines[3].ends_with("sync and reminders: working"), "{lines:?}");
    }

    #[test]
    fn adr_0063_the_log_turns_over_and_never_grows_past_its_two_files() {
        let (dir, log) = log();
        for turn in 0..12_000 {
            log.record(if turn % 2 == 0 { OFFLINE } else { Event::Pass(None) });
        }
        let size = |name| fs::metadata(dir.path().join(name)).unwrap().len();
        assert!(size(LOG_FILE) <= MAX_LOG_BYTES + 200 && size(EARLIER_LOG_FILE) <= MAX_LOG_BYTES + 200);
        assert_eq!(log.newest().len(), SHOWN_LINES);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn adr_0063_a_destroyed_log_does_not_come_back() {
        let (dir, log) = log();
        log.record(Event::Started);
        log.destroy().unwrap();
        log.record(OFFLINE);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn adr_0063_a_command_is_named_by_its_function_and_not_by_its_values() {
        fn rename_key(person: &str) -> &'static str {
            let person = person.to_owned();
            command_name(&move || person.len())
        }
        assert_eq!(rename_key("Ada Obi"), "rename_key");
        assert_eq!(command_name(&App::diagnostic_log_view), "diagnostic_log_view");
    }

    #[test]
    fn adr_0063_a_panic_leaves_the_place_and_not_the_message() {
        let dir = tempfile::tempdir().unwrap();
        record_panics(dir.path());
        std::thread::spawn(|| panic!("the CV of Ada Obi")).join().unwrap_err();
        let text = fs::read_to_string(dir.path().join(LOG_FILE)).unwrap();
        // Windows writes the place with a backslash.
        let place = format!("internal error at {}:", below_the_crate(file!()));
        assert!(place.contains("diagnostics.rs") && text.contains(&place), "{text}");
        assert!(!text.contains("Ada"), "{text}");
    }
}
