//! Work Pack lifecycle, on-demand sync, and encrypted section draft upload/download views.
//!
//! Exposes the core cryptographic Work Pack functions (`workpacks`, `sync`, `publish_version`,
//! `section_draft`, `create_tender_for_org`, `join_work_pack`) over strict C-11 / C-19 / FR-86
//! command views without ever passing a local file path or unverified URL to the UI.

use std::collections::{BTreeMap, BTreeSet};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use kotev_app::ports::{LocalPolicy as _, PortErrorKind, WorkPackStore as _};
use kotev_crypto::directory::DeviceStatus;
use kotev_domain::event::SectionSeed;
use kotev_domain::ids::{KeyId, SectionId, VersionId, WorkpackId};
use kotev_domain::org::{Department, Role};
use kotev_domain::state::TenderState;
use kotev_domain::tender::{NonEmptyText, SectionStatus, Sha256Hex, TenderStatus};
use kotev_domain::time::UtcMillis;
use serde::Serialize;
use sha2::{Digest as _, Sha256};

use crate::app::App;
use crate::error::{CommandError, ErrorCode};
use crate::views::{PassView, SectionWorkspaceView, SyncStatusView};

/// Maximum decrypted section draft size accepted over Tauri IPC (4 MiB).
pub const MAX_SECTION_DRAFT_BYTES: usize = 4 * 1024 * 1024;
/// Upper bound on base64 input string length before decoding (4 MiB -> 5,592,408 chars + margin).
const MAX_SECTION_DRAFT_BASE64_LEN: usize = 5_600_000;

