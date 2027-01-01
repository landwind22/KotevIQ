use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;
use std::str::FromStr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use kotev_domain::ids::{
    ApprovalId, DeviceId, DocId, DoubtId, MilestoneId, MissingItemId, ReqId, SectionId, SuggestionId, Uuid7, VersionId,
    WorkpackId,
};
use kotev_domain::learning::LossReason;
use kotev_domain::readiness::{ReleaseRule, Threshold};
use kotev_domain::tender::{
    AiOutput, Binding, Counting, DoubtKind, EvidenceForm, NonEmptyText, PageNo, RequirementStatus, Sha256Hex,
};
use kotev_domain::time::PlainDate;
use kotev_domain::time::UtcMillis;
use kotev_store::TenderOutcome;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Manager as _, RunEvent, Runtime, State};
use tauri_plugin_shell::ShellExt as _;
use tauri_plugin_shell::process::CommandChild;
use tauri_plugin_updater::{Error as UpdaterError, Update, UpdaterExt as _};

use crate::app::{App, Config, DATA_DIR_UNAVAILABLE, Platform, StartError};
use crate::blind_test::PackLanguage;
use crate::diagnostics::{Diagnostics, Event, command_name};
use crate::doubts::Finding;
use crate::error::{CommandError, ErrorCode};
use crate::learning::PastTender;
use crate::mode_a::ModelServers;
use crate::mode_b::{ConfigureModeBInput, GenerateOnlineDraftInput, OnlineDraftReason};
use crate::navigation::is_app_url;
use crate::owners::SectionOwnerInput;
use crate::reminders::{Addresses, NotificationRoutesInput, Routes, WINDOW_TICK, WindowTick, default_data_dir};
use crate::reuse::Warnings;
use crate::updates::{UpdateState, UpdateView, library_notice_url_from_updater, names_a_server};
use crate::views::AttachEvidenceInput;

/// The core every command reaches.
struct Core(Arc<App>);

/// The tender files that the user chose and the window has not asked for yet. The window knows each by a number and
/// its name. The paths stay here (C-19).
#[derive(Default)]
struct ChosenTenderFiles(Mutex<(u32, BTreeMap<u32, PathBuf>)>);

#[derive(Debug, PartialEq, Eq, Serialize)]
struct ChosenFile {
    file_no: u32,
    file_name: String,
}

impl ChosenTenderFiles {
    /// The dialog can stay open for hours. When the app locked meanwhile, it answers no name and keeps no path (FR-74).
    fn keep_unlocked(&self, app: &App, paths: Vec<PathBuf>) -> Result<Vec<ChosenFile>, CommandError> {
        app.check_unlocked()?;
        Ok(self.keep(paths))
    }

    /// A new choice replaces what is left of the one before. A cancelled dialog leaves it alone.
    fn keep(&self, paths: Vec<PathBuf>) -> Vec<ChosenFile> {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (last_no, files) = &mut *kept;
        if !paths.is_empty() {
            files.clear();
        }
        paths
            .into_iter()
            .filter_map(|path| {
                let file_name = path.file_name()?.to_string_lossy().into_owned();
                *last_no = last_no.checked_add(1)?;
                files.insert(*last_no, path);
                Some(ChosenFile { file_no: *last_no, file_name })
            })
            .collect()
    }

    /// Each file is read once. A second try needs a new choice.
    fn take(&self, file_no: u32) -> Option<PathBuf> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).1.remove(&file_no)
    }

    /// The lock ends a choice, so its other files are gone too (FR-74).
    fn forget_when_locked<T>(&self, reply: Result<T, CommandError>) -> Result<T, CommandError> {
        reply.inspect_err(|refusal| {
            if refusal.code == ErrorCode::Denied {
                self.0.lock().unwrap_or_else(PoisonError::into_inner).1.clear();
            }
        })
    }
}

const INVALID: CommandError = CommandError::new(ErrorCode::Invalid);
const UNAVAILABLE: CommandError = CommandError::new(ErrorCode::Unavailable);

#[derive(Serialize, specta::Type)]
#[serde(transparent)]
struct WireReply(#[specta(type = specta_typescript::Unknown)] Value);

/// UTC epoch milliseconds passed from JavaScript `number` (`Number.isSafeInteger`).
#[derive(Deserialize, specta::Type)]
#[serde(transparent)]
struct WireMillis(#[specta(type = specta_typescript::Number)] i64);

/// How a requirement counts, as the window sends it.
#[derive(Deserialize, specta::Type)]
#[serde(transparent)]
struct WireCounting(#[specta(type = specta_typescript::Unknown)] Counting);

/// The Alerts form's route fields. Specta accepts at most ten command arguments, so the
/// route fields travel as one object named `routes`.
#[derive(Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
struct SaveNotificationRoutes {
    smtp_host: Option<String>,
    smtp_port: Option<u16>,
    smtp_user: Option<String>,
    smtp_pass: Option<String>,
    smtp_from: Option<String>,
    ntfy_url: Option<String>,
    ntfy_token: Option<String>,
    sms_url: Option<String>,
    sms_user: Option<String>,
    sms_pass: Option<String>,
    modem_port: Option<String>,
    #[serde(default)]
    sms_order: Option<Vec<String>>,
}

/// Runs a core function on a blocking thread, because it holds the store for a whole SQLite
/// transaction, and hands back its reply as JSON. Enforces the local passcode lock and refreshes
/// its idle timer on every unlocked command (FR-74).
async fn on_core<T: Serialize + Send + 'static>(
    core: State<'_, Core>,
    command: impl FnOnce(&App) -> Result<T, CommandError> + Send + 'static,
) -> Result<WireReply, CommandError> {
    run_on_core(core, App::ensure_unlocked, App::check_unlocked, command).await
}

/// Asks `before`, runs the command, and notes a failure in the diagnostic log. A command can run for minutes, so
/// `after` holds back the reply of one that outlived the lock (FR-74).
async fn run_on_core<T: Serialize + Send + 'static>(
    core: State<'_, Core>,
    before: fn(&App) -> Result<(), CommandError>,
    after: fn(&App) -> Result<(), CommandError>,
    command: impl FnOnce(&App) -> Result<T, CommandError> + Send + 'static,
) -> Result<WireReply, CommandError> {
    let app = core.0.clone();
    let name = command_name(&command);
    let ran = tauri::async_runtime::spawn_blocking(move || {
        before(&app)?;
        let reply = command(&app).inspect_err(|failure| {
            app.diagnostics().record(Event::CommandFailed { command: name, code: failure.code });
        })?;
        after(&app).map(|()| reply)
    });
    serde_json::to_value(ran.await.map_err(|_| UNAVAILABLE)??).map(WireReply).map_err(|_| INVALID)
}

/// Runs a passive background-polled command (such as `sync_status`): refuses while locked
/// without resetting the idle timeout (FR-74).
async fn on_core_passive<T: Serialize + Send + 'static>(
    core: State<'_, Core>,
    command: impl FnOnce(&App) -> Result<T, CommandError> + Send + 'static,
) -> Result<WireReply, CommandError> {
    run_on_core(core, App::check_unlocked, App::check_unlocked, command).await
}

/// Runs a passcode-lock command even when the application is currently locked (FR-74).
async fn on_core_allow_locked<T: Serialize + Send + 'static>(
    core: State<'_, Core>,
    command: impl FnOnce(&App) -> Result<T, CommandError> + Send + 'static,
) -> Result<WireReply, CommandError> {
    run_on_core(core, |_| Ok(()), |_| Ok(()), command).await
}

/// An ID from the web view is text until it parses here.
fn parse<T: FromStr>(text: &str) -> Result<T, CommandError> {
    text.parse().map_err(|_| INVALID)
}

#[tauri::command]
async fn session(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, App::session).await
}

#[tauri::command]
async fn sync_status(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core_passive(core, App::sync_status).await
}

#[tauri::command]
async fn authority_desk(core: State<'_, Core>, tender_id: String) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core_passive(core, move |app| app.authority_desk(tender_id)).await
}

#[tauri::command]
async fn my_section(
    core: State<'_, Core>,
    tender_id: String,
    section_id: Option<String>,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let section_id = section_id.as_deref().map(parse::<SectionId>).transpose()?;
    on_core(core, move |app| app.my_section(tender_id, section_id)).await
}

#[tauri::command]
async fn my_in_app_alerts(core: State<'_, Core>, tender_id: String) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core_passive(core, move |app| app.my_in_app_alerts(tender_id)).await
}

#[tauri::command]
async fn open_source(core: State<'_, Core>, doc_id: String, page: u32) -> Result<WireReply, CommandError> {
    let doc_id: DocId = parse(&doc_id)?;
    let page = PageNo::new(page).ok_or(INVALID)?;
    on_core(core, move |app| app.source_page(doc_id, page)).await
}

#[tauri::command]
async fn render_source_crop(
    core: State<'_, Core>,
    doc_id: String,
    page: u32,
    bbox: [u16; 4],
    max_width: Option<u32>,
) -> Result<WireReply, CommandError> {
    let doc_id: DocId = parse(&doc_id)?;
    let page = PageNo::new(page).ok_or(INVALID)?;
    let bbox = kotev_app::ports::NormalizedBbox::new(bbox[0], bbox[1], bbox[2], bbox[3]).ok_or(INVALID)?;
    on_core(core, move |app| app.render_source_crop(doc_id, page, bbox, max_width)).await
}

