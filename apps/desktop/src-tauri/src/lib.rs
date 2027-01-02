//! The desktop composition root: wires the adapters and features together behind the Tauri shell.
//!
//! Everything here except [`shell`] is plain Rust with no Tauri type, so the whole product can
//! be built and tested on a machine that cannot build a web view:
//!
//! - [`app::App`] is one PC's KotevIQ: the store, the identity, the directory, the Work Pack
//!   service and the sync adapter, wired once.
//! - [`secrets`] keeps the store key and the device identity with the operating system.
//! - [`views`] and [`enrolment`] hold the commands the interface calls, and [`error`] what it
//!   is told when one fails.
//! - [`reminders`] is reminder layer 3: the headless `--deliver-due` run, and the window's tick
//!   that runs the same sync and due check while the window is open.
//! - [`navigation`] is the rule that keeps the web view on the app's own bundle.
//! - `shell`, behind the `shell` feature, is the Tauri window around the same functions.

pub mod alert_detail;
pub mod analytics;
pub mod app;
pub mod app_lock;
pub mod bid_control;
pub mod bid_pack;
pub mod bid_rules;
pub mod blind_test;
pub mod ceremonies;
pub mod change_trace;
pub mod decision_trail;
pub mod diagnostics;
pub mod disk_encryption;
pub mod doubts;
pub mod enrolment;
pub mod error;
pub mod files;
pub mod gaps;
pub mod indexer;
pub mod layout;
mod lead_passage;
pub mod learning;
pub mod library;
pub mod licence;
pub mod mode_a;
pub mod mode_b;
pub mod navigation;
pub mod offers;
pub mod operations;
pub mod organisation_names;
pub mod owners;
mod passages;
pub mod place;
pub mod polish_drafts;
mod pst;
pub mod release_review;
pub mod reminders;
pub mod retention;
pub mod reuse;
pub mod secrets;
#[cfg(feature = "shell")]
pub mod shell;
mod team_files;
pub mod updates;
pub mod views;
pub mod watch;
pub mod workpacks;

use std::process::ExitCode;

pub use app::{App, Config, Platform, StartError, SyncReport};
pub use error::{CommandError, ErrorCode};

/// The program: `--deliver-due` runs the headless reminder delivery and exits, anything else
/// opens the window. Without the `shell` feature there is no window, so that fails.
pub fn run(args: impl IntoIterator<Item = std::ffi::OsString>) -> ExitCode {
    if let Some(dir) = reminders::default_data_dir() {
        diagnostics::record_panics(&dir);
    }
    if args.into_iter().skip(1).any(|arg| arg == reminders::DELIVER_DUE_FLAG) {
        return reminders::run_headless();
    }
    #[cfg(feature = "shell")]
    return shell::run();
    #[cfg(not(feature = "shell"))]
    ExitCode::FAILURE
}
