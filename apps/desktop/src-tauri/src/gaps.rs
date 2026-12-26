//! Closable requirement gaps: FR-17, FR-51, FR-87, FR-91, FR-93, FR-94 and FR-96.
//!
//! Each reply carries display strings only. Paths stay in Rust (C-19). Drafts quote the
//! organisation's own record and invent no sentence that record does not hold.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use hex;
use kotev_app::ports::LocalPolicy as _;
use kotev_crypto::VerifyingKey;
use kotev_domain::ids::WorkpackId;
use kotev_store::{LibrarySourceRow, ProvenSetHandover, ProvenSetItem};
use serde::Serialize;
use sha2::Digest as _;

use crate::app::App;
use crate::error::{CommandError, ErrorCode};
use crate::library::{LibraryError, install_signed_bundle};

const NOT_ALLOWED: CommandError = CommandError::new(ErrorCode::NotAllowed);
const INVALID: CommandError = CommandError::new(ErrorCode::Invalid);
const NOT_FOUND: CommandError = CommandError::new(ErrorCode::NotFound);

/// Whether team keys currently see the With authority status line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct AuthorityStatusView {
    pub visible: bool,
}

/// A draft built only from this organisation's record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WinDraftView {
    pub summary: String,
    pub themes: Vec<String>,
    pub sources: Vec<String>,
}

/// One layout finding against the tender or the installed library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LayoutFinding {
    pub rule: String,
    pub detail: String,
}

/// The layout check of the latest release, or of the published drafts when none exists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LayoutCheckView {
    pub findings: Vec<LayoutFinding>,
}

/// What an installed library bundle recorded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LibraryInstallView {
    pub version: u32,
    pub sources: Vec<LibrarySourceView>,
}

/// One installed source, with the licence the bundle recorded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LibrarySourceView {
    pub name: String,
    pub licence: String,
    pub redistribution: String,
}

/// Hits from a local mailbox. No path is returned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MailHit {
    pub subject: String,
    pub excerpt: String,
}

/// Recurring phrases after enough closed tenders.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LearningView {
    pub ready: bool,
    pub win_phrases: Vec<String>,
    pub loss_phrases: Vec<String>,
}

/// The Proven Set this key holder will hand over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct ProvenSetView {
    pub items: Vec<ProvenSetItemView>,
}

/// One Proven Set row. The file name has no folder prefix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct ProvenSetItemView {
    pub file_name: String,
    pub note: String,
}