#[tauri::command]
async fn this_pc(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, App::this_pc).await
}

#[tauri::command]
async fn pin_authority(
    core: State<'_, Core>,
    directory: Vec<u8>,
    fingerprint_code: String,
) -> Result<(), CommandError> {
    on_core(core, move |app| app.pin_authority(&directory, &fingerprint_code)).await.map(|_| ())
}

#[tauri::command]
async fn first_recovery_kit(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, App::first_recovery_kit_view).await
}

#[tauri::command]
async fn start_organisation(
    core: State<'_, Core>,
    person: String,
    first_share: String,
    second_share: String,
) -> Result<(), CommandError> {
    on_core(core, move |app| app.start_organisation_view(&person, &first_share, &second_share)).await.map(|_| ())
}

#[tauri::command]
async fn work_pack_place(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, |app| Ok::<_, CommandError>(app.work_pack_place_view())).await
}

#[tauri::command]
async fn choose_work_pack_folder(
    window: tauri::WebviewWindow,
    core: State<'_, Core>,
) -> Result<WireReply, CommandError> {
    let Some(path) = pick_folder(&window, "Choose the folder your team shares")? else {
        return serde_json::to_value(serde_json::Value::Null).map(WireReply).map_err(|_| INVALID);
    };
    on_core(core, move |app| app.use_work_pack_folder(&path)).await
}

#[tauri::command]
async fn readiness_detail(core: State<'_, Core>, tender_id: String) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.readiness_detail(tender_id)).await
}

#[tauri::command]
async fn final_polish(core: State<'_, Core>, tender_id: String) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core_passive(core, move |app| app.final_polish(tender_id)).await
}

#[tauri::command]
async fn draft_suggestion(core: State<'_, Core>, tender_id: String, req_id: String) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let req_id: ReqId = parse(&req_id)?;
    on_core(core, move |app| app.draft_suggestion(tender_id, req_id)).await
}

#[tauri::command]
async fn take_back_suggestion(
    core: State<'_, Core>,
    tender_id: String,
    suggestion_id: String,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let suggestion_id: SuggestionId = parse(&suggestion_id)?;
    on_core(core, move |app| app.take_back_suggestion(tender_id, suggestion_id)).await
}

#[tauri::command]
async fn decide_suggestion(
    core: State<'_, Core>,
    tender_id: String,
    suggestion_id: String,
    accepted: bool,
    reason: String,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let suggestion_id: SuggestionId = parse(&suggestion_id)?;
    on_core(core, move |app| app.decide_suggestion(tender_id, suggestion_id, accepted, &reason)).await
}

#[tauri::command]
async fn change_trace(core: State<'_, Core>, tender_id: String) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.change_trace(tender_id)).await
}

#[tauri::command]
async fn release_bid(core: State<'_, Core>, tender_id: String) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.release_bid(tender_id)).await
}

#[tauri::command]
async fn review_release(
    core: State<'_, Core>,
    tender_id: String,
    section_id: String,
    approval_id: String,
    accepted: bool,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let section_id: SectionId = parse(&section_id)?;
    let approval_id: ApprovalId = parse(&approval_id)?;
    on_core(core, move |app| app.review_release(tender_id, section_id, approval_id, accepted)).await
}

/// The bytes and the path stay in Rust: the window learns only the name of the saved file (C-19).
#[tauri::command]
async fn save_bid_pack(
    window: tauri::WebviewWindow,
    core: State<'_, Core>,
    tender_id: String,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let suggested = on_core(core.clone(), move |app| app.bid_pack_file_name(tender_id)).await?;
    let suggested = suggested.0.as_str().ok_or(INVALID)?.to_owned();
    let Some(path) = pick_save_path(&window, "Save the bid pack", suggested)? else {
        return Ok(WireReply(serde_json::Value::Null));
    };
    on_core(core, move |app| app.save_bid_pack(tender_id, &path)).await
}

/// Opens the native save dialog on the window thread. The dialog asks before it replaces a file.
fn pick_save_path(
    window: &tauri::WebviewWindow,
    title: &'static str,
    suggested: String,
) -> Result<Option<std::path::PathBuf>, CommandError> {
    let (tx, rx) = std::sync::mpsc::channel();
    window
        .run_on_main_thread(move || {
            let dialog = rfd::FileDialog::new().set_title(title).set_file_name(suggested);
            let _ = tx.send(dialog.add_filter("Zip", &["zip"]).save_file());
        })
        .map_err(|_| UNAVAILABLE)?;
    rx.recv().map_err(|_| UNAVAILABLE)
}

#[tauri::command]
async fn alerts_delivery(core: State<'_, Core>, tender_id: String) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.alerts_delivery(tender_id)).await
}

#[tauri::command]
async fn notification_settings(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, App::notification_settings_view).await
}

#[tauri::command]
async fn save_notification_settings(
    core: State<'_, Core>,
    email: Option<String>,
    push_endpoint: Option<String>,
    sms_number: Option<String>,
    time_zone: String,
    bid_manager: bool,
) -> Result<WireReply, CommandError> {
    on_core(core, move |app| {
        app.save_notification_settings_view(
            email.as_deref(),
            push_endpoint.as_deref(),
            sms_number.as_deref(),
            &time_zone,
            bid_manager,
        )
    })
    .await
}

#[tauri::command]
async fn pilot_metrics(core: State<'_, Core>, tender_id: String) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.pilot_metrics(tender_id)).await
}

#[tauri::command]
async fn heritage_search(core: State<'_, Core>, tender_id: String, query: String) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.heritage_search(tender_id, &query)).await
}

#[tauri::command]
async fn offered_passages(core: State<'_, Core>, tender_id: String) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core_passive(core, move |app| app.offers(tender_id)).await
}

/// `content_hash` and `passage_hash` name a passage that `heritage_search` found.
#[tauri::command]
async fn offer_passage(
    core: State<'_, Core>,
    tender_id: String,
    req_id: String,
    content_hash: String,
    passage_hash: String,
    note: Option<String>,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let req_id: ReqId = parse(&req_id)?;
    let content = Sha256Hex::parse(&content_hash).map_err(|_| INVALID)?;
    let passage = Sha256Hex::parse(&passage_hash).map_err(|_| INVALID)?;
    let note = note.as_deref().map(NonEmptyText::new).transpose().map_err(|_| INVALID)?;
    on_core(core, move |app| app.offer_passage(tender_id, req_id, &content, &passage, note)).await
}

#[tauri::command]
async fn withdraw_offer(core: State<'_, Core>, tender_id: String, offer_id: String) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let offer_id: Uuid7 = parse(&offer_id)?;
    on_core(core, move |app| app.withdraw_offer(tender_id, offer_id)).await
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

fn parse_doubt_kind(value: &str) -> Result<DoubtKind, CommandError> {
    match value {
        "not_in_source" => Ok(DoubtKind::NotInSource),
        "wrong_words" => Ok(DoubtKind::WrongWords),
        "wrong_meaning" => Ok(DoubtKind::WrongMeaning),
        "weak_source" => Ok(DoubtKind::WeakSource),
        _ => Err(INVALID),
    }
}

fn parse_loss_reason(value: &str) -> Result<LossReason, CommandError> {
    match value {
        "price" => Ok(LossReason::Price),
        "technical_score" => Ok(LossReason::TechnicalScore),
        "not_conforming" => Ok(LossReason::NotConforming),
        "track_record" => Ok(LossReason::TrackRecord),
        "local_content" => Ok(LossReason::LocalContent),
        "delivery_time" => Ok(LossReason::DeliveryTime),
        "capacity" => Ok(LossReason::Capacity),
        "buyer_stopped" => Ok(LossReason::BuyerStopped),
        "other" => Ok(LossReason::Other),
        _ => Err(INVALID),
    }
}

fn parse_binding(value: &str) -> Result<Binding, CommandError> {
    match value {
        "gate" => Ok(Binding::Gate),
        "required" => Ok(Binding::Required),
        "optional" => Ok(Binding::Optional),
        _ => Err(INVALID),
    }
}

fn parse_pack_language(value: &str) -> Result<PackLanguage, CommandError> {
    match value {
        "en" => Ok(PackLanguage::En),
        "fr" => Ok(PackLanguage::Fr),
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
async fn log_missing_item(
    core: State<'_, Core>,
    tender_id: String,
    req_id: String,
    brief: String,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let req_id: ReqId = parse(&req_id)?;
    let brief = NonEmptyText::new(&brief).map_err(|_| INVALID)?;
    on_core(core, move |app| app.log_missing_item(tender_id, req_id, brief)).await
}

#[tauri::command]
async fn request_missing_item(
    core: State<'_, Core>,
    tender_id: String,
    item_id: String,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let item_id: MissingItemId = parse(&item_id)?;
    on_core(core, move |app| app.request_missing_item(tender_id, item_id)).await
}

#[tauri::command]
async fn waive_missing_item(
    core: State<'_, Core>,
    tender_id: String,
    item_id: String,
    reason: String,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let item_id: MissingItemId = parse(&item_id)?;
    let reason = NonEmptyText::new(&reason).map_err(|_| INVALID)?;
    on_core(core, move |app| app.waive_missing_item(tender_id, item_id, reason)).await
}

#[tauri::command]
async fn move_requirement(
    core: State<'_, Core>,
    tender_id: String,
    req_id: String,
    to_section_id: String,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let req_id: ReqId = parse(&req_id)?;
    let to_section_id: SectionId = parse(&to_section_id)?;
    on_core(core, move |app| app.move_requirement(tender_id, req_id, to_section_id)).await
}

#[tauri::command]
async fn set_milestone(
    core: State<'_, Core>,
    tender_id: String,
    milestone_id: Option<String>,
    name: String,
    due_ms: WireMillis,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let milestone_id = milestone_id.as_deref().map(parse::<MilestoneId>).transpose()?;
    let name = NonEmptyText::new(&name).map_err(|_| INVALID)?;
    let due_at = UtcMillis::new(due_ms.0).map_err(|_| INVALID)?;
    on_core(core, move |app| app.set_milestone(tender_id, milestone_id, name, due_at)).await
}

#[tauri::command]
async fn set_section_publishable(
    core: State<'_, Core>,
    tender_id: String,
    section_id: String,
    publishable: bool,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let section_id: SectionId = parse(&section_id)?;
    on_core(core, move |app| app.set_section_publishable_view(tender_id, section_id, publishable)).await
}

#[tauri::command]
async fn operations_overview(core: State<'_, Core>, tender_id: String) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.operations_overview(tender_id)).await
}

#[tauri::command]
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
async fn interrogate_tender(
    core: State<'_, Core>,
    tender_id: String,
    question: String,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.interrogate_tender_view(tender_id, &question)).await
}

#[tauri::command]
async fn export_calendar_ics(core: State<'_, Core>, tender_id: String) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.export_calendar_ics(tender_id)).await
}

#[tauri::command]
async fn export_audit_log(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, App::export_audit_log_json).await
}

#[tauri::command]
async fn heritage_folders(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, App::heritage_folders_view).await
}

