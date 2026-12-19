use std::process::ExitCode;
use std::str::FromStr;
use std::sync::{Arc, Mutex, PoisonError};

use kotev_domain::ids::{DocId, ReqId, SuggestionId, WorkpackId};
use kotev_domain::tender::{EvidenceForm, NonEmptyText, PageNo, RequirementStatus, Sha256Hex};
use kotev_domain::time::PlainDate;
use serde::Serialize;
use serde_json::Value;
use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Manager as _, RunEvent, Runtime, State};
use tauri_plugin_shell::ShellExt as _;
use tauri_plugin_shell::process::CommandChild;

use crate::app::{App, Config, DATA_DIR_UNAVAILABLE, Platform, StartError};
use crate::error::{CommandError, ErrorCode};
use crate::navigation::is_app_url;
use crate::reminders::{Addresses, Routes, WINDOW_TICK, WindowTick, default_data_dir};
use crate::views::AttachEvidenceInput;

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
async fn open_source(core: State<'_, Core>, doc_id: String, page: u32) -> Result<Value, CommandError> {
    let doc_id: DocId = parse(&doc_id)?;
    let page = PageNo::new(page).ok_or(INVALID)?;
    on_core(core, move |app| app.source_page(doc_id, page)).await
}

#[tauri::command]
#[specta::specta]
async fn this_pc(core: State<'_, Core>) -> Result<Value, CommandError> {
    on_core(core, App::this_pc).await
}

#[tauri::command]
#[specta::specta]
async fn pin_authority(
    core: State<'_, Core>,
    directory: Vec<u8>,
    fingerprint_code: String,
) -> Result<(), CommandError> {
    on_core(core, move |app| app.pin_authority(&directory, &fingerprint_code)).await.map(|_| ())
}

#[tauri::command]
#[specta::specta]
async fn readiness_detail(core: State<'_, Core>, tender_id: String) -> Result<Value, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.readiness_detail(tender_id)).await
}

#[tauri::command]
#[specta::specta]
async fn final_polish(core: State<'_, Core>, tender_id: String) -> Result<Value, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.final_polish(tender_id)).await
}

#[tauri::command]
#[specta::specta]
async fn decide_suggestion(
    core: State<'_, Core>,
    tender_id: String,
    suggestion_id: String,
    accepted: bool,
) -> Result<Value, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let suggestion_id: SuggestionId = parse(&suggestion_id)?;
    on_core(core, move |app| app.decide_suggestion(tender_id, suggestion_id, accepted)).await
}

#[tauri::command]
#[specta::specta]
async fn release_bid(core: State<'_, Core>, tender_id: String) -> Result<Value, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.release_bid(tender_id)).await
}

#[tauri::command]
#[specta::specta]
async fn alerts_delivery(core: State<'_, Core>, tender_id: String) -> Result<Value, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.alerts_delivery(tender_id)).await
}

#[tauri::command]
#[specta::specta]
async fn pilot_metrics(core: State<'_, Core>, tender_id: String) -> Result<Value, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.pilot_metrics(tender_id)).await
}

#[tauri::command]
#[specta::specta]
async fn heritage_search(core: State<'_, Core>, tender_id: String, query: String) -> Result<Value, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.heritage_search(tender_id, &query)).await
}

fn parse_req_status(value: &str) -> Result<RequirementStatus, CommandError> {
    match value {
        "extracted" => Ok(RequirementStatus::Extracted),
        "assigned" => Ok(RequirementStatus::Assigned),
        "in_progress" => Ok(RequirementStatus::InProgress),
        "met" => Ok(RequirementStatus::Met),
        "partly_met" => Ok(RequirementStatus::PartlyMet),
        "not_met" => Ok(RequirementStatus::NotMet),
        "not_found" => Ok(RequirementStatus::NotFound),
        _ => Err(INVALID),
    }
}

fn parse_evidence_form(value: &str) -> Result<EvidenceForm, CommandError> {
    match value {
        "extract" => Ok(EvidenceForm::Extract),
        "whole_file" => Ok(EvidenceForm::WholeFile),
        _ => Err(INVALID),
    }
}

#[tauri::command]
#[specta::specta]
async fn update_requirement_status(
    core: State<'_, Core>,
    tender_id: String,
    req_id: String,
    status: String,
) -> Result<Value, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let req_id: ReqId = parse(&req_id)?;
    let status = parse_req_status(&status)?;
    on_core(core, move |app| app.update_requirement_status(tender_id, req_id, status)).await
}

#[tauri::command]
#[specta::specta]
async fn attach_evidence(
    core: State<'_, Core>,
    tender_id: String,
    req_id: String,
    content_hash: String,
    form: String,
    doc_date: Option<String>,
    expires_on: Option<String>,
) -> Result<Value, CommandError> {
    let input = AttachEvidenceInput {
        tender_id: parse(&tender_id)?,
        req_id: parse(&req_id)?,
        content_hash: Sha256Hex::parse(&content_hash).map_err(|_| INVALID)?,
        form: parse_evidence_form(&form)?,
        doc_date: doc_date.as_deref().map(parse::<PlainDate>).transpose()?,
        expires_on: expires_on.as_deref().map(parse::<PlainDate>).transpose()?,
    };
    on_core(core, move |app| app.attach_evidence(input)).await
}