impl App {
    /// FR-87: the Authority switches the With authority status line on or off.
    pub fn set_with_authority_visible_view(&self, visible: bool) -> Result<AuthorityStatusView, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let mut policy = self.store.org_policy()?;
        policy.with_authority_status_visible = visible;
        self.store.set_org_policy(&policy)?;
        write_status_flag(&self.workpack_dir(), visible)?;
        Ok(AuthorityStatusView { visible })
    }

    /// FR-87: the current switch. A flag in the shared folder wins, so team PCs see the Authority's choice.
    pub fn with_authority_visible_view(&self) -> Result<AuthorityStatusView, CommandError> {
        Ok(AuthorityStatusView { visible: status_visible(self)? })
    }

    /// FR-91: draft an executive summary and win themes from this PC's own record.
    pub fn draft_win_themes_view(&self, tender_id: WorkpackId) -> Result<WinDraftView, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let (_, state) = self.tender(tender_id)?;
        let mut sources = Vec::new();
        for section in state.sections.values() {
            let Some(version) = section.versions.last() else { continue };
            let Some(bytes) = self.section_draft(tender_id, version.version_id)? else { continue };
            let text = String::from_utf8_lossy(&bytes).trim().to_owned();
            if !text.is_empty() {
                sources.push(text);
            }
        }
        for entry in self.store.success_logs()? {
            if !entry.debrief.trim().is_empty() {
                sources.push(entry.debrief);
            }
            sources.push(entry.title);
        }
        Ok(win_draft(&sources))
    }

    /// FR-93: check the release against the tender's format instructions, then the library.
    pub fn layout_check_view(&self, tender_id: WorkpackId) -> Result<LayoutCheckView, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let (_, state) = self.tender(tender_id)?;
        let mut instructions = self.store.tender_pages(tender_id)?.join("\n");
        if instructions.trim().is_empty() {
            instructions = state.requirements.values().map(|r| r.quote.as_str()).collect::<Vec<_>>().join("\n");
        }
        let release = latest_release_text(self, tender_id, &state)?;
        let names: Vec<String> = state.documents.values().map(|d| d.file_name.as_str().to_owned()).collect();
        let mut findings = tender_layout_findings(&instructions, &release, &names);
        findings.extend(library_layout_findings(&self.store.library_sources()?, &release));
        Ok(LayoutCheckView { findings })
    }

    /// FR-94: install a whole signed library bundle. The bytes never leave this PC.
    pub fn install_library_bundle_view(
        &self,
        bytes: &[u8],
        trusted: &VerifyingKey,
    ) -> Result<LibraryInstallView, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let installed = install_signed_bundle(bytes, trusted).map_err(library_error)?;
        let rows: Vec<LibrarySourceRow> = installed
            .sources
            .iter()
            .map(|source| LibrarySourceRow {
                name: source.name.clone(),
                licence: source.licence.clone(),
                redistribution: source.redistribution.clone(),
                sha256: source.sha256.clone(),
                text: source.text.clone(),
                version: installed.version,
            })
            .collect();
        self.store.save_library_sources(&rows)?;
        Ok(LibraryInstallView {
            version: installed.version,
            sources: rows
                .into_iter()
                .map(|row| LibrarySourceView {
                    name: row.name,
                    licence: row.licence,
                    redistribution: row.redistribution,
                })
                .collect(),
        })
    }

    /// FR-94: the library installed on this PC.
    pub fn installed_library_view(&self) -> Result<LibraryInstallView, CommandError> {
        let sources = self.store.library_sources()?;
        let version = sources.first().map_or(0, |row| row.version);
        Ok(LibraryInstallView {
            version,
            sources: sources
                .into_iter()
                .map(|row| LibrarySourceView {
                    name: row.name,
                    licence: row.licence,
                    redistribution: row.redistribution,
                })
                .collect(),
        })
    }

    /// FR-94: install a bundle from a file this PC already holds. The path stays in Rust.
    pub fn install_library_file_view(
        &self,
        path: &Path,
        trusted: &VerifyingKey,
    ) -> Result<LibraryInstallView, CommandError> {
        let bytes = fs::read(path).map_err(|_| CommandError::new(ErrorCode::Unavailable))?;
        self.install_library_bundle_view(&bytes, trusted)
    }

    /// FR-94: install a picked bundle under the vendor key named by the environment.
    pub fn install_library_picked_view(&self, path: &Path) -> Result<LibraryInstallView, CommandError> {
        self.install_library_file_view(path, &vendor_library_key()?)
    }

    /// FR-17: search a local mailbox file. The path stays in Rust.
    pub fn search_mail_archive_view(&self, path: &Path, query: &str) -> Result<Vec<MailHit>, CommandError> {
        let query = query.trim();
        if query.is_empty() {
            return Err(INVALID);
        }
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if ext.eq_ignore_ascii_case("mbox") || ext.eq_ignore_ascii_case("mbx") {
            let bytes = fs::read(path).map_err(|_| CommandError::new(ErrorCode::Unavailable))?;
            Ok(search_mbox(&bytes, query))
        } else if ext.eq_ignore_ascii_case("pst") {
            let hits = crate::pst::search(path, query).map_err(|()| CommandError::new(ErrorCode::Unavailable))?;
            Ok(hits
                .into_iter()
                .map(|hit| MailHit { excerpt: excerpt(&hit.text, query), subject: hit.subject })
                .collect())
        } else {
            Err(INVALID)
        }
    }

    /// FR-50, FR-51: archive a closed tender that is no longer on this PC.
    pub fn archive_closed_tender_view(&self, title: &str, outcome: &str, debrief: &str) -> Result<(), CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let outcome = kotev_store::TenderOutcome::parse(outcome).map_err(|_| INVALID)?;
        let digest = sha2::Sha256::digest(self.ids.next().to_string().as_bytes());
        let mut bytes = [0u8; 32];
        bytes.copy_from_slice(&digest);
        self.store.record_success_log(&kotev_store::SuccessLogEntry {
            tender_id: WorkpackId::from_bytes(bytes),
            title: title.to_owned(),
            outcome,
            score_bps: None,
            debrief: debrief.to_owned(),
            pack_loaded_at: None,
            first_draft_at: None,
            go_reached_at: None,
            approved_at: None,
            submitted_at: None,
            baseline_hours: 0,
            actual_hours: 0,
            recorded_at: self.clock.now(),
            buyer: None,
            jurisdiction: None,
            contract_value_band: None,
            currency: None,
            loss_reason_code: None,
            addendum_count: 0,
            deadline_revision_count: 0,
            override_count: 0,
            gate_blocks_at_submit: 0,
            dept_scores_json: None,
        })?;
        Ok(())
    }

    /// FR-51: recurring win and loss phrases after about ten closed tenders.
    pub fn learning_view(&self) -> Result<LearningView, CommandError> {
        let logs = self.store.success_logs()?;
        if logs.len() < 10 {
            return Ok(LearningView { ready: false, win_phrases: Vec::new(), loss_phrases: Vec::new() });
        }
        let won = logs.iter().filter(|e| e.outcome == kotev_store::TenderOutcome::Won).map(|e| e.debrief.as_str());
        let lost = logs.iter().filter(|e| e.outcome == kotev_store::TenderOutcome::Lost).map(|e| e.debrief.as_str());
        Ok(LearningView { ready: true, win_phrases: recurring(won), loss_phrases: recurring(lost) })
    }

    /// FR-96: record one Proven Set item for the signed-in key.
    pub fn save_proven_set_item_view(&self, file_name: &str, note: &str) -> Result<ProvenSetView, CommandError> {
        let key_id = self.actor()?.key_id;
        let file_name = file_name.trim();
        if file_name.is_empty() || file_name.contains('/') || file_name.contains('\\') {
            return Err(INVALID);
        }
        self.store
            .save_proven_set_item(key_id, &ProvenSetItem { file_name: file_name.to_owned(), note: note.to_owned() })?;
        self.proven_set_view()
    }

    /// FR-96: the Proven Set this key holder keeps.
    pub fn proven_set_view(&self) -> Result<ProvenSetView, CommandError> {
        let items = self
            .store
            .proven_set_items(self.actor()?.key_id)?
            .into_iter()
            .map(|item| ProvenSetItemView { file_name: item.file_name, note: item.note })
            .collect();
        Ok(ProvenSetView { items })
    }

    /// FR-96: hand the outgoing holder's Proven Set to the organisation archive.
    pub fn hand_over_proven_set_view(&self) -> Result<ProvenSetView, CommandError> {
        let actor = self.actor()?;
        let items = self.store.proven_set_items(actor.key_id)?;
        if items.is_empty() {
            return Err(NOT_FOUND);
        }
        let handover = ProvenSetHandover {
            handover_id: self.ids.next().to_string(),
            from_key_id: actor.key_id,
            items: items.clone(),
            handed_at: self.clock.now(),
        };
        self.store.save_proven_set_handover(&handover)?;
        write_handover_file(&self.workpack_dir(), &handover)?;
        Ok(ProvenSetView {
            items: items
                .into_iter()
                .map(|item| ProvenSetItemView { file_name: item.file_name, note: item.note })
                .collect(),
        })
    }

    /// FR-96: Proven Set handovers the successor can read from the archive.
    pub fn proven_set_archive_view(&self) -> Result<Vec<ProvenSetView>, CommandError> {
        let mut rows: Vec<ProvenSetView> = self
            .store
            .proven_set_handovers()?
            .into_iter()
            .map(|handover| ProvenSetView {
                items: handover
                    .items
                    .into_iter()
                    .map(|item| ProvenSetItemView { file_name: item.file_name, note: item.note })
                    .collect(),
            })
            .collect();
        if let Some(shared) = read_handover_file(&self.workpack_dir()) {
            rows.push(shared);
        }
        Ok(rows)
    }
}