#[tauri::command]
async fn save_heritage_folder(
    window: tauri::WebviewWindow,
    core: State<'_, Core>,
    allow: bool,
) -> Result<WireReply, CommandError> {
    let picked = pick_folder(&window, "Choose a Heritage folder")?;
    let Some(path) = picked else {
        return serde_json::to_value(serde_json::Value::Null).map(WireReply).map_err(|_| INVALID);
    };
    on_core(core, move |app| app.save_heritage_folder_view(&path.to_string_lossy(), allow)).await
}

#[tauri::command]
async fn remove_heritage_folder(
    window: tauri::WebviewWindow,
    core: State<'_, Core>,
    scope_id: String,
) -> Result<WireReply, CommandError> {
    on_core(core, move |app| {
        app.remove_heritage_folder_view(&scope_id, |path| {
            let question = format!("KotevIQ can read and search it from now on:\n{path}");
            let yes = ask(&window, "Stop leaving this folder out?", question)?;
            // The lock can close while the dialog waits, and the dialog stays on the screen.
            app.check_unlocked().map(|()| yes)
        })
    })
    .await
}

/// Asks a yes-or-no question in a native dialog, which the web view can neither draw nor answer.
fn ask(window: &tauri::WebviewWindow, title: &'static str, question: String) -> Result<bool, CommandError> {
    let (tx, rx) = std::sync::mpsc::channel();
    window
        .run_on_main_thread(move || {
            let dialog = rfd::MessageDialog::new().set_level(rfd::MessageLevel::Warning).set_title(title);
            let answer = dialog.set_description(question).set_buttons(rfd::MessageButtons::YesNo).show();
            let _ = tx.send(answer == rfd::MessageDialogResult::Yes);
        })
        .map_err(|_| UNAVAILABLE)?;
    rx.recv().map_err(|_| UNAVAILABLE)
}

/// Opens the native folder dialog on the window thread. The path stays in Rust (C-19).
fn pick_folder(window: &tauri::WebviewWindow, title: &'static str) -> Result<Option<std::path::PathBuf>, CommandError> {
    let (tx, rx) = std::sync::mpsc::channel();
    window
        .run_on_main_thread(move || {
            let picked = rfd::FileDialog::new().set_title(title).pick_folder();
            let _ = tx.send(picked);
        })
        .map_err(|_| UNAVAILABLE)?;
    rx.recv().map_err(|_| UNAVAILABLE)
}

#[tauri::command]
async fn run_heritage_index(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, App::run_heritage_index_view).await
}

#[tauri::command]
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
    lost_because: Option<String>,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let lost_because = lost_because.as_deref().map(parse_loss_reason).transpose()?;
    on_core(core, move |app| {
        app.record_outcome_detailed_view(
            tender_id,
            &outcome,
            &debrief,
            baseline_hours,
            actual_hours,
            contract_value_band.as_deref(),
            currency.as_deref(),
            lost_because,
        )
    })
    .await
}

#[tauri::command]
async fn toggle_critical_flag(
    core: State<'_, Core>,
    tender_id: String,
    critical: bool,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.toggle_critical_flag_view(tender_id, critical)).await
}

#[tauri::command]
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

/// Opens the file dialog for one or more tender files and answers their numbers and names, none when the user cancels.
#[tauri::command]
async fn choose_tender_files(
    window: tauri::WebviewWindow,
    core: State<'_, Core>,
    chosen: State<'_, ChosenTenderFiles>,
) -> Result<WireReply, CommandError> {
    core.0.ensure_unlocked()?;
    let picked = pick_tender_files(&window)?;
    let files = chosen.keep_unlocked(&core.0, picked)?;
    serde_json::to_value(files).map(WireReply).map_err(|_| INVALID)
}

/// Reads one chosen file. The window asks file by file, so it can show progress, and a locked app reads no further one.
/// Nobody has to be there for the next file, so it does not count as activity of the person (ADR-0068).
#[tauri::command]
async fn ingest_tender_file(
    core: State<'_, Core>,
    chosen: State<'_, ChosenTenderFiles>,
    tender_id: String,
    file_no: u32,
    amends: Option<String>,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let amends = amends.as_deref().map(parse::<DocId>).transpose()?;
    let path = chosen.take(file_no).ok_or(CommandError::new(ErrorCode::NotFound))?;
    let reply = on_core_passive(core, move |app| app.ingest_tender_file_view(tender_id, &path, amends)).await;
    chosen.forget_when_locked(reply)
}

#[tauri::command]
async fn with_authority_visible(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, App::with_authority_visible_view).await
}

#[tauri::command]
async fn set_with_authority_visible(core: State<'_, Core>, visible: bool) -> Result<WireReply, CommandError> {
    on_core(core, move |app| app.set_with_authority_visible_view(visible)).await
}

#[tauri::command]
async fn organisation_names(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, App::organisation_names_view).await
}

#[tauri::command]
async fn set_organisation_names(
    core: State<'_, Core>,
    names: Vec<String>,
    clients: Vec<String>,
) -> Result<WireReply, CommandError> {
    on_core(core, move |app| app.set_organisation_names_view(names, clients)).await
}

#[tauri::command]
async fn draft_win_themes(core: State<'_, Core>, tender_id: String) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.draft_win_themes_view(tender_id)).await
}

#[tauri::command]
async fn layout_check(core: State<'_, Core>, tender_id: String) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.layout_check_view(tender_id)).await
}

#[tauri::command]
async fn installed_library(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, App::installed_library_view).await
}

#[tauri::command]
async fn install_library_file(window: tauri::WebviewWindow, core: State<'_, Core>) -> Result<WireReply, CommandError> {
    let picked =
        pick_named_file(&window, "Choose a Reference Library file", "Reference Library", &["library", "json"])?;
    let Some(path) = picked else {
        return serde_json::to_value(serde_json::Value::Null).map(WireReply).map_err(|_| INVALID);
    };
    on_core(core, move |app| app.install_library_picked_view(&path)).await
}

#[tauri::command]
async fn check_library_update(handle: AppHandle, core: State<'_, Core>) -> Result<WireReply, CommandError> {
    core.0.check_unlocked()?;
    let url = core
        .0
        .configured_library_notice_url()
        .or_else(|| library_notice_url_from_updater(handle.config().plugins.0.get("updater")));
    if let (Some(url), Some(vendor)) = (url, crate::licence::vendor_key()) {
        on_core_passive(core, move |app| app.check_library_update_from_url(&url, &vendor)).await
    } else {
        on_core_passive(core, App::installed_library_view).await
    }
}

#[tauri::command]
async fn search_mail_archive(
    window: tauri::WebviewWindow,
    core: State<'_, Core>,
    query: String,
) -> Result<WireReply, CommandError> {
    let picked = pick_named_file(&window, "Choose a mailbox archive", "Mailbox", &["mbox", "mbx", "pst"])?;
    let Some(path) = picked else {
        return serde_json::to_value(serde_json::Value::Null).map(WireReply).map_err(|_| INVALID);
    };
    on_core(core, move |app| app.search_mail_archive_view(&path, &query)).await
}