#[tauri::command]
#[specta::specta]
async fn log_missing_item(
    core: State<'_, Core>,
    tender_id: String,
    req_id: String,
    brief: String,
    due_date: Option<String>,
) -> Result<Value, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let req_id: ReqId = parse(&req_id)?;
    let brief = NonEmptyText::new(&brief).map_err(|_| INVALID)?;
    let due_date = due_date.as_deref().map(parse::<PlainDate>).transpose()?;
    on_core(core, move |app| app.log_missing_item(tender_id, req_id, brief, due_date)).await
}

#[tauri::command]
#[specta::specta]
async fn set_section_publishable(
    core: State<'_, Core>,
    tender_id: String,
    publishable: bool,
) -> Result<Value, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.set_section_publishable_view(tender_id, publishable)).await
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

/// Starts the core. The secret store is asked first, so a PC that cannot keep its keys is left
/// as it was, and only then does a first run write its settings.
fn start() -> Result<App, StartError> {
    let data_dir = default_data_dir().ok_or(StartError::Port(DATA_DIR_UNAVAILABLE))?;
    let platform = Platform::os(&data_dir)?;
    let config = Config::load_or_create(&data_dir)?;
    say(&format!(
        "KotevIQ data folder {}, Work Pack folder {} (set in settings.json)",
        config.data_dir.display(),
        config.workpack_dir.display()
    ));
    App::open(&config, platform)
}

#[expect(clippy::print_stderr, reason = "start messages name folders and errors, never tender content")]
fn say(message: &str) {
    eprintln!("{message}");
}

/// Opens the window. Exits with failure, and says why on stderr and in a message box, when the
/// app cannot start.
pub fn run() -> ExitCode {
    let commands = tauri_specta::Builder::<tauri::Wry>::new().commands(tauri_specta::collect_commands![
        session,
        sync_status,
        authority_desk,
        my_section,
        open_source,
        this_pc,
        pin_authority,
        readiness_detail,
        final_polish,
        decide_suggestion,
        release_bid,
        alerts_delivery,
        pilot_metrics,
        heritage_search,
        update_requirement_status,
        attach_evidence,
        log_missing_item,
        set_section_publishable
    ]);
    // shortcut: this export has never succeeded, because `serde_json::Value` holds i64 and u64,
    // which specta-typescript refuses, so a failure is reported and the window opens anyway; make
    // it stop the debug build again once the replies are remapped or typed (ADR-0023).
    // Anchored to the source tree this binary was built from, so a packaged debug build started
    // from any other folder never writes beside it.
    #[cfg(debug_assertions)]
    {
        const BINDINGS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../src/bindings/commands.ts");
        if let Err(error) = commands.export(specta_typescript::Typescript::default(), BINDINGS) {
            say(&format!("KotevIQ did not write {BINDINGS}: {error}"));
        }
    }
    let core = match start() {
        Ok(core) => core,
        Err(error) => return refuse(&start_failure(&error)),
    };
    let core = Arc::new(core);
    let built = tauri::Builder::default()
        .plugin(navigation_lock())
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(Core(core.clone()))
        .manage(Sidecars::default())
        .invoke_handler(commands.invoke_handler())
        .build(tauri::generate_context!());
    let app = match built {
        Ok(app) => app,
        Err(error) => return refuse(&format!("KotevIQ could not open its window: {error}")),
    };
    // shortcut: no route or address is stored yet, so the window escalates each due external
    // reminder to the Authority Desk, as the headless run does; pass them once the organisation's
    // settings hold them.
    let mut window_tick = match WindowTick::start(core, WINDOW_TICK, Routes::new(), Addresses::new()) {
        Ok(tick) => Some(tick),
        Err(error) => return refuse(&format!("KotevIQ could not start its sync and reminders: {error}")),
    };
    app.run(move |handle, event| {
        if let RunEvent::Exit = event {
            handle.state::<Sidecars>().stop_all();
            if let Some(tick) = window_tick.take() {
                tick.stop();
            }
        }
    });
    ExitCode::SUCCESS
}

const IN_USE: &str = "KotevIQ is already open on this PC. Use the window that is open. If none is open, \
                      a reminder run is using KotevIQ's data folder: try again in a minute.";

fn start_failure(error: &StartError) -> String {
    match error {
        StartError::DataFolderInUse => IN_USE.to_owned(),
        _ => format!("KotevIQ did not start: {error}"),
    }
}

/// Also in a message box, because a Windows release build has no console to show stderr
/// (ADR-0047).
fn refuse(message: &str) -> ExitCode {
    say(message);
    rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title("KotevIQ").set_description(message).show();
    ExitCode::FAILURE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adr_0047_a_second_launch_is_told_the_window_is_already_open() {
        let message = start_failure(&StartError::DataFolderInUse);
        assert!(message.contains("already open"), "{message}");
    }
}
