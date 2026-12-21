use std::process::ExitCode;
use std::str::FromStr;
use std::sync::{Arc, Mutex, PoisonError};

use kotev_domain::ids::{DocId, ReqId, SuggestionId, VersionId, WorkpackId};
use kotev_domain::tender::{EvidenceForm, NonEmptyText, PageNo, RequirementStatus, Sha256Hex};
use kotev_domain::time::PlainDate;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Manager as _, RunEvent, Runtime, State};
use tauri_plugin_shell::ShellExt as _;
use tauri_plugin_shell::process::CommandChild;

use crate::app::{App, Config, DATA_DIR_UNAVAILABLE, Platform, StartError};
use crate::error::{CommandError, ErrorCode};
use crate::mode_b::{ConfigureModeBInput, GenerateOnlineDraftInput, OnlineDraftReason};
use crate::navigation::is_app_url;
use crate::reminders::{Addresses, WINDOW_TICK, WindowTick, default_data_dir};
use crate::views::AttachEvidenceInput;

/// The core every command reaches.
struct Core(Arc<App>);

const INVALID: CommandError = CommandError::new(ErrorCode::Invalid);
const UNAVAILABLE: CommandError = CommandError::new(ErrorCode::Unavailable);

#[derive(Serialize, specta::Type)]
#[serde(transparent)]
struct WireReply(#[specta(type = specta_typescript::Unknown)] Value);

/// UTC epoch milliseconds passed from JavaScript `number` (`Number.isSafeInteger`).
#[derive(Deserialize, specta::Type)]
#[serde(transparent)]
struct WireMillis(#[specta(type = specta_typescript::Number)] i64);

/// Runs a core function on a blocking thread, because it holds the store for a whole SQLite
/// transaction, and hands back its reply as JSON. Enforces the local passcode lock and refreshes
/// its idle timer on every unlocked command (FR-74).
async fn on_core<T: Serialize + Send + 'static>(
    core: State<'_, Core>,
    command: impl FnOnce(&App) -> Result<T, CommandError> + Send + 'static,
) -> Result<WireReply, CommandError> {
    let app = core.0.clone();
    let reply = tauri::async_runtime::spawn_blocking(move || {
        app.ensure_unlocked()?;
        command(&app)
    })
    .await
    .map_err(|_| UNAVAILABLE)??;
    serde_json::to_value(reply).map(WireReply).map_err(|_| INVALID)
}

/// Runs a passive background-polled command (such as `sync_status`): refuses while locked
/// without resetting the idle timeout (FR-74).
async fn on_core_passive<T: Serialize + Send + 'static>(
    core: State<'_, Core>,
    command: impl FnOnce(&App) -> Result<T, CommandError> + Send + 'static,
) -> Result<WireReply, CommandError> {
    let app = core.0.clone();
    let reply = tauri::async_runtime::spawn_blocking(move || {
        app.check_unlocked()?;
        command(&app)
    })
    .await
    .map_err(|_| UNAVAILABLE)??;
    serde_json::to_value(reply).map(WireReply).map_err(|_| INVALID)
}

/// Runs a passcode-lock command even when the application is currently locked (FR-74).
async fn on_core_allow_locked<T: Serialize + Send + 'static>(
    core: State<'_, Core>,
    command: impl FnOnce(&App) -> Result<T, CommandError> + Send + 'static,
) -> Result<WireReply, CommandError> {
    let app = core.0.clone();
    let reply = tauri::async_runtime::spawn_blocking(move || command(&app)).await.map_err(|_| UNAVAILABLE)??;
    serde_json::to_value(reply).map(WireReply).map_err(|_| INVALID)
}

/// An ID from the web view is text until it parses here.
fn parse<T: FromStr>(text: &str) -> Result<T, CommandError> {
    text.parse().map_err(|_| INVALID)
}

#[tauri::command]
#[specta::specta]
async fn session(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, App::session).await
}

#[tauri::command]
#[specta::specta]
async fn sync_status(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core_passive(core, App::sync_status).await
}

#[tauri::command]
#[specta::specta]
async fn authority_desk(core: State<'_, Core>, tender_id: String) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core_passive(core, move |app| app.authority_desk(tender_id)).await
}

#[tauri::command]
#[specta::specta]
async fn my_section(core: State<'_, Core>, tender_id: String) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.my_section(tender_id)).await
}

#[tauri::command]
#[specta::specta]
async fn open_source(core: State<'_, Core>, doc_id: String, page: u32) -> Result<WireReply, CommandError> {
    let doc_id: DocId = parse(&doc_id)?;
    let page = PageNo::new(page).ok_or(INVALID)?;
    on_core(core, move |app| app.source_page(doc_id, page)).await
}

