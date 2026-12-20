//! C-13 / FR-71 / FR-72 / FR-102 gated Mode B online drafting.
//!
//! Lets organisations configure and verify a no-retention OpenAI-compatible provider, redact and
//! preview an excerpt before anything leaves the PC, spend a single-use 60-second `SendPermit`
//! through [`kotev_ai::CloudClient::send`], log only the excerpt SHA-256 to `external_send_log`,
//! and label every returned draft as `External · Online draft (Mode B)` (FR-60).

use std::sync::PoisonError;
use std::time::{Duration, Instant};

use kotev_ai::{ApiKey, CloudClient, CloudRequest, excerpt_hash};
use kotev_app::ports::{AuditLog as _, LocalPolicy as _, PortError, PortErrorKind};
use kotev_domain::audit::AuditEntry;
use kotev_domain::ids::{KeyId, ReqId, SuggestionId, WorkpackId};
use kotev_domain::policy::{ModeBProvider, ModeBRequest, PERMIT_LIFETIME_MS};
use kotev_domain::suggestion::{Checks, Origin, Suggestion, SuggestionSource};
use kotev_domain::tender::{NonEmptyText, PageNo, Sha256Hex};
use kotev_domain::time::UtcMillis;
use kotev_store::AiTelemetryEvent;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::analytics::approx_tokens;
use crate::app::App;
use crate::error::{CommandError, ErrorCode};
use crate::secrets::SecretName;

const NOT_ALLOWED: CommandError = CommandError::new(ErrorCode::NotAllowed);
const INVALID: CommandError = CommandError::new(ErrorCode::Invalid);
const REFUSED: CommandError = CommandError::new(ErrorCode::Refused);
const NOT_FOUND: CommandError = CommandError::new(ErrorCode::NotFound);

const MAX_PRIOR_DRAFT_CHARS: usize = 4_000;
const MAX_GUIDANCE_CHARS: usize = 500;
const MODE_B_TIMEOUT: Duration = Duration::from_secs(45);
const EXTERNAL_ORIGIN_LABEL: &str = "External · Online draft (Mode B)";

const ONLINE_DRAFT_SYSTEM: &str = "You draft a concise, specification-compliant response paragraph for an EPC or \
infrastructure tender requirement when local records are missing, outdated, or flawed. Return strict JSON matching \
the schema with fields `draft_text` and `caveats`. Never invent company certifications, certificate numbers, dates, \
headcounts, client names, or prices; insert `[VERIFY: ...]` placeholders wherever company-specific evidence is required.";

