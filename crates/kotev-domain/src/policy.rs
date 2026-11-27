//! Organisation policy, and the rule that guards every Mode B send (C-13).

use serde::{Deserialize, Serialize};

use crate::error::DomainError;
use crate::ids::{KeyId, TenderId};
use crate::readiness::BandThresholds;
use crate::tender::{NonEmptyText, Sha256Hex};
use crate::time::{PlainDate, UtcMillis};

/// Kinds of dated fact the Authority sets a freshness limit for (FR-92).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DatedFact {
    Prices,
    Headcount,
    Certificates,
    ProjectValues,
}

/// The longest each kind of dated fact may be reused, in days (FR-92). Every kind has a limit, so
/// no fact is fresh for want of one. The Authority may change each limit. The defaults ask the
/// Authority to look again at a fact before it is likely to be wrong in a bid.
///
/// A saved policy that names only some kinds, or none, gets the default for the rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FreshnessLimits {
    /// Default 90 days. Supplier quotations usually hold for 30 to 90 days, and rates in the pilot
    /// markets move with inflation and the exchange rate, so a price older than a quarter needs a
    /// fresh check.
    pub prices: u32,
    /// Default 365 days. Companies restate staff numbers about once a year, in annual returns and
    /// HSE statistics.
    pub headcount: u32,
    /// Default 365 days. This limit applies when no expiry date was read. Many certificates a
    /// tender asks for, such as tax clearance and statutory compliance certificates, last one
    /// year, and ISO certificates are audited every year, so an older certificate may have lapsed.
    pub certificates: u32,
    /// Default 1,825 days (five years). A finished project's value does not change, but tenders
    /// usually ask for similar work from the last five years, and an older figure may predate
    /// variations to the contract.
    pub project_values: u32,
}

impl Default for FreshnessLimits {
    fn default() -> Self {
        Self { prices: 90, headcount: 365, certificates: 365, project_values: 1_825 }
    }
}

impl FreshnessLimits {
    pub const fn days(self, fact: DatedFact) -> u32 {
        match fact {
            DatedFact::Prices => self.prices,
            DatedFact::Headcount => self.headcount,
            DatedFact::Certificates => self.certificates,
            DatedFact::ProjectValues => self.project_values,
        }
    }

    /// Whether a dated fact from a document of `doc_date` is too old to reuse on `today`. A
    /// document of unknown date is stale whatever the limit, because its age cannot be shown and
    /// the Authority must look at it.
    pub fn is_stale(self, fact: DatedFact, doc_date: Option<PlainDate>, today: PlainDate) -> bool {
        let Some(doc_date) = doc_date else {
            return true;
        };
        let limit = i32::try_from(self.days(fact)).unwrap_or(i32::MAX);
        doc_date.until(today).map_or(true, |age| age.get_days() > limit)
    }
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
    /// The longest each kind of dated fact may be reused, in days.
    pub freshness_days: FreshnessLimits,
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
            freshness_days: FreshnessLimits::default(),
            bands: BandThresholds::default(),
            with_authority_status_visible: true,
            retention_days_after_close: 90,
            sms_enabled: false,
            ownership_rule: OwnershipRule::default(),
        }
    }
}

/// What the user and the redaction step established about one redacted excerpt, as the Mode B
/// preview showed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModeBRequest {
    pub tender_id: TenderId,
    /// The key holder who confirmed the preview.
    pub confirmed_by: KeyId,
    /// The SHA-256 of the redacted excerpt exactly as the preview showed it. The cloud client
    /// sends only a request whose excerpt has this hash.
    pub excerpt_hash: Sha256Hex,
    /// How many spans redaction replaced.
    pub redactions: u32,
    pub includes_never_send_item: bool,
    pub redaction_passed: bool,
    pub preview_confirmed: bool,
}

/// Leave to send one excerpt, the one the user confirmed, to the verified provider once. Only
/// `OrgPolicy::permit_mode_b` makes one. It cannot be copied, and the cloud client takes it by
/// value, so one send spends it.
///
/// ```compile_fail
/// fn copy(permit: &kotev_domain::policy::SendPermit) -> kotev_domain::policy::SendPermit {
///     permit.clone()
/// }
/// ```
#[derive(Debug, PartialEq, Eq)]
pub struct SendPermit {
    provider: NonEmptyText,
    tender_id: TenderId,
    confirmed_by: KeyId,
    excerpt_hash: Sha256Hex,
    redactions: u32,
}

impl SendPermit {
    pub fn provider(&self) -> &str {
        self.provider.as_str()
    }

    pub const fn tender_id(&self) -> TenderId {
        self.tender_id
    }

    pub const fn confirmed_by(&self) -> KeyId {
        self.confirmed_by
    }

    /// The SHA-256 of the one excerpt this permit lets out.
    pub const fn excerpt_hash(&self) -> &Sha256Hex {
        &self.excerpt_hash
    }

    pub const fn redactions(&self) -> u32 {
        self.redactions
    }
}

