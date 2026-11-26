//! Organisation policy, and the rule that guards every Mode B send (C-13).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::DomainError;
use crate::readiness::BandThresholds;
use crate::tender::NonEmptyText;
use crate::time::UtcMillis;

/// Kinds of dated fact the Authority sets a freshness limit for (FR-92).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DatedFact {
    Prices,
    Headcount,
    Certificates,
    ProjectValues,
}

/// How Heritage Search treats documents that do not belong to the organisation (FR-106).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnershipRule {
    /// Rank the organisation's own documents first and label the rest "not ours".
    #[default]
    OursFirst,
    AllEqual,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModeBProvider {
    pub name: NonEmptyText,
    /// When someone checked the provider's no-retention, no-training contract (FR-102).
    pub contract_verified_at: Option<UtcMillis>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrgPolicy {
    /// Locks the installation to Mode A, fully local (FR-71).
    pub mode_a_lock: bool,
    pub mode_b_provider: Option<ModeBProvider>,
    /// The longest a dated fact may be reused, in days.
    pub freshness_days: BTreeMap<DatedFact, u32>,
    pub bands: BandThresholds,
    /// Whether team keys see the "With authority" status line (FR-87).
    pub with_authority_status_visible: bool,
    pub retention_days_after_close: u32,
    pub sms_enabled: bool,
    pub ownership_rule: OwnershipRule,
}

impl Default for OrgPolicy {
    /// Mode B is off until a provider is configured and verified, and SMS is off until switched on.
    fn default() -> Self {
        Self {
            mode_a_lock: false,
            mode_b_provider: None,
            freshness_days: BTreeMap::new(),
            bands: BandThresholds::default(),
            with_authority_status_visible: true,
            retention_days_after_close: 90,
            sms_enabled: false,
            ownership_rule: OwnershipRule::default(),
        }
    }
}

/// What the user and the redaction step have established about one batch of excerpts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModeBRequest {
    pub includes_never_send_item: bool,
    pub redaction_passed: bool,
    pub preview_confirmed: bool,
}

/// Proof that a Mode B send passed every condition. Only `OrgPolicy::permit_mode_b` makes one,
/// and the cloud client accepts nothing else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendPermit {
    provider: NonEmptyText,
}

impl SendPermit {
    pub fn provider(&self) -> &str {
        self.provider.as_str()
    }
}

impl OrgPolicy {
    /// A Mode B send needs the lock off, a verified provider, no never-send item,
    /// redaction passed and the preview confirmed (C-13).
    pub fn permit_mode_b(&self, request: ModeBRequest) -> Result<SendPermit, DomainError> {
        if self.mode_a_lock {
            return Err(DomainError::ModeLocked);
        }
        let provider = self
            .mode_b_provider
            .as_ref()
            .filter(|p| p.contract_verified_at.is_some())
            .ok_or(DomainError::ProviderNotVerified)?;
        if request.includes_never_send_item {
            return Err(DomainError::NeverSendItem);
        }
        if !request.redaction_passed {
            return Err(DomainError::RedactionNotPassed);
        }
        if !request.preview_confirmed {
            return Err(DomainError::PreviewNotConfirmed);
        }
        Ok(SendPermit { provider: provider.name.clone() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const READY: ModeBRequest =
        ModeBRequest { includes_never_send_item: false, redaction_passed: true, preview_confirmed: true };

    fn policy_with_verified_provider() -> OrgPolicy {
        OrgPolicy {
            mode_b_provider: Some(ModeBProvider {
                name: NonEmptyText::new("on-prem vLLM").unwrap(),
                contract_verified_at: Some(UtcMillis::new(1).unwrap()),
            }),
            ..OrgPolicy::default()
        }
    }

    #[test]
    fn c_13_mode_b_is_off_by_default() {
        assert_eq!(OrgPolicy::default().permit_mode_b(READY), Err(DomainError::ProviderNotVerified));
    }

    #[test]
    fn fr_71_the_mode_a_lock_overrides_everything() {
        let locked = OrgPolicy { mode_a_lock: true, ..policy_with_verified_provider() };
        assert_eq!(locked.permit_mode_b(READY), Err(DomainError::ModeLocked));
    }

    #[test]
    fn fr_102_a_provider_without_a_verified_contract_is_refused() {
        let mut policy = policy_with_verified_provider();
        if let Some(provider) = policy.mode_b_provider.as_mut() {
            provider.contract_verified_at = None;
        }
        assert_eq!(policy.permit_mode_b(READY), Err(DomainError::ProviderNotVerified));
    }

    #[test]
    fn c_13_each_missing_condition_refuses_the_send() {
        let policy = policy_with_verified_provider();
        let never_send = ModeBRequest { includes_never_send_item: true, ..READY };
        let unredacted = ModeBRequest { redaction_passed: false, ..READY };
        let unconfirmed = ModeBRequest { preview_confirmed: false, ..READY };
        assert_eq!(policy.permit_mode_b(never_send), Err(DomainError::NeverSendItem));
        assert_eq!(policy.permit_mode_b(unredacted), Err(DomainError::RedactionNotPassed));
        assert_eq!(policy.permit_mode_b(unconfirmed), Err(DomainError::PreviewNotConfirmed));
    }

    #[test]
    fn c_13_a_permit_names_the_verified_provider() {
        let permit = policy_with_verified_provider().permit_mode_b(READY).unwrap();
        assert_eq!(permit.provider(), "on-prem vLLM");
    }
}