const ONLINE_DRAFT_SCHEMA: &str = r#"{
  "type": "object",
  "additionalProperties": false,
  "required": ["draft_text", "caveats"],
  "properties": {
    "draft_text": { "type": "string", "minLength": 1, "maxLength": 4000 },
    "caveats": {
      "type": "array",
      "maxItems": 6,
      "items": { "type": "string", "minLength": 1, "maxLength": 240 }
    }
  }
}"#;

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

    const fn prompt_label(self) -> &'static str {
        match self {
            Self::InsufficientLocal => "Local files lack sufficient compliant material for this requirement.",
            Self::OutdatedLocal => {
                "The existing local draft or certificate reference is outdated and must be refreshed."
            }
            Self::FlawedLocal => "The previous local draft is flawed or non-conforming and must be rewritten.",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ModeBReadiness {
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

#[derive(Debug, Clone)]
pub(crate) struct PendingModeBPreview {
    actor_key_id: KeyId,
    tender_id: WorkpackId,
    req_id: ReqId,
    reason: OnlineDraftReason,
    redacted_excerpt: String,
    excerpt_hash: Sha256Hex,
    redactions: u32,
    issued_at: UtcMillis,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ModelDraftPayload {
    draft_text: String,
    caveats: Vec<String>,
}

fn non_empty(raw: &str) -> Result<NonEmptyText, CommandError> {
    NonEmptyText::new(raw).map_err(|_| INVALID)
}

fn contains_word_phrase(lower: &str, phrase: &str) -> bool {
    let bytes = lower.as_bytes();
    let needle = phrase.as_bytes();
    if needle.is_empty() || needle.len() > bytes.len() {
        return false;
    }
    let mut start = 0usize;
    while let Some(offset) = lower[start..].find(phrase) {
        let idx = start + offset;
        let end = idx + needle.len();
        let left_ok = idx == 0 || !lower[..idx].chars().next_back().is_some_and(char::is_alphanumeric);
        let right_ok = end == bytes.len() || !lower[end..].chars().next().is_some_and(char::is_alphanumeric);
        if left_ok && right_ok {
            return true;
        }
        start = idx + lower[idx..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// Detects personal, CV, banking, or pricing content forbidden from leaving the PC under C-13.
pub fn contains_never_send(text: &str) -> bool {
    const FORBIDDEN: [&str; 30] = [
        "curriculum vitae",
        "cv",
        "resume",
        "passport",
        "passeport",
        "national id",
        "pièce d'identité",
        "carte d'identité",
        "bank account",
        "compte bancaire",
        "account number",
        "iban",
        "rib",
        "swift code",
        "salary",
        "salaire",
        "unit rate",
        "unit price",
        "prix unitaire",
        "price schedule",
        "bordereau des prix",
        "bill of quantities",
        "boq",
        "confidential pricing",
        "tarification confidentielle",
        "never send",
        "bvn",
        "nin",
        "tin",
        "tax id",
    ];
    let lower = text.replace('’', "'").to_lowercase();
    FORBIDDEN.iter().any(|phrase| contains_word_phrase(&lower, phrase))
}

fn trim_token(token: &str) -> &str {
    token.trim_matches(|c: char| matches!(c, '"' | '\'' | '(' | ')' | '[' | ']' | ',' | ';' | '.'))
}

fn strip_key_prefix(token: &str) -> &str {
    if let Some((lhs, rhs)) = token.split_once('=')
        && !lhs.is_empty()
        && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return trim_token(rhs);
    }
    token
}

fn is_windows_drive_path(t: &str) -> bool {
    t.len() >= 3
        && t.as_bytes()[0].is_ascii_alphabetic()
        && t.as_bytes()[1] == b':'
        && matches!(t.as_bytes()[2], b'\\' | b'/')
}

fn looks_like_path(token: &str) -> bool {
    let t = strip_key_prefix(trim_token(token));
    if t.starts_with("http://") || t.starts_with("https://") {
        return false;
    }
    if t.starts_with("file://") || t.starts_with("\\\\") || t.starts_with("~/") || is_windows_drive_path(t) {
        return true;
    }
    t.starts_with('/') && !t.starts_with("//") && t[1..].contains('/')
}

fn looks_like_email(token: &str) -> bool {
    let t = strip_key_prefix(
        token.trim_matches(|c: char| matches!(c, '<' | '>' | '"' | '\'' | '(' | ')' | ',' | ';' | '.')),
    );
    let Some((local, domain)) = t.split_once('@') else {
        return false;
    };
    !local.is_empty() && domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.')
}

fn looks_like_ipv4(token: &str) -> bool {
    let t = strip_key_prefix(trim_token(token));
    let mut count = 0u8;
    for part in t.split('.') {
        if part.is_empty() || part.parse::<u8>().is_err() {
            return false;
        }
        count = count.saturating_add(1);
    }
    count == 4
}

fn is_currency_symbol(token: &str) -> bool {
    matches!(trim_token(token), "$" | "€" | "£" | "₦")
}

fn is_currency_code(token: &str) -> bool {
    let letters = token.trim_matches(|c: char| !c.is_ascii_alphabetic());
    matches!(letters.to_ascii_uppercase().as_str(), "USD" | "EUR" | "GBP" | "NGN" | "XOF" | "XAF")
}

fn token_has_amount_digits(token: &str) -> bool {
    let trimmed = trim_token(token);
    !trimmed.is_empty()
        && !looks_like_ipv4(trimmed)
        && trimmed.bytes().any(|b| b.is_ascii_digit())
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b',' | b'.' | b'k' | b'K' | b'm' | b'M' | b'b' | b'B'))
}

fn looks_like_currency_amount(token: &str) -> bool {
    let t = trim_token(token);
    if !t.bytes().any(|b| b.is_ascii_digit()) {
        return false;
    }
    if t.starts_with(['$', '€', '£', '₦']) || t.ends_with(['$', '€', '£', '₦']) {
        return true;
    }
    if t.len() > 3 && t.is_char_boundary(3) && is_currency_code(&t[..3]) && token_has_amount_digits(&t[3..]) {
        return true;
    }
    if t.len() > 3
        && t.is_char_boundary(t.len() - 3)
        && is_currency_code(&t[t.len() - 3..])
        && token_has_amount_digits(&t[..t.len() - 3])
    {
        return true;
    }
    false
}

fn is_phone_group(token: &str) -> bool {
    let t = trim_token(token);
    !t.is_empty()
        && t.bytes().any(|b| b.is_ascii_digit())
        && t.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'(' | b')'))
}

fn looks_like_phone(token: &str) -> bool {
    let t = trim_token(token);
    let digits = t.bytes().filter(u8::is_ascii_digit).count();
    let allowed = t.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'(' | b')'));
    if !allowed {
        return false;
    }
    (digits >= 8 && (t.starts_with('+') || t.contains('-'))) || (10..=15).contains(&digits)
}

