//! Closable requirement gaps: FR-17, FR-51, FR-87, FR-91 and FR-96.
//!
//! Each reply carries display strings only. Paths stay in Rust (C-19). Drafts quote the
//! organisation's own record and invent no sentence that record does not hold.

use std::fs;
use std::path::Path;

use kotev_app::ports::LocalPolicy as _;
use kotev_domain::ids::WorkpackId;
use kotev_domain::org::Department;
use kotev_domain::time::UtcMillis;
use kotev_store::{ProvenSetHandover, ProvenSetItem, TenderOutcome};
use serde::Serialize;

use crate::app::App;
use crate::error::{CommandError, ErrorCode};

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
    pub unread: Vec<Department>,
}

/// Hits from a local mailbox. No path is returned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MailHit {
    pub subject: Option<String>,
    pub excerpt: String,
}

/// The Proven Set this key holder will hand over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProvenSetView {
    pub items: Vec<ProvenSetItemView>,
}

/// One Proven Set row. The file name has no folder prefix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProvenSetItemView {
    pub file_name: String,
    pub note: String,
}

impl From<ProvenSetItem> for ProvenSetItemView {
    fn from(item: ProvenSetItem) -> Self {
        Self { file_name: item.file_name, note: item.note }
    }
}

/// One Proven Set in the team's archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HandedOverView {
    /// Who handed it over, when the Authority has named them.
    pub person: Option<String>,
    pub handed_at: UtcMillis,
    pub items: Vec<ProvenSetItemView>,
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
        self.publish_status_switch(visible)?;
        Ok(AuthorityStatusView { visible })
    }

    /// FR-87: the current switch, as the Authority's PC last signed it.
    pub fn with_authority_visible_view(&self) -> Result<AuthorityStatusView, CommandError> {
        Ok(AuthorityStatusView { visible: self.status_visible()? })
    }

    /// FR-91: draft an executive summary and win themes from this PC's own record.
    pub fn draft_win_themes_view(&self, tender_id: WorkpackId) -> Result<WinDraftView, CommandError> {
        if !self.actor()?.runs_the_bid() {
            return Err(NOT_ALLOWED);
        }
        let (_, state) = self.tender(tender_id)?;
        let drafts = self.draft_texts(tender_id, &state)?;
        let mut sources = drafts.texts;
        // What we wrote about a lost bid is no theme for a win.
        for entry in self.store.success_logs()?.into_iter().filter(|e| e.outcome == TenderOutcome::Won) {
            if !entry.debrief.trim().is_empty() {
                sources.push(entry.debrief);
            }
            sources.push(entry.title);
        }
        Ok(win_draft(&sources, drafts.unread))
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
        let items =
            self.store.proven_set_items(self.actor()?.key_id)?.into_iter().map(ProvenSetItemView::from).collect();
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
        self.publish_handover(&handover)?;
        Ok(ProvenSetView { items: items.into_iter().map(ProvenSetItemView::from).collect() })
    }

    /// FR-96: every Proven Set that someone handed over to the team, newest first.
    pub fn proven_set_archive_view(&self) -> Result<Vec<HandedOverView>, CommandError> {
        // Without the shared folder the archive still shows what this PC already took in.
        let _ = self.collect_handovers();
        let handovers = self.store.proven_set_handovers()?.into_iter().rev();
        let view = |handover: ProvenSetHandover| HandedOverView {
            person: self.named_person(handover.from_key_id),
            handed_at: handover.handed_at,
            items: handover.items.into_iter().map(ProvenSetItemView::from).collect(),
        };
        Ok(handovers.map(view).collect())
    }
}

fn win_draft(sources: &[String], unread: Vec<Department>) -> WinDraftView {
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
    WinDraftView { summary, themes, sources: sources.to_vec(), unread }
}

fn search_mbox(bytes: &[u8], query: &str) -> Vec<MailHit> {
    let text = String::from_utf8_lossy(bytes);
    let query = query.to_ascii_lowercase();
    let mut hits = Vec::new();
    for message in text.split("\nFrom ") {
        let subject = header(message, "Subject:").filter(|s| !s.is_empty());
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

#[cfg(test)]
mod tests {
    use super::search_mbox;

    #[test]
    fn fr_17_search_mbox_returns_none_when_subject_is_missing_or_blank() {
        let mbox = b"From a@example.test\nBody mentions pipeline.\nFrom b@example.test\nSubject:   \nAnother pipeline note.\nFrom c@example.test\nSubject: Bid clarification\nPipeline annex.\n";
        let hits = search_mbox(mbox, "pipeline");
        assert_eq!(hits.len(), 3);
        assert_eq!(hits[0].subject, None);
        assert_eq!(hits[1].subject, None);
        assert_eq!(hits[2].subject.as_deref(), Some("Bid clarification"));
    }
}