impl OrgPolicy {
    /// A Mode B send needs the lock off, a verified provider, no never-send item,
    /// redaction passed and the preview confirmed (C-13). The permit is bound to the excerpt
    /// the user confirmed.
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
        Ok(SendPermit {
            provider: provider.name.clone(),
            tender_id: request.tender_id,
            confirmed_by: request.confirmed_by,
            excerpt_hash: request.excerpt_hash,
            redactions: request.redactions,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready() -> ModeBRequest {
        let id = |n: u8| crate::ids::Uuid7::from_parts(1_790_000_000_000, &[n; 10]);
        ModeBRequest {
            tender_id: TenderId::from(id(1)),
            confirmed_by: KeyId::from(id(2)),
            excerpt_hash: Sha256Hex::from_digest([7; 32]),
            redactions: 2,
            includes_never_send_item: false,
            redaction_passed: true,
            preview_confirmed: true,
        }
    }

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
        assert_eq!(OrgPolicy::default().permit_mode_b(ready()), Err(DomainError::ProviderNotVerified));
    }

    #[test]
    fn fr_71_the_mode_a_lock_overrides_everything() {
        let locked = OrgPolicy { mode_a_lock: true, ..policy_with_verified_provider() };
        assert_eq!(locked.permit_mode_b(ready()), Err(DomainError::ModeLocked));
    }

    #[test]
    fn fr_102_a_provider_without_a_verified_contract_is_refused() {
        let mut policy = policy_with_verified_provider();
        if let Some(provider) = policy.mode_b_provider.as_mut() {
            provider.contract_verified_at = None;
        }
        assert_eq!(policy.permit_mode_b(ready()), Err(DomainError::ProviderNotVerified));
    }

    #[test]
    fn c_13_each_missing_condition_refuses_the_send() {
        let policy = policy_with_verified_provider();
        let never_send = ModeBRequest { includes_never_send_item: true, ..ready() };
        let unredacted = ModeBRequest { redaction_passed: false, ..ready() };
        let unconfirmed = ModeBRequest { preview_confirmed: false, ..ready() };
        assert_eq!(policy.permit_mode_b(never_send), Err(DomainError::NeverSendItem));
        assert_eq!(policy.permit_mode_b(unredacted), Err(DomainError::RedactionNotPassed));
        assert_eq!(policy.permit_mode_b(unconfirmed), Err(DomainError::PreviewNotConfirmed));
    }

    #[test]
    fn c_13_a_permit_names_the_verified_provider() {
        let permit = policy_with_verified_provider().permit_mode_b(ready()).unwrap();
        assert_eq!(permit.provider(), "on-prem vLLM");
    }

    #[test]
    fn c_13_a_permit_carries_the_excerpt_and_the_confirmation_the_user_gave() {
        let request = ready();
        let permit = policy_with_verified_provider().permit_mode_b(request.clone()).unwrap();
        assert_eq!(permit.excerpt_hash(), &request.excerpt_hash);
        assert_eq!(
            (permit.tender_id(), permit.confirmed_by(), permit.redactions()),
            (request.tender_id, request.confirmed_by, 2)
        );
    }

    #[test]
    fn fr_92_every_kind_of_dated_fact_has_a_default_limit() {
        let limits = OrgPolicy::default().freshness_days;
        let days: Vec<u32> =
            [DatedFact::Prices, DatedFact::Headcount, DatedFact::Certificates, DatedFact::ProjectValues]
                .into_iter()
                .map(|fact| limits.days(fact))
                .collect();
        assert_eq!(days, [90, 365, 365, 1_825]);
    }

    #[test]
    fn fr_92_a_fact_is_stale_the_day_after_its_limit_and_always_when_undated() {
        let today = PlainDate::constant(2027, 1, 10);
        let limits = FreshnessLimits { prices: 30, ..FreshnessLimits::default() };
        assert!(!limits.is_stale(DatedFact::Prices, Some(PlainDate::constant(2026, 12, 11)), today));
        assert!(limits.is_stale(DatedFact::Prices, Some(PlainDate::constant(2026, 12, 10)), today));
        let unlimited =
            FreshnessLimits { prices: u32::MAX, headcount: u32::MAX, certificates: u32::MAX, project_values: u32::MAX };
        for fact in [DatedFact::Prices, DatedFact::Headcount, DatedFact::Certificates, DatedFact::ProjectValues] {
            assert!(unlimited.is_stale(fact, None, today), "{fact:?}");
            assert!(!unlimited.is_stale(fact, Some(PlainDate::constant(1990, 1, 1)), today), "{fact:?}");
        }
    }

    #[test]
    fn fr_92_a_saved_policy_that_names_some_limits_gets_the_default_for_the_rest() {
        let limits: FreshnessLimits = serde_json::from_str(r#"{"prices": 30}"#).unwrap();
        assert_eq!(limits, FreshnessLimits { prices: 30, ..FreshnessLimits::default() });
        assert_eq!(serde_json::from_str::<FreshnessLimits>("{}").unwrap(), FreshnessLimits::default());
        assert!(serde_json::from_str::<FreshnessLimits>(r#"{"price": 30}"#).is_err());
        let json = serde_json::to_value(FreshnessLimits::default()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"prices": 90, "headcount": 365, "certificates": 365, "project_values": 1825})
        );
    }
}