#[tauri::command]
#[specta::specta]
async fn this_pc(core: State<'_, Core>) -> Result<WireReply, CommandError> {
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
async fn readiness_detail(core: State<'_, Core>, tender_id: String) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.readiness_detail(tender_id)).await
}

#[tauri::command]
#[specta::specta]
async fn final_polish(core: State<'_, Core>, tender_id: String) -> Result<WireReply, CommandError> {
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
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let suggestion_id: SuggestionId = parse(&suggestion_id)?;
    on_core(core, move |app| app.decide_suggestion(tender_id, suggestion_id, accepted)).await
}

#[tauri::command]
#[specta::specta]
async fn release_bid(core: State<'_, Core>, tender_id: String) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.release_bid(tender_id)).await
}

#[tauri::command]
#[specta::specta]
async fn alerts_delivery(core: State<'_, Core>, tender_id: String) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.alerts_delivery(tender_id)).await
}

#[tauri::command]
#[specta::specta]
async fn pilot_metrics(core: State<'_, Core>, tender_id: String) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.pilot_metrics(tender_id)).await
}

#[tauri::command]
#[specta::specta]
async fn heritage_search(core: State<'_, Core>, tender_id: String, query: String) -> Result<WireReply, CommandError> {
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
) -> Result<WireReply, CommandError> {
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
) -> Result<WireReply, CommandError> {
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
) -> Result<WireReply, CommandError> {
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
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.set_section_publishable_view(tender_id, publishable)).await
}

#[tauri::command]
#[specta::specta]
async fn operations_overview(core: State<'_, Core>, tender_id: String) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.operations_overview(tender_id)).await
}

#[tauri::command]
#[specta::specta]
async fn confirm_or_change_deadline(
    core: State<'_, Core>,
    tender_id: String,
    deadline_ms: WireMillis,
    tz: String,
    submission_method: String,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.confirm_or_change_deadline(tender_id, deadline_ms.0, &tz, &submission_method)).await
}

#[tauri::command]
#[specta::specta]
async fn interrogate_tender(
    core: State<'_, Core>,
    tender_id: String,
    question: String,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.interrogate_tender_view(tender_id, &question)).await
}

#[tauri::command]
#[specta::specta]
async fn export_calendar_ics(core: State<'_, Core>, tender_id: String) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.export_calendar_ics(tender_id)).await
}

#[tauri::command]
#[specta::specta]
async fn export_audit_log(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, App::export_audit_log_json).await
}

#[tauri::command]
#[specta::specta]
async fn save_heritage_folder(
    core: State<'_, Core>,
    folder_path: String,
    allow: bool,
) -> Result<WireReply, CommandError> {
    on_core(core, move |app| app.save_heritage_folder_view(&folder_path, allow)).await
}

#[tauri::command]
#[specta::specta]
async fn run_heritage_index(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, App::run_heritage_index_view).await
}

#[tauri::command]
#[specta::specta]
#[expect(clippy::too_many_arguments, reason = "Tauri IPC command fields map directly from JS payload")]
async fn record_outcome(
    core: State<'_, Core>,
    tender_id: String,
    outcome: String,
    debrief: String,
    baseline_hours: u32,
    actual_hours: u32,
    contract_value_band: Option<String>,
    currency: Option<String>,
    loss_reason_code: Option<String>,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| {
        app.record_outcome_detailed_view(
            tender_id,
            &outcome,
            &debrief,
            baseline_hours,
            actual_hours,
            contract_value_band.as_deref(),
            currency.as_deref(),
            loss_reason_code.as_deref(),
        )
    })
    .await
}

#[tauri::command]
#[specta::specta]
async fn toggle_critical_flag(
    core: State<'_, Core>,
    tender_id: String,
    critical: bool,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.toggle_critical_flag_view(tender_id, critical)).await
}

#[tauri::command]
#[specta::specta]
async fn app_lock_action(
    window: tauri::WebviewWindow,
    core: State<'_, Core>,
    action: String,
    passcode: Option<String>,
    timeout_minutes: Option<u32>,
) -> Result<WireReply, CommandError> {
    if action.eq_ignore_ascii_case("configure") && window.label() != "main" {
        return Err(CommandError::new(ErrorCode::NotAllowed));
    }
    on_core_allow_locked(core, move |app| app.app_lock_action_view(&action, passcode.as_deref(), timeout_minutes)).await
}