/// The Authority's status switch, in a plain file any PC of the team may read.
pub(crate) const STATUS_FLAG_FILE: &str = "kotev-status.json";

pub(crate) fn status_visible(app: &App) -> Result<bool, CommandError> {
    let path = app.workpack_dir().join(STATUS_FLAG_FILE);
    if let Ok(bytes) = fs::read(&path)
        && let Ok(flag) = serde_json::from_slice::<StatusFlag>(&bytes)
    {
        return Ok(flag.with_authority_status_visible);
    }
    Ok(app.store.org_policy()?.with_authority_status_visible)
}

pub(crate) fn write_status_flag(dir: &Path, visible: bool) -> Result<(), CommandError> {
    let bytes = serde_json::to_vec(&StatusFlag { with_authority_status_visible: visible }).map_err(|_| INVALID)?;
    fs::write(dir.join(STATUS_FLAG_FILE), bytes).map_err(|_| CommandError::new(ErrorCode::Unavailable))
}

#[derive(serde::Serialize, serde::Deserialize)]
struct StatusFlag {
    with_authority_status_visible: bool,
}

fn write_handover_file(dir: &Path, handover: &ProvenSetHandover) -> Result<(), CommandError> {
    let view = ProvenSetView {
        items: handover
            .items
            .iter()
            .map(|item| ProvenSetItemView { file_name: item.file_name.clone(), note: item.note.clone() })
            .collect(),
    };
    let bytes = serde_json::to_vec(&view).map_err(|_| INVALID)?;
    fs::write(dir.join("proven-set-handover.json"), bytes).map_err(|_| CommandError::new(ErrorCode::Unavailable))
}