fn match_multi_token_span(tokens: &[&str], idx: usize) -> Option<(&'static str, usize)> {
    let tok = tokens[idx];
    if looks_like_path(tok) {
        let mut span = 1usize;
        if tok.contains('\\') {
            while idx + span < tokens.len() && tokens[idx + span].contains('\\') {
                span += 1;
            }
        }
        return Some(("[REDACTED:PATH]", span));
    }
    if idx + 1 < tokens.len() {
        let next = tokens[idx + 1];
        let prefix_currency = (is_currency_code(tok) || is_currency_symbol(tok)) && token_has_amount_digits(next);
        let next_starts_prefix_currency =
            is_currency_symbol(next) && idx + 2 < tokens.len() && token_has_amount_digits(tokens[idx + 2]);
        let suffix_currency = !looks_like_phone(tok)
            && token_has_amount_digits(tok)
            && (is_currency_code(next) || (is_currency_symbol(next) && !next_starts_prefix_currency));
        if prefix_currency || suffix_currency {
            return Some(("[REDACTED:AMOUNT]", 2));
        }
    }
    if trim_token(tok).starts_with('+') && is_phone_group(tok) {
        let mut span = 1usize;
        let mut digits = tok.bytes().filter(u8::is_ascii_digit).count();
        while idx + span < tokens.len()
            && span < 5
            && is_phone_group(tokens[idx + span])
            && tokens[idx + span].bytes().filter(u8::is_ascii_digit).count() <= 6
        {
            digits += tokens[idx + span].bytes().filter(u8::is_ascii_digit).count();
            span += 1;
        }
        if span > 1 && digits >= 8 {
            return Some(("[REDACTED:PHONE]", span));
        }
    }
    None
}

/// Redacts local file paths, emails, phone numbers, IPv4 addresses, and monetary amounts from an
/// excerpt before previewing or sending under Mode B (C-13).
pub fn redact_excerpt(raw: &str) -> (String, u32) {
    let mut out_lines = Vec::new();
    let mut count = 0u32;
    for line in raw.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        let mut rebuilt = Vec::with_capacity(tokens.len());
        let mut i = 0usize;
        while i < tokens.len() {
            if let Some((tag, span)) = match_multi_token_span(&tokens, i) {
                rebuilt.push(tag);
                count = count.saturating_add(1);
                i += span;
                continue;
            }
            let tok = tokens[i];
            let replacement = if looks_like_email(tok) {
                Some("[REDACTED:EMAIL]")
            } else if looks_like_ipv4(tok) {
                Some("[REDACTED:IP]")
            } else if looks_like_currency_amount(tok) {
                Some("[REDACTED:AMOUNT]")
            } else if looks_like_phone(tok) {
                Some("[REDACTED:PHONE]")
            } else {
                None
            };
            if let Some(tag) = replacement {
                rebuilt.push(tag);
                count = count.saturating_add(1);
            } else {
                rebuilt.push(tok);
            }
            i += 1;
        }
        out_lines.push(rebuilt.join(" "));
    }
    (out_lines.join("\n"), count)
}