#[tauri::command]
#[specta::specta]
async fn ingest_document_text(
    core: State<'_, Core>,
    tender_id: String,
    file_name: String,
    amends: Option<String>,
    text: String,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let amends = amends.as_deref().map(parse::<DocId>).transpose()?;
    on_core(core, move |app| app.ingest_document_text_view(tender_id, &file_name, amends, &text)).await
}

#[tauri::command]
#[specta::specta]
async fn override_requirement(
    core: State<'_, Core>,
    tender_id: String,
    req_id: String,
    status: String,
    reason: String,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let req_id: ReqId = parse(&req_id)?;
    let status = parse_req_status(&status)?;
    let reason = NonEmptyText::new(&reason).map_err(|_| INVALID)?;
    on_core(core, move |app| app.override_requirement_view(tender_id, req_id, status, reason)).await
}

#[tauri::command]
#[specta::specta]
async fn rate_heritage_match(
    core: State<'_, Core>,
    tender_id: String,
    content_hash: String,
    useful: bool,
    forgotten: bool,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let content_hash = Sha256Hex::parse(&content_hash).map_err(|_| INVALID)?;
    on_core(core, move |app| app.rate_heritage_match(tender_id, content_hash, useful, forgotten)).await
}

#[tauri::command]
#[specta::specta]
async fn import_evaluator_scorecards(
    core: State<'_, Core>,
    format: String,
    payload: String,
) -> Result<WireReply, CommandError> {
    on_core(core, move |app| app.import_evaluator_scorecards(&format, &payload)).await
}

#[tauri::command]
#[specta::specta]
#[expect(clippy::too_many_arguments, reason = "Tauri IPC command fields map directly from JS payload")]
async fn import_eval_report(
    core: State<'_, Core>,
    tender_id: String,
    payload: String,
    dataset_kind: String,
    mode: String,
    measured_on: String,
    median_toks_hundredths: Option<u32>,
    peak_rss_mib: Option<u32>,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let measured_on: PlainDate = parse(&measured_on)?;
    on_core(core, move |app| {
        app.import_eval_report(
            tender_id,
            &payload,
            &dataset_kind,
            &mode,
            measured_on,
            median_toks_hundredths,
            peak_rss_mib,
        )
    })
    .await
}

#[tauri::command]
#[specta::specta]
async fn export_analytics_bundle(
    core: State<'_, Core>,
    tender_id: String,
    format: String,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.export_analytics_bundle(tender_id, &format)).await
}

#[tauri::command]
#[specta::specta]
async fn mode_b_status(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, App::mode_b_status).await
}

#[tauri::command]
#[specta::specta]
async fn configure_mode_b(
    core: State<'_, Core>,
    mode_a_lock: bool,
    provider_name: Option<String>,
    base_url: Option<String>,
    model: Option<String>,
    api_key: Option<String>,
    contract_verified: bool,
) -> Result<WireReply, CommandError> {
    on_core(core, move |app| {
        app.configure_mode_b(ConfigureModeBInput {
            mode_a_lock,
            provider_name: provider_name.as_deref(),
            base_url: base_url.as_deref(),
            model: model.as_deref(),
            api_key: api_key.as_deref(),
            contract_verified,
        })
    })
    .await
}

#[tauri::command]
#[specta::specta]
async fn preview_online_draft(
    core: State<'_, Core>,
    tender_id: String,
    req_id: String,
    reason: String,
    prior_draft: Option<String>,
    guidance: Option<String>,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let req_id: ReqId = parse(&req_id)?;
    let reason = OnlineDraftReason::parse(&reason)?;
    on_core(core, move |app| {
        app.preview_online_draft(tender_id, req_id, reason, prior_draft.as_deref(), guidance.as_deref())
    })
    .await
}

#[tauri::command]
#[specta::specta]
#[expect(clippy::too_many_arguments, reason = "Tauri IPC command fields map directly from JS payload")]
async fn generate_online_draft(
    core: State<'_, Core>,
    tender_id: String,
    req_id: String,
    reason: String,
    redacted_excerpt: String,
    expected_excerpt_hash: String,
    redactions: u32,
    preview_confirmed: bool,
    save_as_suggestion: bool,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let req_id: ReqId = parse(&req_id)?;
    let reason = OnlineDraftReason::parse(&reason)?;
    let expected_excerpt_hash = Sha256Hex::parse(&expected_excerpt_hash).map_err(|_| INVALID)?;
    on_core(core, move |app| {
        app.generate_online_draft(&GenerateOnlineDraftInput {
            tender_id,
            req_id,
            reason,
            redacted_excerpt: &redacted_excerpt,
            expected_excerpt_hash,
            redactions,
            preview_confirmed,
            save_as_suggestion,
        })
    })
    .await
}