const NOT_FOUND: CommandError = CommandError::new(ErrorCode::NotFound);
const NOT_ALLOWED: CommandError = CommandError::new(ErrorCode::NotAllowed);
const INVALID: CommandError = CommandError::new(ErrorCode::Invalid);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WorkpackSummaryView {
    pub tender_id: WorkpackId,
    pub title: NonEmptyText,
    pub buyer: Option<String>,
    pub reference_no: Option<String>,
    pub jurisdiction: Option<String>,
    pub status: TenderStatus,
    pub critical: bool,
    pub key_epoch: u32,
    pub published_sections: u32,
    pub total_sections: u32,
    pub published_versions: u32,
    pub created_at: UtcMillis,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WorkpacksOverviewView {
    pub transport_mode: &'static str,
    pub current_tender_id: Option<WorkpackId>,
    pub workpacks: Vec<WorkpackSummaryView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WorkpackSyncResultView {
    pub sync: SyncStatusView,
    pub pushed_objects: u32,
    pub pulled_events: u32,
    pub pulled_sections: u32,
    pub failed_workpacks: u32,
    pub offline: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SectionDraftView {
    pub tender_id: WorkpackId,
    pub section_id: SectionId,
    pub department: Department,
    pub version_id: VersionId,
    pub seq: u32,
    pub created_at: UtcMillis,
    pub sha256: Sha256Hex,
    pub size_bytes: u32,
    pub content_base64: String,
}

fn summarize_state(state: &TenderState) -> Option<WorkpackSummaryView> {
    let tender = state.tender.as_ref().filter(|t| t.status != TenderStatus::Shredded)?;
    let published_sections = u32::try_from(
        state
            .sections
            .values()
            .filter(|s| {
                matches!(s.status, SectionStatus::Published | SectionStatus::WithAuthority | SectionStatus::Reviewed)
            })
            .count(),
    )
    .unwrap_or(u32::MAX);
    let total_sections = u32::try_from(state.sections.len()).unwrap_or(u32::MAX);
    let published_versions =
        u32::try_from(state.sections.values().map(|s| s.versions.len()).sum::<usize>()).unwrap_or(u32::MAX);
    Some(WorkpackSummaryView {
        tender_id: tender.tender_id,
        title: tender.title.clone(),
        buyer: tender.buyer.clone(),
        reference_no: tender.reference_no.clone(),
        jurisdiction: tender.jurisdiction.clone(),
        status: tender.status,
        critical: tender.critical,
        key_epoch: tender.key_epoch,
        published_sections,
        total_sections,
        published_versions,
        created_at: tender.created_at,
    })
}

fn opt_trimmed(value: Option<&str>) -> Option<String> {
    value.map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

impl App {
    /// Lists every live Work Pack held on this PC, ordered newest first, plus the transport mode.
    pub fn list_workpacks_view(&self) -> Result<WorkpacksOverviewView, CommandError> {
        let _ = self.actor()?;
        let mut workpacks = Vec::new();
        for workpack_id in self.workpacks()? {
            if self.store.shredded(workpack_id)?.is_some() {
                continue;
            }
            let state = self.service.view(workpack_id)?.state;
            if let Some(summary) = summarize_state(&state) {
                workpacks.push(summary);
            }
        }
        workpacks.sort_by(|a, b| b.created_at.cmp(&a.created_at).then_with(|| a.tender_id.cmp(&b.tender_id)));
        let current_tender_id = workpacks.first().map(|w| w.tender_id);
        let transport_mode = if self.place.is_hosted() { "hosted_api" } else { "shared_folder" };
        Ok(WorkpacksOverviewView { transport_mode, current_tender_id, workpacks })
    }

    /// Runs an on-demand Work Pack push/pull round, updates the sync integrity snapshot, and
    /// returns object counts alongside the refreshed `SyncStatusView`.
    pub fn sync_workpack_view(&self) -> Result<WorkpackSyncResultView, CommandError> {
        let _ = self.actor()?;
        let at = self.clock.now();
        let synced = self.sync().map_err(CommandError::from);
        let pass = PassView::of(at, &synced, &Ok::<(), CommandError>(()));
        let (pushed_objects, pulled_events, pulled_sections, failed_workpacks, offline, clock_offset) = match &synced {
            Ok(report) => {
                let pushed = u32::try_from(report.pushed.uploaded.len()).unwrap_or(u32::MAX);
                let events =
                    u32::try_from(report.pulled.values().map(|p| p.stored.len()).sum::<usize>()).unwrap_or(u32::MAX);
                let sections = u32::try_from(report.pulled.values().map(|p| p.section_files.len()).sum::<usize>())
                    .unwrap_or(u32::MAX);
                let failed = u32::try_from(report.failed.len()).unwrap_or(u32::MAX);
                let is_offline =
                    report.offline || report.pushed.stopped.is_some_and(|e| e.kind == PortErrorKind::Unavailable);
                (pushed, events, sections, failed, is_offline, report.clock_offset_ms)
            }
            Err(err) => {
                let is_offline = err.code == ErrorCode::Unavailable;
                *self.lock_last_sync_offline() = is_offline;
                *self.lock_last_pass() = Some(pass.clone());
                return Err(*err);
            }
        };
        *self.lock_last_clock_offset() = clock_offset;
        *self.lock_last_sync_offline() = offline;
        *self.lock_last_pass() = Some(pass.clone());
        Ok(WorkpackSyncResultView {
            sync: self.sync_status()?,
            pushed_objects,
            pulled_events,
            pulled_sections,
            failed_workpacks,
            offline,
        })
    }

    /// Seals and publishes a new numbered section draft version into the Work Pack for the
    /// department owned by the signed-in key (C-11, FR-86, KIQ2 AEAD).
    pub fn publish_section_version_view(
        &self,
        tender_id: WorkpackId,
        content_base64: &str,
    ) -> Result<SectionWorkspaceView, CommandError> {
        let trimmed = content_base64.trim();
        if trimmed.is_empty() || trimmed.len() > MAX_SECTION_DRAFT_BASE64_LEN {
            return Err(INVALID);
        }
        let bytes = BASE64.decode(trimmed).map_err(|_| INVALID)?;
        if bytes.is_empty() || bytes.len() > MAX_SECTION_DRAFT_BYTES {
            return Err(INVALID);
        }
        let key_id = self.actor()?.key_id;
        let (_, state) = self.tender(tender_id)?;
        let section = state.sections.values().find(|s| s.owner_key_id == key_id).ok_or(NOT_FOUND)?;
        if !self.store.section_publishable(section.section_id)? {
            return Err(NOT_ALLOWED);
        }
        let _ = self.publish_version(tender_id, section.section_id, &bytes)?;
        self.my_section(tender_id)
    }

    /// Reads the decrypted bytes of a published section draft version from the encrypted local
    /// store. Enforces C-11: Authority and Bid Manager may download any published department draft;
    /// a Department Lead may only download versions belonging to their own section.
    pub fn download_section_version_view(
        &self,
        tender_id: WorkpackId,
        version_id: VersionId,
    ) -> Result<SectionDraftView, CommandError> {
        let actor = self.actor()?;
        let (_, state) = self.tender(tender_id)?;
        let (section, version) = state
            .sections
            .values()
            .find_map(|s| s.versions.iter().find(|v| v.version_id == version_id).map(|v| (s, v)))
            .ok_or(NOT_FOUND)?;
        if !actor.runs_the_bid() && section.owner_key_id != actor.key_id {
            return Err(NOT_ALLOWED);
        }
        let bytes = self.section_draft(tender_id, version_id)?.ok_or(NOT_FOUND)?;
        let size_bytes = u32::try_from(bytes.len()).map_err(|_| INVALID)?;
        let digest = Sha256::digest(&bytes);
        let sha256 = Sha256Hex::parse(&hex::encode(digest)).map_err(|_| INVALID)?;
        Ok(SectionDraftView {
            tender_id,
            section_id: section.section_id,
            department: section.department,
            version_id,
            seq: version.seq,
            created_at: version.created_at,
            sha256,
            size_bytes,
            content_base64: BASE64.encode(&bytes),
        })
    }

    /// Opens a new tender Work Pack for the pinned organisation (Authority or Bid Manager only).
    /// Preserves existing department-to-key assignments from the newest live tender when available
    /// and assigns remaining departments to active department-lead keys from the directory.
    pub fn create_workpack_view(
        &self,
        title: &str,
        buyer: Option<&str>,
        reference_no: Option<&str>,
        jurisdiction: Option<&str>,
    ) -> Result<WorkpackSummaryView, CommandError> {
        let actor = self.actor()?;
        if !actor.runs_the_bid() {
            return Err(NOT_ALLOWED);
        }
        let title = NonEmptyText::new(title.trim()).map_err(|_| INVALID)?;
        let sections = self.default_section_seeds(actor.key_id)?;
        let workpack_id = self.create_tender_for_org(
            title,
            opt_trimmed(buyer),
            opt_trimmed(reference_no),
            opt_trimmed(jurisdiction),
            sections,
        )?;
        let state = self.service.view(workpack_id)?.state;
        summarize_state(&state).ok_or(NOT_FOUND)
    }

    /// Joins an existing Work Pack by its 64-hex ID, pulls its keys and events from the configured
    /// transport, remembers it locally, and returns its summary.
    pub fn join_workpack_view(&self, tender_id: WorkpackId) -> Result<WorkpackSummaryView, CommandError> {
        if self.store.shredded(tender_id)?.is_some() {
            return Err(CommandError::new(ErrorCode::Shredded));
        }
        let _ = self.join_work_pack(tender_id)?;
        let state = self.service.view(tender_id)?.state;
        summarize_state(&state).ok_or(NOT_FOUND)
    }

    fn default_section_seeds(&self, fallback_key: KeyId) -> Result<Vec<SectionSeed>, CommandError> {
        let directory = self.org.current()?;
        let mut active_leads: Vec<KeyId> = Vec::new();
        let mut active_keys: BTreeSet<KeyId> = BTreeSet::new();
        for entry in directory.entries() {
            if entry.status != DeviceStatus::Active {
                continue;
            }
            active_keys.insert(entry.key_id);
            if entry.role == Role::DepartmentLead && !active_leads.contains(&entry.key_id) {
                active_leads.push(entry.key_id);
            }
        }
        let mut prior_owners: BTreeMap<Department, KeyId> = BTreeMap::new();
        let mut newest_at: Option<UtcMillis> = None;
        for workpack_id in self.workpacks()? {
            if self.store.shredded(workpack_id)?.is_some() {
                continue;
            }
            let state = self.service.view(workpack_id)?.state;
            let Some(tender) = state.tender.as_ref().filter(|t| t.status != TenderStatus::Shredded) else {
                continue;
            };
            if newest_at.is_none_or(|prev| tender.created_at > prev) {
                newest_at = Some(tender.created_at);
                prior_owners.clear();
                for sec in state.sections.values() {
                    if active_keys.contains(&sec.owner_key_id) {
                        prior_owners.insert(sec.department, sec.owner_key_id);
                    }
                }
            }
        }
        let mut unused_leads = active_leads.into_iter().filter(|k| !prior_owners.values().any(|used| used == k));
        let mut seeds = Vec::with_capacity(Department::ALL.len());
        for department in Department::ALL {
            let owner_key_id =
                prior_owners.get(&department).copied().or_else(|| unused_leads.next()).unwrap_or(fallback_key);
            seeds.push(SectionSeed { section_id: self.ids.next().into(), department, owner_key_id });
        }
        Ok(seeds)
    }
}