fn validate_mode_b_url(raw: &str) -> Result<NonEmptyText, CommandError> {
    let clean = non_empty(raw)?;
    let parsed = url::Url::parse(clean.as_str()).map_err(|_| INVALID)?;
    let Some(host) = parsed.host() else {
        return Err(INVALID);
    };
    if !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err(INVALID);
    }
    let is_loopback = match host {
        url::Host::Domain(_) => false,
        url::Host::Ipv4(ip) => ip.is_loopback(),
        url::Host::Ipv6(ip) => ip.is_loopback(),
    };
    if parsed.scheme() != "https" && !(parsed.scheme() == "http" && is_loopback) {
        return Err(INVALID);
    }
    Ok(clean)
}

fn compose_draft_prompt(
    clause_ref: Option<&str>,
    quote: &str,
    reason: OnlineDraftReason,
    prior_draft: Option<&str>,
    guidance: Option<&str>,
) -> Result<String, CommandError> {
    let mut parts = Vec::new();
    parts.push(format!("Reason: {}", reason.prompt_label()));
    parts.push(format!("Clause {}: {}", clause_ref.unwrap_or("unnumbered"), quote.trim()));
    if let Some(prior) = prior_draft.map(str::trim).filter(|s| !s.is_empty()) {
        if prior.chars().count() > MAX_PRIOR_DRAFT_CHARS {
            return Err(INVALID);
        }
        parts.push(format!("Existing local draft to replace or fix:\n{prior}"));
    }
    if let Some(note) = guidance.map(str::trim).filter(|s| !s.is_empty()) {
        if note.chars().count() > MAX_GUIDANCE_CHARS {
            return Err(INVALID);
        }
        parts.push(format!("Drafting guidance:\n{note}"));
    }
    Ok(parts.join("\n\n"))
}

fn map_cloud_err(err: &PortError) -> CommandError {
    match err.kind {
        PortErrorKind::Denied => REFUSED,
        PortErrorKind::Invalid => INVALID,
        _ => CommandError::new(ErrorCode::Unavailable),
    }
}

