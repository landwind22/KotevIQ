//! Mode B: a draft from a cloud model, for a requirement the PC's own files do not cover.
//!
//! A standard build leaves it out (ADR-0022, decision 6): the cloud client is not compiled in, the
//! status is [`ModeBReadiness::NotInThisBuild`], so the window shows no trace of it, and every other
//! Mode B command is refused. The feature `mode-b` adds the client and the `online` module.

use kotev_app::ports::LocalPolicy as _;
use kotev_domain::ids::{ReqId, SuggestionId, WorkpackId};
use kotev_domain::tender::{NonEmptyText, Sha256Hex};
use kotev_domain::time::UtcMillis;
use serde::{Deserialize, Serialize};

use crate::app::App;
use crate::error::{CommandError, ErrorCode};
use crate::secrets::SecretName;

#[cfg(feature = "mode-b")]
mod online;
#[cfg(feature = "mode-b")]
pub(crate) use online::PendingModeBPreview;
#[cfg(feature = "mode-b")]
pub use online::{contains_never_send, redact_excerpt};

const INVALID: CommandError = CommandError::new(ErrorCode::Invalid);
const REFUSED: CommandError = CommandError::new(ErrorCode::Refused);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnlineDraftReason {
    InsufficientLocal,
    OutdatedLocal,
    FlawedLocal,
}

impl OnlineDraftReason {
    pub fn parse(raw: &str) -> Result<Self, CommandError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "insufficient_local" => Ok(Self::InsufficientLocal),
            "outdated_local" => Ok(Self::OutdatedLocal),
            "flawed_local" => Ok(Self::FlawedLocal),
            _ => Err(INVALID),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ModeBReadiness {
    /// This build has no cloud client. Nothing in it can send an excerpt.
    NotInThisBuild,
    LockedModeA,
    Unconfigured,
    Unverified,
    MissingApiKey,
    Ready,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModeBStatusView {
    pub readiness: ModeBReadiness,
    pub mode_a_lock: bool,
    pub contract_verified: bool,
    pub provider_name: Option<String>,
    pub base_url: Option<String>,
    pub model: Option<String>,
    pub contract_verified_at: Option<UtcMillis>,
    pub has_api_key: bool,
    pub external_send_count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OnlineDraftPreviewView {
    pub tender_id: WorkpackId,
    pub req_id: ReqId,
    pub reason: OnlineDraftReason,
    pub provider_name: Option<String>,
    pub model: Option<String>,
    pub redacted_excerpt: String,
    pub excerpt_hash: Sha256Hex,
    pub redactions: u32,
    pub includes_never_send_item: bool,
    pub blocked_reason: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OnlineDraftResultView {
    pub tender_id: WorkpackId,
    pub req_id: ReqId,
    pub reason: OnlineDraftReason,
    pub provider_name: NonEmptyText,
    pub model: NonEmptyText,
    pub origin_label: NonEmptyText,
    pub draft_text: NonEmptyText,
    pub caveats: Vec<String>,
    pub excerpt_hash: Sha256Hex,
    pub redactions: u32,
    pub suggestion_id: Option<SuggestionId>,
}

#[derive(Debug, Clone, Copy)]
pub struct ConfigureModeBInput<'a> {
    pub mode_a_lock: bool,
    pub provider_name: Option<&'a str>,
    pub base_url: Option<&'a str>,
    pub model: Option<&'a str>,
    pub api_key: Option<&'a str>,
    pub contract_verified: bool,
}

#[derive(Debug, Clone)]
pub struct GenerateOnlineDraftInput<'a> {
    pub tender_id: WorkpackId,
    pub req_id: ReqId,
    pub reason: OnlineDraftReason,
    pub redacted_excerpt: &'a str,
    pub expected_excerpt_hash: Sha256Hex,
    pub redactions: u32,
    pub preview_confirmed: bool,
    pub save_as_suggestion: bool,
}

impl App {
    /// Current Mode B online drafting policy status (FR-71, FR-102). Never exposes the API key.
    pub fn mode_b_status(&self) -> Result<ModeBStatusView, CommandError> {
        let _ = self.actor()?;
        let policy = self.store.org_policy()?;
        let has_api_key = self.secrets.load(SecretName::ModeBApiKey)?.is_some_and(|b| !b.is_empty());
        let external_send_count = self.store.external_send_count()?;
        let (configured, contract_verified, provider_name, base_url, model, contract_verified_at) =
            match policy.mode_b_provider {
                Some(p) => (
                    p.base_url.is_some() && p.model.is_some(),
                    p.verified_endpoint().is_some(),
                    Some(p.name.as_str().to_owned()),
                    p.base_url.map(|u| u.as_str().to_owned()),
                    p.model.map(|m| m.as_str().to_owned()),
                    p.contract_verified_at,
                ),
                None => (false, false, None, None, None, None),
            };
        let readiness = if !cfg!(feature = "mode-b") {
            ModeBReadiness::NotInThisBuild
        } else if policy.mode_a_lock {
            ModeBReadiness::LockedModeA
        } else if !configured {
            ModeBReadiness::Unconfigured
        } else if !contract_verified {
            ModeBReadiness::Unverified
        } else if !has_api_key {
            ModeBReadiness::MissingApiKey
        } else {
            ModeBReadiness::Ready
        };
        Ok(ModeBStatusView {
            readiness,
            mode_a_lock: policy.mode_a_lock,
            contract_verified,
            provider_name,
            base_url,
            model,
            contract_verified_at,
            has_api_key,
            external_send_count,
        })
    }
}

#[cfg(not(feature = "mode-b"))]
impl App {
    fn without_mode_b<T>(&self) -> Result<T, CommandError> {
        self.actor()?;
        Err(REFUSED)
    }

    pub fn configure_mode_b(&self, _: ConfigureModeBInput<'_>) -> Result<ModeBStatusView, CommandError> {
        self.without_mode_b()
    }

    pub fn preview_online_draft(
        &self,
        _: WorkpackId,
        _: ReqId,
        _: OnlineDraftReason,
        _: Option<&str>,
        _: Option<&str>,
    ) -> Result<OnlineDraftPreviewView, CommandError> {
        self.without_mode_b()
    }

    pub fn generate_online_draft(
        &self,
        _: &GenerateOnlineDraftInput<'_>,
    ) -> Result<OnlineDraftResultView, CommandError> {
        self.without_mode_b()
    }
}
