//! The Tauri window around the plain-Rust core: five command wrappers, the sidecar registry,
//! the navigation lock and the builder. Compiled only with the `shell` feature. It was written
//! on a machine that cannot build a web view and has not been compiled yet (ADR-0023).

use std::process::ExitCode;
use std::str::FromStr;
use std::sync::{Arc, Mutex, PoisonError};

use kotev_domain::ids::{DocId, WorkpackId};
use kotev_domain::tender::PageNo;
use serde::Serialize;
use serde_json::Value;
use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Manager as _, RunEvent, Runtime, State};
use tauri_plugin_shell::ShellExt as _;
use tauri_plugin_shell::process::CommandChild;

use crate::app::{App, Config, DATA_DIR_UNAVAILABLE, StartError};
use crate::error::{CommandError, ErrorCode};
use crate::navigation::is_app_url;
use crate::reminders::default_data_dir;

/// The core every command reaches.
struct Core(Arc<App>);

const INVALID: CommandError = CommandError::new(ErrorCode::Invalid);
const UNAVAILABLE: CommandError = CommandError::new(ErrorCode::Unavailable);

/// Runs a core function on a blocking thread, because it holds the store for a whole SQLite
/// transaction, and hands back its reply as JSON. The reply types are the plain-Rust views;
/// tauri-specta sees JSON, and `schema.ts` holds the shape (ADR-0023).
async fn on_core<T: Serialize + Send + 'static>(
    core: State<'_, Core>,
    command: impl FnOnce(&App) -> Result<T, CommandError> + Send + 'static,
) -> Result<Value, CommandError> {
    let app = core.0.clone();
    let reply = tauri::async_runtime::spawn_blocking(move || command(&app)).await.map_err(|_| UNAVAILABLE)??;
    serde_json::to_value(reply).map_err(|_| INVALID)
}

/// An ID from the web view is text until it parses here.
fn parse<T: FromStr>(text: &str) -> Result<T, CommandError> {
    text.parse().map_err(|_| INVALID)
}

#[tauri::command]
#[specta::specta]
async fn session(core: State<'_, Core>) -> Result<Value, CommandError> {
    on_core(core, App::session).await
}

#[tauri::command]
#[specta::specta]
async fn sync_status(core: State<'_, Core>) -> Result<Value, CommandError> {
    on_core(core, App::sync_status).await
}

#[tauri::command]
#[specta::specta]
async fn authority_desk(core: State<'_, Core>, tender_id: String) -> Result<Value, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.authority_desk(tender_id)).await
}

#[tauri::command]
#[specta::specta]
async fn my_section(core: State<'_, Core>, tender_id: String) -> Result<Value, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.my_section(tender_id)).await
}

#[tauri::command]
#[specta::specta]
async fn open_source(core: State<'_, Core>, doc_id: String, page: u32) -> Result<(), CommandError> {
    let doc_id: DocId = parse(&doc_id)?;
    let page = PageNo::new(page).ok_or(INVALID)?;
    // shortcut: the viewer window is not built, so the page is checked for this key and nothing
    // opens yet; open the viewer on the returned SourcePage once it exists.
    on_core(core, move |app| app.open_source(doc_id, page).map(|_| ())).await.map(|_| ())
}

/// The only two programs the app may start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sidecar {
    /// The Python parsing worker. It speaks over stdio only.
    Worker,
    /// The local model server, on 127.0.0.1 with a per-session key.
    LlamaServer,
}

impl Sidecar {
    const fn binary(self) -> &'static str {
        match self {
            Self::Worker => "kotev-worker",
            Self::LlamaServer => "llama-server",
        }
    }
}

/// The sidecars this run started. Every one is killed when the app exits.
#[derive(Default)]
#[expect(missing_debug_implementations, reason = "a child process handle has nothing useful to print")]
pub struct Sidecars(Mutex<Vec<CommandChild>>);

impl Sidecars {
    /// Starts a sidecar with the fixed arguments its builder made: `kotev_ai` for the model
    /// server, `kotev_worker_client` for the worker.
    pub fn spawn<R: Runtime>(
        &self,
        handle: &AppHandle<R>,
        sidecar: Sidecar,
        args: Vec<String>,
    ) -> Result<(), CommandError> {
        let command = handle.shell().sidecar(sidecar.binary()).map_err(|_| UNAVAILABLE)?;
        let (_output, child) = command.args(args).spawn().map_err(|_| UNAVAILABLE)?;
        self.0.lock().map_err(|_| UNAVAILABLE)?.push(child);
        Ok(())
    }

    fn stop_all(&self) {
        // A poisoned lock still holds the children, and they must stop all the same.
        let children = std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner));
        for child in children {
            // A child that already exited cannot be killed again, and there is nothing left to do.
            let _ = child.kill();
        }
    }
}

/// Refuses every navigation away from the app's own bundle.
fn navigation_lock<R: Runtime>() -> TauriPlugin<R> {
    tauri::plugin::Builder::new("navigation-lock")
        .on_navigation(|_, url| is_app_url(url.scheme(), url.host_str(), url.port()))
        .build()
}

/// Opens the window. Exits with failure when the core cannot start.
pub fn run() -> ExitCode {
    let commands = tauri_specta::Builder::<tauri::Wry>::new().commands(tauri_specta::collect_commands![
        session,
        sync_status,
        authority_desk,
        my_section,
        open_source
    ]);
    #[cfg(debug_assertions)]
    if commands.export(specta_typescript::Typescript::default(), "../src/bindings/commands.ts").is_err() {
        return ExitCode::FAILURE;
    }
    // shortcut: a start failure, a first run with no settings.json included, exits without a
    // window; show the reason and the enrolment screen once first-run onboarding is built.
    let started = default_data_dir()
        .ok_or(StartError::Port(DATA_DIR_UNAVAILABLE))
        .and_then(|dir| Config::load(&dir).map_err(StartError::from))
        .and_then(|config| App::start(&config));
    let Ok(core) = started else { return ExitCode::FAILURE };
    let built = tauri::Builder::default()
        .plugin(navigation_lock())
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(Core(Arc::new(core)))
        .manage(Sidecars::default())
        .invoke_handler(commands.invoke_handler())
        .build(tauri::generate_context!());
    let Ok(app) = built else { return ExitCode::FAILURE };
    app.run(|handle, event| {
        if let RunEvent::Exit = event {
            handle.state::<Sidecars>().stop_all();
        }
    });
    ExitCode::SUCCESS
}