fn read_handover_file(dir: &Path) -> Option<ProvenSetView> {
    let bytes = fs::read(dir.join("proven-set-handover.json")).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn vendor_library_key() -> Result<VerifyingKey, CommandError> {
    let raw = std::env::var("KOTEV_LICENCE_VENDOR_PUBKEY").map_err(|_| CommandError::new(ErrorCode::Unavailable))?;
    let bytes = hex::decode(raw.trim()).map_err(|_| INVALID)?;
    let arr = <[u8; 32]>::try_from(bytes.as_slice()).map_err(|_| INVALID)?;
    VerifyingKey::from_bytes(&arr).map_err(|_| INVALID)
}

fn library_error(error: LibraryError) -> CommandError {
    match error {
        LibraryError::Malformed | LibraryError::Unlicensed => INVALID,
        LibraryError::Unsigned | LibraryError::Tampered => CommandError::new(ErrorCode::Denied),
    }
}

fn win_draft(sources: &[String]) -> WinDraftView {
    let mut sentences = Vec::new();
    for source in sources {
        for sentence in source.split(['.', '\n']) {
            let sentence = sentence.trim();
            if sentence.len() >= 12 {
                sentences.push(sentence.to_owned());
            }
        }
    }
    sentences.dedup();
    let summary = sentences.iter().take(3).cloned().collect::<Vec<_>>().join(". ");
    let themes = sentences.iter().take(5).cloned().collect();
    WinDraftView { summary, themes, sources: sources.to_vec() }
}

fn latest_release_text(
    app: &App,
    tender_id: WorkpackId,
    state: &kotev_domain::state::TenderState,
) -> Result<String, CommandError> {
    for round in 1..=16 {
        if let Some(file) = app.store.release_file(tender_id, round)? {
            return Ok(String::from_utf8_lossy(&file.content).into_owned());
        }
    }
    let mut text = String::new();
    for section in state.sections.values() {
        let Some(version) = section.versions.last() else { continue };
        if let Some(bytes) = app.section_draft(tender_id, version.version_id)? {
            text.push_str(&String::from_utf8_lossy(&bytes));
            text.push('\n');
        }
    }
    Ok(text)
}

fn tender_layout_findings(instructions: &str, release: &str, names: &[String]) -> Vec<LayoutFinding> {
    let mut findings = Vec::new();
    if let Some(limit) = page_limit(instructions) {
        let pages = release.len().div_ceil(3000).max(1);
        if pages > limit {
            findings.push(LayoutFinding {
                rule: "page_limit".to_owned(),
                detail: format!("the release is about {pages} pages and the tender allows {limit}"),
            });
        }
    }
    if let Some(required) = required_file_name(instructions)
        && !names.iter().any(|name| name == &required)
        && !release.contains(&required)
    {
        findings.push(LayoutFinding {
            rule: "file_naming".to_owned(),
            detail: format!("the tender asks for the file name {required}"),
        });
    }
    for form in required_forms(instructions) {
        if !release.to_ascii_lowercase().contains(&form.to_ascii_lowercase()) {
            findings.push(LayoutFinding { rule: "required_form".to_owned(), detail: form });
        }
    }
    findings
}

fn library_layout_findings(sources: &[LibrarySourceRow], release: &str) -> Vec<LayoutFinding> {
    let mut findings = Vec::new();
    for source in sources {
        if source.text.to_ascii_lowercase().contains("must include") {
            let needle = source.name.to_ascii_lowercase();
            if !release.to_ascii_lowercase().contains(&needle) {
                findings.push(LayoutFinding {
                    rule: "library".to_owned(),
                    detail: format!("{} requires {}", source.name, source.licence),
                });
            }
        }
    }
    findings
}

fn page_limit(text: &str) -> Option<usize> {
    let lower = text.to_ascii_lowercase();
    let marker = ["not exceed ", "maximum of ", "no more than ", "page limit of "];
    for phrase in marker {
        if let Some(at) = lower.find(phrase) {
            let rest = &lower[at + phrase.len()..];
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            if let Ok(n) = digits.parse::<usize>()
                && n > 0
            {
                return Some(n);
            }
        }
    }
    None
}

fn required_file_name(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let at = lower.find("file name shall be ").or_else(|| lower.find("filename shall be "))?;
    let rest = text[at..].split_whitespace().nth(4)?;
    Some(rest.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '.' && c != '-' && c != '_').to_owned())
}