#[tauri::command]
#[specta::specta]
async fn list_workpacks(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, App::list_workpacks_view).await
}

#[tauri::command]
#[specta::specta]
async fn sync_workpack(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, App::sync_workpack_view).await
}

#[tauri::command]
#[specta::specta]
async fn publish_section_version(
    core: State<'_, Core>,
    tender_id: String,
    content_base64: String,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.publish_section_version_view(tender_id, &content_base64)).await
}

#[tauri::command]
#[specta::specta]
async fn download_section_version(
    core: State<'_, Core>,
    tender_id: String,
    version_id: String,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let version_id: VersionId = parse(&version_id)?;
    on_core(core, move |app| app.download_section_version_view(tender_id, version_id)).await
}

#[tauri::command]
#[specta::specta]
async fn create_workpack(
    core: State<'_, Core>,
    title: String,
    buyer: Option<String>,
    reference_no: Option<String>,
    jurisdiction: Option<String>,
) -> Result<WireReply, CommandError> {
    on_core(core, move |app| {
        app.create_workpack_view(&title, buyer.as_deref(), reference_no.as_deref(), jurisdiction.as_deref())
    })
    .await
}

#[tauri::command]
#[specta::specta]
async fn join_workpack(core: State<'_, Core>, tender_id: String) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.join_workpack_view(tender_id)).await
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

fn build_commands() -> tauri_specta::Builder<tauri::Wry> {
    tauri_specta::Builder::<tauri::Wry>::new().commands(tauri_specta::collect_commands![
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
        set_section_publishable,
        operations_overview,
        confirm_or_change_deadline,
        interrogate_tender,
        export_calendar_ics,
        export_audit_log,
        save_heritage_folder,
        run_heritage_index,
        record_outcome,
        toggle_critical_flag,
        app_lock_action,
        ingest_document_text,
        override_requirement,
        rate_heritage_match,
        import_evaluator_scorecards,
        import_eval_report,
        export_analytics_bundle,
        mode_b_status,
        configure_mode_b,
        preview_online_draft,
        generate_online_draft,
        list_workpacks,
        sync_workpack,
        publish_section_version,
        download_section_version,
        create_workpack,
        join_workpack
    ])
}

/// Opens the window. Exits with failure, and says why on stderr and in a message box, when the
/// app cannot start.
pub fn run() -> ExitCode {
    let commands = build_commands();
    #[cfg(debug_assertions)]
    if std::env::var("KOTEV_EXPORT_SPECTA").as_deref() == Ok("1") {
        const BINDINGS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../src/bindings/commands.ts");
        if let Err(error) = commands.export(specta_typescript::Typescript::default(), BINDINGS) {
            return refuse(&format!("KotevIQ could not write {BINDINGS}: {error}"));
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
    let routes = core.configured_notification_routes();
    let mut window_tick = match WindowTick::start(core, WINDOW_TICK, routes, Addresses::new()) {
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
#[allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]
mod tests {
    use super::*;

    #[test]
    fn adr_0047_a_second_launch_is_told_the_window_is_already_open() {
        let message = start_failure(&StartError::DataFolderInUse);
        assert!(message.contains("already open"), "{message}");
    }

    #[test]
    fn adr_0023_tauri_specta_exports_all_shell_commands_to_typescript() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("commands.ts");
        build_commands().export(specta_typescript::Typescript::default(), &out).unwrap();
        let ts = std::fs::read_to_string(&out).unwrap();
        assert!(ts.contains("operations_overview"));
        assert!(ts.contains("confirm_or_change_deadline"));
        assert!(ts.contains("release_bid"));
        assert!(ts.contains("rate_heritage_match"));
        assert!(ts.contains("import_evaluator_scorecards"));
        assert!(ts.contains("import_eval_report"));
        assert!(ts.contains("export_analytics_bundle"));
        assert!(ts.contains("mode_b_status"));
        assert!(ts.contains("configure_mode_b"));
        assert!(ts.contains("preview_online_draft"));
        assert!(ts.contains("generate_online_draft"));
        assert!(ts.contains("list_workpacks"));
        assert!(ts.contains("sync_workpack"));
        assert!(ts.contains("publish_section_version"));
        assert!(ts.contains("download_section_version"));
        assert!(ts.contains("create_workpack"));
        assert!(ts.contains("join_workpack"));
    }
}