#[tauri::command]
async fn submission_quality(core: State<'_, Core>, tender_id: String) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.submission_quality_view(tender_id)).await
}

#[tauri::command]
async fn winning_history(core: State<'_, Core>, tender_id: String) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.winning_history_view(tender_id)).await
}

#[tauri::command]
#[expect(clippy::too_many_arguments, reason = "Tauri IPC command fields map directly from JS payload")]
async fn add_past_tender(
    core: State<'_, Core>,
    corrects: Option<String>,
    title: String,
    outcome: String,
    buyer: Option<String>,
    contract_value_band: Option<String>,
    lost_because: Option<String>,
    debrief: String,
) -> Result<WireReply, CommandError> {
    let outcome = TenderOutcome::parse(&outcome).map_err(|_| INVALID)?;
    let corrects = corrects.as_deref().map(parse).transpose()?;
    let lost_because = lost_because.as_deref().map(parse_loss_reason).transpose()?;
    let past = PastTender { corrects, title, outcome, buyer, contract_value_band, lost_because, debrief };
    on_core(core, move |app| app.add_past_tender_view(past)).await
}

#[tauri::command]
async fn proven_set(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, App::proven_set_view).await
}

#[tauri::command]
async fn save_proven_set_item(
    core: State<'_, Core>,
    file_name: String,
    note: String,
) -> Result<WireReply, CommandError> {
    on_core(core, move |app| app.save_proven_set_item_view(&file_name, &note)).await
}

#[tauri::command]
async fn hand_over_proven_set(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, App::hand_over_proven_set_view).await
}

#[tauri::command]
async fn proven_set_archive(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, App::proven_set_archive_view).await
}

fn pick_named_file(
    window: &tauri::WebviewWindow,
    title: &str,
    filter_name: &str,
    extensions: &[&str],
) -> Result<Option<std::path::PathBuf>, CommandError> {
    let title = title.to_owned();
    let filter_name = filter_name.to_owned();
    let extensions: Vec<String> = extensions.iter().map(|ext| (*ext).to_owned()).collect();
    let (tx, rx) = std::sync::mpsc::channel();
    window
        .run_on_main_thread(move || {
            let ext_refs: Vec<&str> = extensions.iter().map(String::as_str).collect();
            let picked = rfd::FileDialog::new().set_title(&title).add_filter(&filter_name, &ext_refs).pick_file();
            let _ = tx.send(picked);
        })
        .map_err(|_| UNAVAILABLE)?;
    rx.recv().map_err(|_| UNAVAILABLE)
}

/// Opens the native file dialog on the window thread. The path stays in Rust (C-19).
fn pick_tender_files(window: &tauri::WebviewWindow) -> Result<Vec<PathBuf>, CommandError> {
    let (tx, rx) = std::sync::mpsc::channel();
    window
        .run_on_main_thread(move || {
            let picked = rfd::FileDialog::new()
                .set_title("Choose tender files")
                .add_filter(
                    "Tender files",
                    &["pdf", "docx", "doc", "xlsx", "xls", "pptx", "ppt", "zip", "txt", "text", "md", "markdown"],
                )
                .pick_files();
            let _ = tx.send(picked.unwrap_or_default());
        })
        .map_err(|_| UNAVAILABLE)?;
    rx.recv().map_err(|_| UNAVAILABLE)
}

#[tauri::command]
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

/// `least_bp` is the score that the rule asks for, in basis points.
#[tauri::command]
async fn set_bid_rules(
    core: State<'_, Core>,
    tender_id: String,
    rule: String,
    least_bp: u16,
    components: Vec<String>,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let least = Threshold::new(least_bp).map_err(|_| INVALID)?;
    let release = match rule.as_str() {
        "overall" => ReleaseRule::Overall(least),
        "others" => ReleaseRule::Others(least),
        _ => return Err(INVALID),
    };
    on_core(core, move |app| app.set_bid_rules(tender_id, release, components)).await
}

#[tauri::command]
async fn rule_on_gate(
    core: State<'_, Core>,
    tender_id: String,
    req_id: String,
    is_gate: bool,
    reason: String,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let req_id: ReqId = parse(&req_id)?;
    let reason = NonEmptyText::new(&reason).map_err(|_| INVALID)?;
    on_core(core, move |app| app.rule_on_gate(tender_id, req_id, is_gate, reason)).await
}

#[tauri::command]
async fn rule_on_counting(
    core: State<'_, Core>,
    tender_id: String,
    req_id: String,
    counting: WireCounting,
    reason: String,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let req_id: ReqId = parse(&req_id)?;
    let reason = NonEmptyText::new(&reason).map_err(|_| INVALID)?;
    on_core(core, move |app| app.rule_on_counting(tender_id, req_id, counting.0, reason)).await
}

/// Without `accepted_at` the doubt is about the requirement as it was read, and with it about the text of the last
/// release that was accepted at that moment.
#[tauri::command]
async fn raise_doubt(
    core: State<'_, Core>,
    tender_id: String,
    req_id: String,
    accepted_at: Option<WireMillis>,
    kind: String,
    note: String,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let req_id: ReqId = parse(&req_id)?;
    let accepted_at = accepted_at.map(|at| UtcMillis::new(at.0)).transpose().map_err(|_| INVALID)?;
    let about = accepted_at.map_or(AiOutput::Reading, |accepted_at| AiOutput::InsertedText { accepted_at });
    let kind = parse_doubt_kind(&kind)?;
    let note = NonEmptyText::new(&note).map_err(|_| INVALID)?;
    on_core(core, move |app| app.raise_doubt(tender_id, req_id, about, kind, note)).await
}

/// `quote` holds the words that the tender really has and `binding` how binding they are, for the outcome `corrected` alone.
#[tauri::command]
async fn settle_doubt(
    core: State<'_, Core>,
    tender_id: String,
    doubt_id: String,
    outcome: String,
    quote: Option<String>,
    binding: Option<String>,
    reason: String,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let doubt_id: DoubtId = parse(&doubt_id)?;
    let finding = match (outcome.as_str(), quote, binding) {
        ("stands", None, None) => Finding::Stands,
        ("struck", None, None) => Finding::Struck,
        ("corrected", Some(quote), Some(binding)) => Finding::Corrected {
            quote: NonEmptyText::new(&quote).map_err(|_| INVALID)?,
            binding: parse_binding(&binding)?,
        },
        _ => return Err(INVALID),
    };
    let reason = NonEmptyText::new(&reason).map_err(|_| INVALID)?;
    on_core(core, move |app| app.settle_doubt(tender_id, doubt_id, finding, &reason)).await
}

#[tauri::command]
async fn allow_reuse(
    core: State<'_, Core>,
    content_hash: String,
    flags: Vec<String>,
    clients: Vec<String>,
    is_allowed: bool,
) -> Result<WireReply, CommandError> {
    let content_hash = Sha256Hex::parse(&content_hash).map_err(|_| INVALID)?;
    let shown = serde_json::json!({ "flags": flags, "clients": clients });
    let shown = serde_json::from_value::<Warnings>(shown).map_err(|_| INVALID)?;
    on_core(core, move |app| app.allow_reuse(content_hash, is_allowed.then_some(&shown))).await
}

#[tauri::command]
async fn rate_heritage_match(
    core: State<'_, Core>,
    tender_id: String,
    section_id: String,
    content_hash: String,
    useful: bool,
    forgotten: bool,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let section_id: SectionId = parse(&section_id)?;
    let content_hash = Sha256Hex::parse(&content_hash).map_err(|_| INVALID)?;
    on_core(core, move |app| app.rate_heritage_match(tender_id, section_id, content_hash, useful, forgotten)).await
}

/// Saves the pack of one evaluator (FR-100). The bytes and the path stay in Rust, as for the bid pack.
#[tauri::command]
async fn save_blind_pack(
    window: tauri::WebviewWindow,
    core: State<'_, Core>,
    tender_id: String,
    evaluator: u8,
    agreed_gap_bp: u16,
    language: String,
) -> Result<WireReply, CommandError> {
    let (tender_id, language) = (parse(&tender_id)?, parse_pack_language(&language)?);
    let suggested = on_core(core.clone(), move |app| app.blind_pack_file_name(tender_id, evaluator)).await?;
    let suggested = suggested.0.as_str().ok_or(INVALID)?.to_owned();
    let Some(path) = pick_save_path(&window, "Save the pack of an evaluator", suggested)? else {
        return Ok(WireReply(serde_json::Value::Null));
    };
    on_core(core, move |app| app.save_blind_pack(tender_id, evaluator, agreed_gap_bp, language, &path)).await
}

#[tauri::command]
async fn read_blind_sheet(
    window: tauri::WebviewWindow,
    core: State<'_, Core>,
    tender_id: String,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let Some(path) = pick_named_file(&window, "Choose a score sheet that came back", "Score sheet", &["csv"])? else {
        return Ok(WireReply(serde_json::Value::Null));
    };
    on_core(core, move |app| app.read_blind_sheet(tender_id, &path)).await
}