fn matches_pending_preview(
    pending: &PendingModeBPreview,
    actor_key_id: KeyId,
    input: &GenerateOnlineDraftInput<'_>,
    actual_hash: &Sha256Hex,
    now: UtcMillis,
) -> bool {
    let age_ms = now.get().saturating_sub(pending.issued_at.get());
    pending.actor_key_id == actor_key_id
        && pending.tender_id == input.tender_id
        && pending.req_id == input.req_id
        && pending.reason == input.reason
        && pending.redacted_excerpt == input.redacted_excerpt
        && pending.excerpt_hash == *actual_hash
        && pending.redactions == input.redactions
        && (0..=PERMIT_LIFETIME_MS).contains(&age_ms)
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
        let readiness = if policy.mode_a_lock {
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

    /// Configures Mode A lock and the verified Mode B online drafting provider (Authority only;
    /// FR-71, FR-102). API keys are kept strictly in the OS keystore (`SecretName::ModeBApiKey`).
    pub fn configure_mode_b(&self, input: ConfigureModeBInput<'_>) -> Result<ModeBStatusView, CommandError> {
        let actor = self.actor()?;
        if !actor.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let now = self.clock.now();
        let mut policy = self.store.org_policy()?;
        policy.mode_a_lock = input.mode_a_lock;

        let name_opt = input.provider_name.map(str::trim).filter(|s| !s.is_empty());
        let url_opt = input.base_url.map(str::trim).filter(|s| !s.is_empty());
        let model_opt = input.model.map(str::trim).filter(|s| !s.is_empty());

        if name_opt.is_some() || url_opt.is_some() || model_opt.is_some() {
            let name = non_empty(name_opt.ok_or(INVALID)?)?;
            let base_url = validate_mode_b_url(url_opt.ok_or(INVALID)?)?;
            let model = non_empty(model_opt.ok_or(INVALID)?)?;
            let same_provider = policy.mode_b_provider.as_ref().is_some_and(|prev| {
                prev.name == name && prev.base_url.as_ref() == Some(&base_url) && prev.model.as_ref() == Some(&model)
            });
            let verified_at = if input.contract_verified {
                if same_provider {
                    policy.mode_b_provider.as_ref().and_then(|p| p.contract_verified_at).or(Some(now))
                } else {
                    Some(now)
                }
            } else {
                None
            };
            policy.mode_b_provider = Some(ModeBProvider {
                name,
                base_url: Some(base_url),
                model: Some(model),
                contract_verified_at: verified_at,
            });
        } else if !input.contract_verified {
            policy.mode_b_provider = None;
        }

        let validated_key = match input.api_key {
            Some(raw_key) => {
                let trimmed = raw_key.trim();
                if trimmed.is_empty() {
                    Some(None)
                } else {
                    let _ = ApiKey::new(trimmed.to_owned()).map_err(|_| INVALID)?;
                    Some(Some(trimmed.to_owned()))
                }
            }
            None => None,
        };

        let digest_hex = hex::encode(Sha256::digest(
            format!(
                "lock={};verified={}",
                policy.mode_a_lock,
                policy.mode_b_provider.as_ref().and_then(ModeBProvider::verified_endpoint).is_some()
            )
            .as_bytes(),
        ));
        let payload_hash = Sha256Hex::parse(&digest_hex).map_err(|_| INVALID)?;
        self.store.append(AuditEntry {
            ts: now,
            actor_key_id: actor.key_id,
            event_type: non_empty("ModeBPolicyUpdated")?,
            object_id: None,
            payload_hash,
        })?;

        if let Some(key_change) = validated_key {
            match key_change {
                Some(key) => self.secrets.store(SecretName::ModeBApiKey, key.as_bytes())?,
                None => self.secrets.delete(SecretName::ModeBApiKey)?,
            }
        }
        self.store.set_org_policy(&policy)?;
        *self.pending_mode_b_preview.lock().unwrap_or_else(PoisonError::into_inner) = None;
        self.mode_b_status()
    }

    fn authorised_requirement(
        &self,
        tender_id: WorkpackId,
        req_id: ReqId,
    ) -> Result<(kotev_domain::org::Actor, kotev_domain::tender::Requirement, u32), CommandError> {
        let actor = self.actor()?;
        let (_, state) = self.tender(tender_id)?;
        let req = state.requirements.get(&req_id).cloned().ok_or(NOT_FOUND)?;
        if !actor.runs_the_bid() {
            let owns = state.sections.get(&req.section_id).is_some_and(|section| section.owner_key_id == actor.key_id);
            if !owns {
                return Err(NOT_ALLOWED);
            }
        }
        let round = state.round_in_progress.map_or(1, |r| r.round);
        Ok((actor, req, round))
    }

    /// Redacts and previews the exact excerpt before any Mode B send (C-13). Never contacts the network.
    pub fn preview_online_draft(
        &self,
        tender_id: WorkpackId,
        req_id: ReqId,
        reason: OnlineDraftReason,
        prior_draft: Option<&str>,
        guidance: Option<&str>,
    ) -> Result<OnlineDraftPreviewView, CommandError> {
        let (actor, req, _) = self.authorised_requirement(tender_id, req_id)?;
        let raw_prompt =
            compose_draft_prompt(req.clause_ref.as_deref(), req.quote.as_str(), reason, prior_draft, guidance)?;
        let includes_never_send_item = contains_never_send(&raw_prompt);
        let (redacted_excerpt, redactions) = redact_excerpt(&raw_prompt);
        let hash = excerpt_hash(&redacted_excerpt);

        let policy = self.store.org_policy()?;
        let has_api_key = self.secrets.load(SecretName::ModeBApiKey)?.is_some_and(|b| !b.is_empty());
        let provider_name = policy.mode_b_provider.as_ref().map(|p| p.name.as_str().to_owned());
        let model = policy.mode_b_provider.as_ref().and_then(|p| p.model.as_ref()).map(|m| m.as_str().to_owned());

        let blocked_reason = if policy.mode_a_lock {
            Some("mode_a_locked")
        } else if policy.mode_b_provider.as_ref().and_then(ModeBProvider::verified_endpoint).is_none() {
            Some("provider_not_verified")
        } else if !has_api_key {
            Some("missing_api_key")
        } else if includes_never_send_item {
            Some("never_send_item")
        } else {
            None
        };

        let pending = blocked_reason.is_none().then(|| PendingModeBPreview {
            actor_key_id: actor.key_id,
            tender_id,
            req_id,
            reason,
            redacted_excerpt: redacted_excerpt.clone(),
            excerpt_hash: hash.clone(),
            redactions,
            issued_at: self.clock.now(),
        });
        *self.pending_mode_b_preview.lock().unwrap_or_else(PoisonError::into_inner) = pending;

        Ok(OnlineDraftPreviewView {
            tender_id,
            req_id,
            reason,
            provider_name,
            model,
            redacted_excerpt,
            excerpt_hash: hash,
            redactions,
            includes_never_send_item,
            blocked_reason,
        })
    }

    fn save_online_draft_suggestion(
        &self,
        tender_id: WorkpackId,
        req: &kotev_domain::tender::Requirement,
        round: u32,
        source_label: NonEmptyText,
        draft_text: NonEmptyText,
        now: UtcMillis,
    ) -> Result<SuggestionId, CommandError> {
        let sid = SuggestionId::from(self.ids.next());
        let before_label = non_empty(&format!(
            "Clause {} (local draft missing, outdated, or flawed)",
            req.clause_ref.as_deref().unwrap_or("unnumbered")
        ))?;
        let mut suggestion = Suggestion::propose(
            sid,
            req.req_id,
            round,
            draft_text,
            before_label,
            Origin::External,
            vec![SuggestionSource {
                source_ref: source_label,
                page: Some(PageNo::MIN),
                doc_date: Some(now.utc_date()),
                stale: false,
            }],
        );
        suggestion
            .record_checks(Checks { freshness: true, confidentiality: true, consistency: true, coverage: false })
            .map_err(|_| INVALID)?;
        self.store.save_suggestion_at(tender_id, &suggestion, Some(now))?;
        Ok(sid)
    }

    /// Executes a C-13 permitted Mode B online draft call after explicit user preview confirmation.
    /// Consumes the single-use preview issued by [`App::preview_online_draft`], logs the excerpt
    /// SHA-256 to `external_send_log` before any byte leaves, spends a single-use 60-second
    /// `SendPermit`, and labels the result `External · Online draft (Mode B)` (FR-60).
    pub fn generate_online_draft(
        &self,
        input: &GenerateOnlineDraftInput<'_>,
    ) -> Result<OnlineDraftResultView, CommandError> {
        let (actor, req, round) = self.authorised_requirement(input.tender_id, input.req_id)?;
        if input.redacted_excerpt.trim().is_empty() {
            return Err(INVALID);
        }
        let actual_hash = excerpt_hash(input.redacted_excerpt);
        if actual_hash != input.expected_excerpt_hash {
            return Err(REFUSED);
        }
        let now = self.clock.now();
        let pending = self.pending_mode_b_preview.lock().unwrap_or_else(PoisonError::into_inner).take();
        let Some(pending) = pending.filter(|p| matches_pending_preview(p, actor.key_id, input, &actual_hash, now))
        else {
            return Err(REFUSED);
        };

        let (_, residual_redactions) = redact_excerpt(input.redacted_excerpt);
        let includes_never_send_item = contains_never_send(input.redacted_excerpt);
        let policy = self.store.org_policy()?;
        let permit = policy
            .permit_mode_b(
                ModeBRequest {
                    tender_id: input.tender_id,
                    confirmed_by: actor.key_id,
                    excerpt_hash: actual_hash.clone(),
                    redactions: input.redactions,
                    includes_never_send_item,
                    redaction_passed: residual_redactions == 0,
                    preview_confirmed: input.preview_confirmed,
                },
                pending.issued_at,
            )
            .map_err(|_| REFUSED)?;

        let raw_key = self.secrets.load(SecretName::ModeBApiKey)?.ok_or(REFUSED)?;
        let key_str = std::str::from_utf8(&raw_key).map_err(|_| REFUSED)?;
        let api_key = ApiKey::new(key_str.to_owned()).map_err(|_| REFUSED)?;
        let provider_name = permit.provider().name.clone();
        let model = permit.provider().model.clone().ok_or(REFUSED)?;
        let client = CloudClient::new(permit.provider(), api_key, MODE_B_TIMEOUT).map_err(|_| REFUSED)?;

        let request = CloudRequest {
            system: ONLINE_DRAFT_SYSTEM,
            excerpt: input.redacted_excerpt,
            json_schema: ONLINE_DRAFT_SCHEMA,
            max_tokens: 512,
        };
        let started = Instant::now();
        let reply = client.send(permit, &request, self.store.as_ref(), self.ids.as_ref(), self.clock.as_ref());
        let duration_ms = u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX);
        let (out_tokens, err_type) = match &reply {
            Ok(text) => (approx_tokens(text), None),
            Err(err) => (0, Some(format!("{:?}", err.kind))),
        };
        let _ = self.store.record_ai_telemetry(&AiTelemetryEvent {
            ts: now,
            operation_name: "mode_b_draft".to_owned(),
            model_name: model.as_str().to_owned(),
            input_tokens: approx_tokens(ONLINE_DRAFT_SYSTEM) + approx_tokens(input.redacted_excerpt),
            output_tokens: out_tokens,
            duration_ms,
            ttft_ms: None,
            error_type: err_type,
            rss_mib: None,
        });

        let raw_json = reply.map_err(|e| map_cloud_err(&e))?;
        let parsed: ModelDraftPayload = serde_json::from_str(&raw_json).map_err(|_| INVALID)?;
        let draft_text = non_empty(&parsed.draft_text)?;
        let origin_label = non_empty(EXTERNAL_ORIGIN_LABEL)?;

        let suggestion_id = if input.save_as_suggestion && actor.is_authority() {
            let safe_provider = provider_name.as_str().replace(['/', '\\'], "-");
            let safe_model = model.as_str().replace(['/', '\\'], "-");
            let source_label = non_empty(&format!("{EXTERNAL_ORIGIN_LABEL} ({safe_provider} - {safe_model})"))?;
            Some(self.save_online_draft_suggestion(
                input.tender_id,
                &req,
                round,
                source_label,
                draft_text.clone(),
                now,
            )?)
        } else {
            None
        };

        self.store.append(AuditEntry {
            ts: now,
            actor_key_id: actor.key_id,
            event_type: non_empty("OnlineDraftGenerated")?,
            object_id: Some(input.req_id.to_string()),
            payload_hash: actual_hash.clone(),
        })?;

        Ok(OnlineDraftResultView {
            tender_id: input.tender_id,
            req_id: input.req_id,
            reason: input.reason,
            provider_name,
            model,
            origin_label,
            draft_text,
            caveats: parsed.caveats,
            excerpt_hash: actual_hash,
            redactions: input.redactions,
            suggestion_id,
        })
    }
}