fn required_forms(text: &str) -> Vec<String> {
    let mut forms = Vec::new();
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        if let Some(at) = lower.find("required form:") {
            let form = line[at + "required form:".len()..].trim();
            if !form.is_empty() {
                forms.push(form.to_owned());
            }
        }
    }
    forms
}

fn search_mbox(bytes: &[u8], query: &str) -> Vec<MailHit> {
    let text = String::from_utf8_lossy(bytes);
    let query = query.to_ascii_lowercase();
    let mut hits = Vec::new();
    for message in text.split("\nFrom ") {
        let subject = header(message, "Subject:").unwrap_or_else(|| "(no subject)".to_owned());
        if message.to_ascii_lowercase().contains(&query) {
            hits.push(MailHit { excerpt: excerpt(message, &query), subject });
        }
    }
    hits
}

fn header(message: &str, name: &str) -> Option<String> {
    message.lines().find_map(|line| line.strip_prefix(name).map(|v| v.trim().to_owned()))
}

fn excerpt(text: &str, query: &str) -> String {
    let query = query.to_lowercase();
    let lower = text.to_lowercase();
    let at = lower.find(&query).unwrap_or(0);
    let start_chars = lower.get(..at).map_or(0, |prefix| prefix.chars().count()).saturating_sub(40);
    text.chars().skip(start_chars).take(120).collect()
}

fn recurring<'a>(texts: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for text in texts {
        let mut seen = BTreeSet::new();
        for word in text.split(|c: char| !c.is_ascii_alphanumeric()) {
            let word = word.to_ascii_lowercase();
            if word.len() >= 5 && seen.insert(word.clone()) {
                *counts.entry(word).or_insert(0) += 1;
            }
        }
    }
    let mut ranked: Vec<_> = counts.into_iter().filter(|(_, n)| *n >= 2).collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    ranked.into_iter().take(8).map(|(word, _)| word).collect()
}