#[tauri::command]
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
async fn export_analytics_bundle(
    core: State<'_, Core>,
    tender_id: String,
    format: String,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.export_analytics_bundle(tender_id, &format)).await
}

#[tauri::command]
async fn mode_b_status(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, App::mode_b_status).await
}

#[tauri::command]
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
async fn list_workpacks(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, App::list_workpacks_view).await
}

#[tauri::command]
async fn sync_workpack(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, App::sync_workpack_view).await
}

#[tauri::command]
async fn publish_section_version(
    core: State<'_, Core>,
    tender_id: String,
    section_id: String,
    content_base64: String,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let section_id: SectionId = parse(&section_id)?;
    on_core(core, move |app| app.publish_section_version_view(tender_id, section_id, &content_base64)).await
}

#[tauri::command]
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
async fn create_workpack(
    core: State<'_, Core>,
    title: String,
    buyer: Option<String>,
    reference_no: Option<String>,
    jurisdiction: Option<String>,
    owners: Vec<SectionOwnerInput>,
) -> Result<WireReply, CommandError> {
    on_core(core, move |app| {
        app.create_workpack_view(&title, buyer.as_deref(), reference_no.as_deref(), jurisdiction.as_deref(), &owners)
    })
    .await
}

#[tauri::command]
async fn section_owners(core: State<'_, Core>, tender_id: Option<String>) -> Result<WireReply, CommandError> {
    let tender_id = tender_id.as_deref().map(parse::<WorkpackId>).transpose()?;
    on_core(core, move |app| app.section_owners_view(tender_id)).await
}

#[tauri::command]
async fn set_section_owners(
    core: State<'_, Core>,
    tender_id: String,
    owners: Vec<SectionOwnerInput>,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.set_section_owners_view(tender_id, &owners)).await
}

#[tauri::command]
async fn join_workpack(core: State<'_, Core>, tender_id: String) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.join_workpack_view(tender_id)).await
}

#[tauri::command]
async fn recover_keys(
    core: State<'_, Core>,
    tender_id: String,
    old_directory: Vec<u8>,
    old_code: String,
    first_share: String,
    second_share: String,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.recover_keys_view(tender_id, &old_directory, &old_code, &first_share, &second_share))
        .await
}

#[tauri::command]
async fn next_recovery_kit(
    core: State<'_, Core>,
    first_share: String,
    second_share: String,
) -> Result<WireReply, CommandError> {
    on_core(core, move |app| app.next_recovery_kit_view(&first_share, &second_share)).await
}

#[tauri::command]
async fn change_recovery_kit(
    core: State<'_, Core>,
    first_share: String,
    second_share: String,
) -> Result<WireReply, CommandError> {
    on_core(core, move |app| app.change_recovery_kit_view(&first_share, &second_share)).await
}

#[tauri::command]
async fn rewrite_recovery_grants(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, App::rewrite_recovery_grants_view).await
}

#[tauri::command]
async fn take_over_proposal(
    core: State<'_, Core>,
    tender_id: String,
    lost: String,
    lost_at: WireMillis,
    successor: String,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    let lost: DeviceId = parse(&lost)?;
    let successor: DeviceId = parse(&successor)?;
    let lost_at = UtcMillis::new(lost_at.0).map_err(|_| INVALID)?;
    on_core(core, move |app| app.take_over_proposal_view(tender_id, lost, lost_at, successor)).await
}

#[tauri::command]
async fn take_over(
    core: State<'_, Core>,
    tender_id: String,
    keep_code: String,
    removed: Vec<String>,
    first_share: String,
    second_share: String,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.take_over_view(tender_id, &keep_code, &removed, &first_share, &second_share)).await
}

#[tauri::command]
async fn rotate_key(core: State<'_, Core>, tender_id: String, removed: Vec<String>) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.rotate_key_view(tender_id, &removed)).await
}

#[tauri::command]
async fn hand_over(
    core: State<'_, Core>,
    tender_id: String,
    new_directory: Vec<u8>,
    new_code: String,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.hand_over_view(tender_id, &new_directory, &new_code)).await
}

#[tauri::command]
async fn request_early_shred(
    core: State<'_, Core>,
    tender_id: String,
    first_share: String,
    second_share: String,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.request_early_shred_view(tender_id, &first_share, &second_share)).await
}

#[tauri::command]
async fn reanchor(
    core: State<'_, Core>,
    tender_id: String,
    first_share: String,
    second_share: String,
) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.reanchor_view(tender_id, &first_share, &second_share)).await
}

#[tauri::command]
async fn directory_view(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, App::directory_view).await
}

#[tauri::command]
async fn add_directory_device(
    core: State<'_, Core>,
    public_keys: String,
    key_id: Option<String>,
    person: Option<String>,
    role: String,
    fingerprint_code: String,
) -> Result<WireReply, CommandError> {
    on_core(core, move |app| {
        app.add_directory_device_view(&public_keys, key_id.as_deref(), person.as_deref(), &role, &fingerprint_code)
    })
    .await
}

#[tauri::command]
async fn mark_directory_inactive(core: State<'_, Core>, device_id: String) -> Result<WireReply, CommandError> {
    let device_id: DeviceId = parse(&device_id)?;
    on_core(core, move |app| app.mark_directory_inactive_view(device_id)).await
}

#[tauri::command]
async fn sign_directory(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, App::sign_directory_view).await
}

#[tauri::command]
async fn deliver_keys(core: State<'_, Core>, tender_id: String) -> Result<WireReply, CommandError> {
    let tender_id: WorkpackId = parse(&tender_id)?;
    on_core(core, move |app| app.deliver_keys(tender_id).map(|()| true).map_err(CommandError::from)).await
}

#[tauri::command]
async fn confirm_repin(
    core: State<'_, Core>,
    directory: Vec<u8>,
    fingerprint_code: String,
) -> Result<(), CommandError> {
    on_core(core, move |app| app.confirm_repin(&directory, &fingerprint_code)).await.map(|_| ())
}

#[tauri::command]
async fn wipe_heritage_index(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, |app| app.wipe_heritage_index().map(|()| true).map_err(CommandError::from)).await
}

#[tauri::command]
async fn pinned_authority_code(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, App::pinned_authority_code_view).await
}

#[tauri::command]
async fn key_ring_view(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, App::key_ring_view).await
}

#[tauri::command]
async fn revoke_key(core: State<'_, Core>, key_id: String) -> Result<WireReply, CommandError> {
    on_core(core, move |app| app.revoke_key_view(&key_id)).await
}

#[tauri::command]
async fn reassign_key(core: State<'_, Core>, key_id: String, successor: String) -> Result<WireReply, CommandError> {
    on_core(core, move |app| app.reassign_key_view(&key_id, &successor)).await
}

#[tauri::command]
async fn rename_key(core: State<'_, Core>, key_id: String, person: String) -> Result<WireReply, CommandError> {
    on_core(core, move |app| app.rename_key_view(&key_id, &person)).await
}

#[tauri::command]
async fn destroy_local_data(
    core: State<'_, Core>,
    confirm: String,
    told: Option<u32>,
) -> Result<WireReply, CommandError> {
    on_core(core, move |app| app.destroy_local_data_view(&confirm, told)).await
}

#[tauri::command]
async fn install_licence_file(window: tauri::WebviewWindow, core: State<'_, Core>) -> Result<WireReply, CommandError> {
    let picked = pick_named_file(&window, "Choose a signed licence file", "Licence", &["json"])?;
    let Some(path) = picked else {
        return serde_json::to_value(serde_json::Value::Null).map(WireReply).map_err(|_| INVALID);
    };
    on_core(core, move |app| app.install_licence_picked_view(&path)).await
}

#[tauri::command]
async fn licence(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core_passive(core, App::licence_view).await
}

#[tauri::command]
async fn diagnostic_log(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, App::diagnostic_log_view).await
}

/// The update the window offered, kept until the person asks for it.
#[derive(Default)]
struct OfferedUpdate(Mutex<Option<Update>>);

const UPDATE_CHECK_LIMIT: Duration = Duration::from_secs(20);
const UPDATE_DOWNLOAD_LIMIT: Duration = Duration::from_mins(20);

/// Asks the update server of this build for a newer version. The request names this version, the
/// operating system and the processor, and nothing about the organisation.
#[tauri::command]
async fn check_for_update(
    handle: AppHandle,
    core: State<'_, Core>,
    offered: State<'_, OfferedUpdate>,
) -> Result<WireReply, CommandError> {
    core.0.check_unlocked()?;
    let found = if names_a_server(handle.config().plugins.0.get("updater")) {
        newer_version(&handle).await.map_err(|error| update_failure(&core.0, &error))?
    } else {
        return reply(&UpdateView::without_an_offer(UpdateState::NoServer));
    };
    let view = found.as_ref().map_or_else(
        || UpdateView::without_an_offer(UpdateState::UpToDate),
        |update| UpdateView::with(UpdateState::Available, update.version.clone()),
    );
    *offered.0.lock().unwrap_or_else(PoisonError::into_inner) = found;
    reply(&view)
}

/// Downloads, checks and installs the version the person agreed to. On Windows the installer
/// takes over: it closes KotevIQ and opens the new version, so this does not return there.
#[tauri::command]
async fn install_update(
    core: State<'_, Core>,
    offered: State<'_, OfferedUpdate>,
    version: String,
) -> Result<WireReply, CommandError> {
    core.0.ensure_unlocked()?;
    let agreed = offered.0.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let update = agreed.filter(|update| update.version == version).ok_or(CommandError::new(ErrorCode::NotFound))?;
    let installer = update.download(|_, _| {}, || {}).await.map_err(|error| update_failure(&core.0, &error))?;
    let app = core.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        // Noted first, because on Windows the next line ends the process.
        app.diagnostics().record(Event::UpdateInstalled);
        update.install(installer).map_err(|error| update_failure(&app, &error))
    })
    .await
    .map_err(|_| UNAVAILABLE)??;
    reply(&UpdateView::with(UpdateState::Installed, version))
}

async fn newer_version<R: Runtime>(handle: &AppHandle<R>) -> Result<Option<Update>, UpdaterError> {
    let ending = handle.clone();
    let updater = handle
        .updater_builder()
        .timeout(UPDATE_CHECK_LIMIT)
        .on_before_exit(move || {
            end_background(&ending);
            ending.cleanup_before_exit();
        })
        .build()?;
    let Some(mut update) = updater.check().await? else { return Ok(None) };
    if update.download_url.scheme() != "https" {
        return Err(UpdaterError::Network("the installer's address is not HTTPS".to_owned()));
    }
    update.timeout = Some(UPDATE_DOWNLOAD_LIMIT);
    Ok(Some(update))
}

fn update_failure(app: &App, error: &UpdaterError) -> CommandError {
    let (why, code) = match error {
        UpdaterError::Minisign(_)
        | UpdaterError::Base64(_)
        | UpdaterError::SignatureUtf8(_)
        | UpdaterError::MissingSignedVersion
        | UpdaterError::SignedVersionMismatch { .. } => ("the signature is not valid", ErrorCode::UpdateNotGenuine),
        UpdaterError::Reqwest(_) | UpdaterError::Network(_) | UpdaterError::ReleaseNotFound => {
            ("the update server did not answer", ErrorCode::Unavailable)
        }
        _ => ("the update could not be read or installed", ErrorCode::Unavailable),
    };
    app.diagnostics().record(Event::UpdateFailed(why));
    CommandError::new(code)
}

fn reply(view: &impl Serialize) -> Result<WireReply, CommandError> {
    serde_json::to_value(view).map(WireReply).map_err(|_| INVALID)
}

#[tauri::command]
async fn replace_authority_pc(
    core: State<'_, Core>,
    old_directory: Vec<u8>,
    old_code: String,
    first_share: String,
    second_share: String,
) -> Result<WireReply, CommandError> {
    on_core(core, move |app| app.replace_authority_pc_view(&old_directory, &old_code, &first_share, &second_share))
        .await
}

#[tauri::command]
async fn sms_enabled(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, App::sms_enabled_view).await
}

#[tauri::command]
async fn set_sms_enabled(core: State<'_, Core>, enabled: bool) -> Result<WireReply, CommandError> {
    on_core(core, move |app| app.set_sms_enabled_view(enabled)).await
}

#[tauri::command]
async fn standby_pc(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, App::standby_pc_view).await
}

#[tauri::command]
async fn set_standby_pc(core: State<'_, Core>, device_id: Option<String>) -> Result<WireReply, CommandError> {
    let named = match device_id {
        Some(text) => Some(DeviceId::from_str(&text).map_err(|_| INVALID)?),
        None => None,
    };
    on_core(core, move |app| app.set_standby_pc_view(named)).await
}

#[tauri::command]
async fn notification_routes(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, App::notification_routes_view).await
}

#[tauri::command]
async fn save_notification_routes(
    core: State<'_, Core>,
    routes: SaveNotificationRoutes,
) -> Result<WireReply, CommandError> {
    on_core(core, move |app| {
        app.save_notification_routes_view(&NotificationRoutesInput {
            smtp_host: routes.smtp_host,
            smtp_port: routes.smtp_port,
            smtp_user: routes.smtp_user,
            smtp_pass: routes.smtp_pass,
            smtp_from: routes.smtp_from,
            ntfy_url: routes.ntfy_url,
            ntfy_token: routes.ntfy_token,
            sms_url: routes.sms_url,
            sms_user: routes.sms_user,
            sms_pass: routes.sms_pass,
            modem_port: routes.modem_port,
            sms_order: routes.sms_order,
        })
    })
    .await
}

#[tauri::command]
async fn test_notification_route(core: State<'_, Core>, channel: String) -> Result<WireReply, CommandError> {
    on_core(core, move |app| app.test_notification_route_view(&channel)).await
}

#[tauri::command]
async fn check_sms_health(core: State<'_, Core>) -> Result<WireReply, CommandError> {
    on_core(core, App::check_sms_health_view).await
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

#[expect(clippy::too_many_lines, reason = "a list with one line for each command")]
fn build_commands() -> tauri_specta::Builder<tauri::Wry> {
    tauri_specta::Builder::<tauri::Wry>::new().commands(tauri_specta::collect_commands![
        session,
        sync_status,
        authority_desk,
        my_section,
        my_in_app_alerts,
        open_source,
        render_source_crop,
        this_pc,
        pin_authority,
        first_recovery_kit,
        start_organisation,
        work_pack_place,
        choose_work_pack_folder,
        readiness_detail,
        final_polish,
        decide_suggestion,
        change_trace,
        draft_suggestion,
        take_back_suggestion,
        release_bid,
        review_release,
        save_bid_pack,
        alerts_delivery,
        notification_settings,
        save_notification_settings,
        pilot_metrics,
        heritage_folders,
        heritage_search,
        offered_passages,
        offer_passage,
        withdraw_offer,
        update_requirement_status,
        attach_evidence,
        log_missing_item,
        request_missing_item,
        waive_missing_item,
        move_requirement,
        set_milestone,
        set_section_publishable,
        operations_overview,
        confirm_or_change_deadline,
        interrogate_tender,
        export_calendar_ics,
        export_audit_log,
        save_heritage_folder,
        remove_heritage_folder,
        run_heritage_index,
        record_outcome,
        toggle_critical_flag,
        app_lock_action,
        choose_tender_files,
        ingest_tender_file,
        with_authority_visible,
        set_with_authority_visible,
        organisation_names,
        set_organisation_names,
        draft_win_themes,
        layout_check,
        installed_library,
        install_library_file,
        check_library_update,
        search_mail_archive,
        submission_quality,
        winning_history,
        add_past_tender,
        proven_set,
        save_proven_set_item,
        hand_over_proven_set,
        proven_set_archive,
        override_requirement,
        set_bid_rules,
        rule_on_gate,
        rule_on_counting,
        raise_doubt,
        settle_doubt,
        allow_reuse,
        rate_heritage_match,
        save_blind_pack,
        read_blind_sheet,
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
        section_owners,
        set_section_owners,
        join_workpack,
        recover_keys,
        next_recovery_kit,
        change_recovery_kit,
        rewrite_recovery_grants,
        take_over_proposal,
        take_over,
        rotate_key,
        hand_over,
        request_early_shred,
        reanchor,
        directory_view,
        add_directory_device,
        mark_directory_inactive,
        sign_directory,
        deliver_keys,
        confirm_repin,
        wipe_heritage_index,
        pinned_authority_code,
        key_ring_view,
        revoke_key,
        reassign_key,
        rename_key,
        destroy_local_data,
        install_licence_file,
        licence,
        diagnostic_log,
        check_for_update,
        install_update,
        replace_authority_pc,
        sms_enabled,
        set_sms_enabled,
        standby_pc,
        set_standby_pc,
        notification_routes,
        save_notification_routes,
        test_notification_route,
        check_sms_health
    ])
}

/// What works beside the window and must end with it.
struct ShellBackground {
    window_tick: Option<WindowTick>,
    heritage_watch: Option<crate::watch::HeritageWatch>,
    models: Arc<ModelServers>,
}

fn start_background(core: &Arc<App>, every: std::time::Duration) -> std::io::Result<ShellBackground> {
    let window_tick = WindowTick::start(core.clone(), every, Routes::new(), Addresses::new())?;
    let heritage_watch = crate::watch::HeritageWatch::start(core.clone()).ok();
    Ok(ShellBackground { window_tick: Some(window_tick), heritage_watch, models: Arc::default() })
}

/// Checks and loads the local models on a thread of their own, because that can take minutes and
/// the window must not wait for it.
fn start_local_models(core: Arc<App>, models: Arc<ModelServers>) -> std::io::Result<()> {
    let load = move || {
        if let Some(started) = models.start_if_ready(core.data_dir()) {
            core.diagnostics().record(Event::LocalModels {
                generator: started.generator_url.is_some(),
                embedder: started.embedder_url.is_some(),
            });
            core.attach_mode_a_with_pids(
                started.generator_url,
                started.generator_model,
                started.generator_pid,
                started.embedder_url,
                started.embedder_pid,
                started.session_key,
            );
        }
    };
    std::thread::Builder::new().name("kotev-local-models".into()).spawn(load).map(drop)
}

/// Runs before the process ends: when the window closes, and before an update takes over.
fn end_background<R: Runtime>(handle: &AppHandle<R>) {
    handle.state::<Sidecars>().stop_all();
    let background = handle.state::<Mutex<ShellBackground>>();
    let mut background = background.lock().unwrap_or_else(PoisonError::into_inner);
    background.models.stop();
    if let Some(tick) = background.window_tick.take() {
        tick.stop();
    }
    if let Some(watch) = background.heritage_watch.take() {
        watch.stop();
    }
}

fn handle_run_event<R: Runtime>(handle: &AppHandle<R>, event: &RunEvent) {
    if let RunEvent::Exit = event {
        end_background(handle);
    }
}

#[cfg(debug_assertions)]
fn export_bindings_when_asked(commands: &tauri_specta::Builder<tauri::Wry>) -> Result<(), String> {
    const BINDINGS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../src/bindings/commands.ts");
    if std::env::var("KOTEV_EXPORT_SPECTA").as_deref() != Ok("1") {
        return Ok(());
    }
    let exported = commands.export(specta_typescript::Typescript::default(), BINDINGS);
    exported.map_err(|error| format!("KotevIQ could not write {BINDINGS}: {error}"))
}

/// Opens the window. Exits with failure, and says why on stderr and in a message box, when the
/// app cannot start.
pub fn run() -> ExitCode {
    let commands = build_commands();
    #[cfg(debug_assertions)]
    if let Err(problem) = export_bindings_when_asked(&commands) {
        return refuse(&problem);
    }
    let core = match start() {
        Ok(core) => core,
        Err(error) => return refuse(&start_failure(&error)),
    };
    core.diagnostics().record(Event::Started);
    let core = Arc::new(core);
    let built = tauri::Builder::default()
        .plugin(navigation_lock())
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(Core(core.clone()))
        .manage(Sidecars::default())
        .manage(OfferedUpdate::default())
        .manage(ChosenTenderFiles::default())
        .invoke_handler(commands.invoke_handler())
        .build(tauri::generate_context!());
    let app = match built {
        Ok(app) => app,
        Err(error) => return refuse(&format!("KotevIQ could not open its window: {error}")),
    };
    let background = match start_background(&core, WINDOW_TICK) {
        Ok(background) => background,
        Err(error) => return refuse(&format!("KotevIQ could not start its sync and reminders: {error}")),
    };
    // Without its thread the app keeps its search by words, as on a PC with no local model.
    let _ = start_local_models(core, background.models.clone());
    app.manage(Mutex::new(background));
    app.run(|handle, event| handle_run_event(handle, &event));
    ExitCode::SUCCESS
}

const IN_USE: &str = "KotevIQ is already open on this PC. Use the window that is open. If none is open, \
                      a reminder run is using KotevIQ's data folder: try again in a minute.";

fn start_failure(error: &StartError) -> String {
    if let Some(dir) = default_data_dir() {
        Diagnostics::in_folder(&dir).record(Event::StartRefused(match error {
            StartError::NoSecretStore => "no secret store",
            StartError::DataFolderInUse => "the data folder is in use",
            StartError::Port(refusal) => refusal.context,
        }));
    }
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
        for command in [
            "review_release",
            "request_missing_item",
            "waive_missing_item",
            "move_requirement",
            "set_milestone",
            "set_bid_rules",
            "rule_on_gate",
            "rule_on_counting",
            "raise_doubt",
            "settle_doubt",
            "draft_suggestion",
            "take_back_suggestion",
            "change_trace",
            "offered_passages",
            "offer_passage",
            "withdraw_offer",
        ] {
            assert!(ts.contains(command), "{command}");
        }
        assert!(ts.contains("rate_heritage_match"));
        assert!(ts.contains("save_blind_pack"));
        assert!(ts.contains("read_blind_sheet"));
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
        assert!(ts.contains("choose_tender_files"));
        assert!(ts.contains("ingest_tender_file"));
        assert!(ts.contains("install_library_file"));
        assert!(ts.contains("search_mail_archive"));
        assert!(ts.contains("open_source"));
        assert!(ts.contains("render_source_crop"));
        assert!(ts.contains("check_sms_health"));
        assert!(!ts.contains("ingest_document_text"));
    }

    fn invoke(
        webview: &tauri::WebviewWindow<tauri::test::MockRuntime>,
        cmd: &str,
        body: serde_json::Value,
    ) -> Result<serde_json::Value, serde_json::Value> {
        tauri::test::get_ipc_response(
            webview,
            tauri::webview::InvokeRequest {
                cmd: cmd.into(),
                callback: tauri::ipc::CallbackFn(0),
                error: tauri::ipc::CallbackFn(1),
                url: if cfg!(windows) { "http://tauri.localhost" } else { "tauri://localhost" }.parse().unwrap(),
                body: tauri::ipc::InvokeBody::Json(body),
                headers: tauri::http::HeaderMap::default(),
                invoke_key: tauri::test::INVOKE_KEY.to_string(),
            },
        )
        .map(|reply| reply.deserialize().unwrap())
    }

    /// One Authority PC with a tender page the shell can open.
    fn enrolled_authority_with_a_tender_page() -> (tempfile::TempDir, Arc<App>, String) {
        use kotev_app::ports::{ParsedDocument, ParsedPage};
        use kotev_crypto::directory::{DeviceStatus, Directory, DirectoryEntry};
        use kotev_crypto::entropy::SeededEntropy;
        use kotev_crypto::recovery::RecoveryKey;
        use kotev_domain::event::{DocumentAdded, EventBody, SectionSeed, TenderCreated};
        use kotev_domain::org::{Department, Package, Role};
        use kotev_domain::tender::{DocKind, PageNo, ReadabilityReport};
        use kotev_testkit::fakes::{ManualClock, SeqIds};
        use kotev_testkit::fixtures::{id, sha, text, ts, tz};

        use crate::secrets::MemorySecretStore;

        let root = tempfile::tempdir().unwrap();
        let workpack_dir = root.path().join("workpack");
        std::fs::create_dir(&workpack_dir).unwrap();
        let app = Arc::new(
            App::open(
                &Config { data_dir: root.path().join("authority"), workpack_dir },
                Platform {
                    secrets: Arc::new(MemorySecretStore::default()),
                    clock: Arc::new(ManualClock::at(ts("2027-02-01T08:00:00Z"))),
                    ids: Arc::new(SeqIds::from(1_000_000)),
                    entropy: Arc::new(SeededEntropy::new(1)),
                    time_zone: tz("Africa/Lagos"),
                },
            )
            .unwrap(),
        );
        let recovery = RecoveryKey::generate(&SeededEntropy::new(99)).unwrap();
        let listed = Directory {
            org_id: id(5),
            serial: 1,
            recovery_public: recovery.public().unwrap(),
            recovery_change: None,
            earlier_recovery_changes: Vec::new(),
            earlier_attested: None,
            devices: vec![DirectoryEntry {
                device: app.device_public().unwrap(),
                key_id: id(1),
                role: Role::Authority,
                status: DeviceStatus::Active,
            }],
        };
        app.sign_directory(&listed, Package::Core).unwrap();
        let workpack_id = app
            .open_work_pack(TenderCreated {
                org_id: id(5),
                title: text("Gas Pipeline EPC, Lot 2"),
                buyer: Some("National Energy Authority".into()),
                reference_no: Some("NEA/2027/014".into()),
                jurisdiction: Some("NG".into()),
                sequencer: app.device_id(),
                sections: vec![SectionSeed { section_id: id(30), department: Department::Hse, owner_key_id: id(1) }],
            })
            .unwrap();
        let pages = ParsedDocument {
            sha256: sha(11),
            pages: vec![ParsedPage {
                number: PageNo::new(1).unwrap(),
                text: "6.1 The bidder shall hold a valid ISO 45001 certificate, or the bid will be disqualified."
                    .to_owned(),
                heading_path: vec!["6 Health, Safety and Environment".to_owned()],
                ocr_used: false,
                ocr_confidence: None,
                page_kind: kotev_app::ports::PageKind::Native,
                blocks: Vec::new(),
            }],
            margins: String::new(),
            ocr_provenance: None,
        };
        let doc_id = id(11);
        app.execute(
            workpack_id,
            EventBody::DocumentAdded(DocumentAdded {
                doc_id,
                file_name: text("ITT Volume 1.pdf"),
                sha256: pages.sha256.clone(),
                pages: Some(1),
                kind: DocKind::Main,
                readability: ReadabilityReport::default(),
            }),
        )
        .unwrap();
        app.extract_requirements(workpack_id, doc_id, &pages).unwrap();
        (root, app, doc_id.to_string())
    }

    #[test]
    fn fr_74_a_reply_that_outlives_the_lock_does_not_reach_the_window() {
        let (_root, app, _) = enrolled_authority_with_a_tender_page();
        app.configure_app_lock("correct horse battery", 15).unwrap();
        let tauri_app = tauri::test::mock_builder().manage(Core(app)).build(tauri::generate_context!()).unwrap();
        let core = || tauri_app.state::<Core>();
        let ask = |lock_meanwhile: bool| {
            let slow = move |app: &App| {
                if lock_meanwhile {
                    app.lock_app_now()?;
                }
                Ok("tender text")
            };
            [
                tauri::async_runtime::block_on(on_core(core(), slow)).map(|WireReply(reply)| reply),
                tauri::async_runtime::block_on(on_core_passive(core(), slow)).map(|WireReply(reply)| reply),
            ]
        };
        assert!(ask(false).iter().all(|reply| reply.as_ref().is_ok_and(|text| text == "tender text")));
        assert!(ask(true).iter().all(|reply| reply.as_ref().is_err_and(|refusal| refusal.code == ErrorCode::Denied)));
    }

    #[test]
    fn asi09_the_shell_opens_a_cited_source_page_in_one_click() {
        let (_root, app, doc_id) = enrolled_authority_with_a_tender_page();
        let expected = app.source_page(doc_id.parse().unwrap(), kotev_domain::tender::PageNo::new(1).unwrap()).unwrap();
        let tauri_app = tauri::test::mock_builder()
            .manage(Core(app))
            .invoke_handler(tauri::generate_handler![open_source, render_source_crop])
            .build(tauri::generate_context!())
            .unwrap();
        let webview =
            tauri::WebviewWindowBuilder::new(&tauri_app, "main", tauri::WebviewUrl::default()).build().unwrap();

        let page = invoke(&webview, "open_source", serde_json::json!({ "docId": doc_id, "page": 1 })).unwrap();
        assert_eq!(page, serde_json::to_value(&expected).unwrap());
        assert_eq!(page["file_name"], "ITT Volume 1.pdf");
        assert_eq!(page["page"], 1);
        assert!(page["clauses"][0]["quote"].as_str().unwrap().contains("ISO 45001"), "{page}");
        assert!(page.get("path").is_none(), "{page}");

        let bad_bbox = invoke(
            &webview,
            "render_source_crop",
            serde_json::json!({ "docId": doc_id, "page": 1, "bbox": [500, 100, 500, 200], "maxWidth": 640 }),
        )
        .unwrap_err();
        assert_eq!(bad_bbox["code"], "invalid");

        let refused = invoke(&webview, "open_source", serde_json::json!({ "docId": doc_id, "page": 0 })).unwrap_err();
        assert_eq!(refused["code"], "invalid");
        let missing = invoke(
            &webview,
            "open_source",
            serde_json::json!({ "docId": "01a0c450-6c0b-700b-8000-000000000099", "page": 1 }),
        )
        .unwrap_err();
        assert_eq!(missing["code"], "not_found");
    }

    #[test]
    fn fr_01_the_window_reads_each_chosen_file_once_by_its_number_and_never_learns_a_path() {
        let (root, app, main_doc) = enrolled_authority_with_a_tender_page();
        let tender_id = app.list_workpacks_view().unwrap().workpacks[0].tender_id.to_string();
        let paths = ["Addendum 1.md", "Addendum 2.md"].map(|name| root.path().join(name));
        for (n, path) in (1..).zip(&paths) {
            std::fs::write(path, format!("6.{n}1 The bidder shall keep safety record {n}.\n")).unwrap();
        }
        let chosen = ChosenTenderFiles::default();
        let files = chosen.keep(paths.to_vec());
        let shown = serde_json::to_value(&files).unwrap();
        assert_eq!(
            shown,
            serde_json::json!([
                { "file_no": 1, "file_name": "Addendum 1.md" },
                { "file_no": 2, "file_name": "Addendum 2.md" },
            ])
        );
        assert_eq!(chosen.keep(Vec::new()), [], "a cancelled dialog");

        let tauri_app = tauri::test::mock_builder()
            .manage(Core(app.clone()))
            .manage(chosen)
            .invoke_handler(tauri::generate_handler![ingest_tender_file])
            .build(tauri::generate_context!())
            .unwrap();
        let webview =
            tauri::WebviewWindowBuilder::new(&tauri_app, "main", tauri::WebviewUrl::default()).build().unwrap();
        let read = |file_no: u32| {
            let args = serde_json::json!({ "tenderId": tender_id, "fileNo": file_no, "amends": main_doc });
            invoke(&webview, "ingest_tender_file", args)
        };
        for file in &files {
            let reply = read(file.file_no).unwrap();
            assert_eq!(
                (&reply["file_name"], &reply["requirements_added"]),
                (&file.file_name.clone().into(), &1.into())
            );
            assert!(!reply.to_string().contains(root.path().to_str().unwrap()), "{reply}");
        }
        assert_eq!(read(1).unwrap_err()["code"], "not_found", "read once");
        assert_eq!(read(99).unwrap_err()["code"], "not_found", "never chosen");

        let left = |paths: &[PathBuf]| webview.state::<ChosenTenderFiles>().keep(paths.to_vec());
        assert_eq!(left(&paths).iter().map(|file| file.file_no).collect::<Vec<_>>(), [3, 4]);
        assert_eq!(left(&paths).iter().map(|file| file.file_no).collect::<Vec<_>>(), [5, 6]);
        assert_eq!(read(3).unwrap_err()["code"], "not_found", "a new choice replaces the one before");

        app.configure_app_lock("kotev-pilot-2026", 15).unwrap();
        app.lock_app_now().unwrap();
        assert_eq!(read(5).unwrap_err()["code"], "denied");
        assert!(app.unlock_app("kotev-pilot-2026").unwrap());
        assert_eq!(read(6).unwrap_err()["code"], "not_found", "the lock ended the choice");
        app.lock_app_now().unwrap();
        let chosen = ChosenTenderFiles::default();
        let refused = chosen.keep_unlocked(&app, paths.to_vec()).unwrap_err();
        assert_eq!(refused.code, ErrorCode::Denied, "the app locked while the dialog was open");
        assert_eq!(chosen.take(1), None, "and it keeps no path");
    }

    #[test]
    fn b8_the_shell_updater_refuses_a_tampered_or_unsigned_update() {
        use base64::Engine as _;
        use base64::engine::general_purpose::STANDARD as BASE64;
        use tauri_plugin_updater::UpdaterExt as _;

        // Throwaway minisign vectors from tauri-plugin-updater 2.14.1: the payload `test`,
        // signed for announced version 2.0.0.
        const PUBLIC_KEY: &str = "untrusted comment: minisign public key: A49EF4746FA6E6D7\nRWTX5qZvdPSepDGWg2bz8n6ArQnBMwgQK1geVosorcbLzcunD+KJ+cYe";
        const SIGNATURE: &str = "untrusted comment: signature from tauri secret key\nRUTX5qZvdPSepPF2zsjvP/L/TQtBLRnWRvaq+4omK1UEugtQp/USrGiI1v762sDy3id3aor7bRC9ETyeot6lMHHrWoZ5hjUM1Qc=\ntrusted comment: timestamp:1791649051\tfile:payload\tversion:2.0.0\nDDq2CLOEl5cQmC2eJRHlnZPVViOZsu1CjpPKQoei4A/XBfkDqGO0B+QMrcrHgEQ5qV3mne75tdFWhJpqUXh9AA==";

        let encode = |value: &str| BASE64.encode(value);
        let tauri_app = tauri::test::mock_builder()
            .plugin(tauri_plugin_updater::Builder::new().pubkey(encode(PUBLIC_KEY)).target("test-target").build())
            .build(tauri::generate_context!())
            .unwrap();
        let updater = tauri_app.updater_builder().target("test-target").build().unwrap();
        let signed = serde_json::json!({
            "version": "2.0.0",
            "url": "https://example.invalid/package",
            "signature": encode(SIGNATURE)
        });
        let update = updater.restore_update(signed.clone()).unwrap().unwrap();
        update.verify(b"test").unwrap();
        assert!(update.verify(b"tampered").is_err());

        let mut unsigned = signed;
        unsigned["signature"] = serde_json::json!(encode("not a minisign signature"));
        let refused = match updater.restore_update(unsigned) {
            Err(_) => true,
            Ok(None) => false,
            Ok(Some(update)) => update.verify(b"test").is_err(),
        };
        assert!(refused, "an unsigned update must be refused");
    }

    #[test]
    fn adr_0047_the_shell_starts_window_tick_and_stops_it_on_exit() {
        let (_root, app, _doc_id) = enrolled_authority_with_a_tender_page();
        let tauri_app = tauri::test::mock_builder()
            .manage(Core(app.clone()))
            .manage(Sidecars::default())
            .build(tauri::generate_context!())
            .unwrap();
        tauri_app.manage(Mutex::new(start_background(&app, std::time::Duration::from_millis(20)).unwrap()));
        // Far longer than a pass takes: a busy PC is slow, and the loop ends with the first pass.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while std::time::Instant::now() < deadline {
            if app.sync_status().unwrap().last_pass.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(app.sync_status().unwrap().last_pass.is_some(), "WindowTick must run a pass on the shell core");
        for _ in 0..2 {
            handle_run_event(tauri_app.handle(), &RunEvent::Exit);
            let background = tauri_app.state::<Mutex<ShellBackground>>();
            let background = background.lock().unwrap();
            assert!(background.window_tick.is_none());
            assert!(background.heritage_watch.is_none());
        }
    }
}
