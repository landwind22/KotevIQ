//! The gated drafting path: redact, preview, confirm, send once (C-13, FR-71, FR-72, FR-102).
//!
//! The Authority configures and verifies a no-retention OpenAI-compatible provider. An excerpt is
//! redacted and previewed before anything leaves the PC, one 60-second `SendPermit` is spent through
//! [`kotev_ai::CloudClient::send`], only the excerpt SHA-256 goes to `external_send_log`, and every
//! returned draft is labelled `External · Online draft (Mode B)` (FR-60).

use std::sync::{LazyLock, PoisonError};
use std::time::{Duration, Instant};

use icu_normalizer::ComposingNormalizerBorrowed;
use kotev_ai::{ApiKey, CloudClient, CloudRequest, excerpt_hash};
use kotev_app::ports::{AuditLog as _, LocalPolicy as _, PortError, PortErrorKind};
use kotev_domain::audit::AuditEntry;
use kotev_domain::ids::{KeyId, ReqId, SuggestionId, WorkpackId};
use kotev_domain::policy::{ModeBProvider, ModeBRequest, PERMIT_LIFETIME_MS};
use kotev_domain::suggestion::{Checks, Origin, Suggestion, SuggestionSource};
use kotev_domain::tender::{NonEmptyText, PageNo, Sha256Hex};
use kotev_domain::time::UtcMillis;
use kotev_store::AiTelemetryEvent;
use regex::{Captures, Regex};
use serde::Deserialize;
use sha2::{Digest as _, Sha256};

use crate::analytics::approx_tokens;
use crate::app::App;
use crate::error::{CommandError, ErrorCode};
use crate::secrets::SecretName;

use super::{
    ConfigureModeBInput, GenerateOnlineDraftInput, INVALID, ModeBStatusView, OnlineDraftPreviewView, OnlineDraftReason,
    OnlineDraftResultView, REFUSED,
};

const NOT_ALLOWED: CommandError = CommandError::new(ErrorCode::NotAllowed);
const NOT_FOUND: CommandError = CommandError::new(ErrorCode::NotFound);

const MAX_PRIOR_DRAFT_CHARS: usize = 4_000;
const MAX_GUIDANCE_CHARS: usize = 500;
const MODE_B_TIMEOUT: Duration = Duration::from_secs(45);
const PATH_TAG: &str = "[REDACTED:PATH]";
const AMOUNT_TAG: &str = "[REDACTED:AMOUNT]";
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

impl OnlineDraftReason {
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

/// The text without the characters that nobody sees. One of them inside a word would hide it from the
/// checks. A soft hyphen stays only where a space or a line break came after it, and takes its place: the
/// patterns read it both as nothing and as a space.
fn visible(text: &str) -> String {
    let hidden = |c: char| {
        matches!(c, '\u{34f}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}')
    };
    let text = text.replace(hidden, "");
    let mut parts = text.split('\u{ad}');
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let rest = part.trim_start();
        if rest.len() < part.len() && !out.ends_with('\u{ad}') {
            out.push('\u{ad}');
        }
        out.push_str(rest);
    }
    out
}

/// A pattern for `word` that also finds it broken at the end of a line.
fn breakable(word: &str) -> String {
    let letters: Vec<String> = word.chars().map(String::from).collect();
    letters.join(r"(?:\x{ad}|[‐‑-]\s+)?")
}

/// One of the words in `list`, which commas separate.
fn any_of(list: &str) -> String {
    let words: Vec<String> = list.split(',').map(breakable).collect();
    format!("(?:{})", words.join("|"))
}

/// One spelling for each character: joined letters, accents written apart and wide digits become plain.
/// A small raised or lowered digit and a fraction stay, because `10³` is not `103`.
fn plain(text: &str) -> String {
    let stays = |c: char| matches!(c, '²' | '³' | '¹' | '¼'..='¾' | '\u{2070}'..='\u{209c}' | '\u{2150}'..='\u{215f}');
    let normalizer = ComposingNormalizerBorrowed::new_nfkc();
    let mut out = String::with_capacity(text.len());
    for piece in text.split_inclusive(stays) {
        let body = piece.trim_end_matches(stays);
        out.push_str(&normalizer.normalize(body));
        out.push_str(&piece[body.len()..]);
    }
    out.replace('’', "'")
}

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

static NEVER_SEND: LazyLock<Option<Regex>> = LazyLock::new(|| {
    let phrases: Vec<String> = FORBIDDEN
        .iter()
        .map(|phrase| phrase.split(' ').map(breakable).collect::<Vec<_>>().join(r"[\s\x{ad}‐-]+"))
        .collect();
    let edge = r"[^\p{Alphabetic}\p{N}]";
    Regex::new(&format!(r"(?i)(?:^|{edge})(?:{})(?:$|{edge})", phrases.join("|"))).ok()
});

/// Detects personal, CV, banking, or pricing content forbidden from leaving the PC under C-13.
pub fn contains_never_send(text: &str) -> bool {
    NEVER_SEND.as_ref().is_none_or(|phrases| phrases.is_match(&plain(&visible(text))))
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

/// The numbers that must not leave the PC. A pattern takes the whole run of numbers around a currency, and
/// does not look for the right one: a number too many is removed rather than one too few.
struct PrivateNumbers {
    amount: Regex,
    glued: Regex,
    phone: Regex,
}

static PRIVATE_NUMBERS: LazyLock<Option<PrivateNumbers>> = LazyLock::new(|| {
    // What stands between the parts of one amount: spaces, line breaks, brackets, marks, a dotted line.
    // A colon counts only after a currency, because `Clause 4: 250 EUR` is not one amount.
    let gap = r#"[\s\x{ad}.,;'"()\[\]{}<>«»“”*_|~=+/‐‑–—−-]*"#;
    let wide_gap = r#"[\s\x{ad}.,;:'"()\[\]{}<>«»“”*_|~=+/‐‑–—−-]*"#;
    let end = r"(?:\b|_|\d)";
    let scale = any_of(
        "thousand,mille,million,millions,mn,billion,billions,bn,milliard,milliards,md,mds,trillion,\
         trillions,k,m,b",
    );
    let scale = format!(r"{scale}(?:[\s\x{{ad}}]?de)?{end}");
    // After a currency, capitals can stand before the number: `$US 250`, `EUR HT 250`.
    let number = format!(r"\d+(?:[kmb]{end})?");
    let next_number = format!(r"(?:(?-i:\p{{Lu}}{{1,4}}){wide_gap})?{number}");
    let word = any_of(
        "euro,euros,dollar,dollars,naira,franc,francs,shilling,shillings,sh,shs,ksh,kshs,tsh,tshs,ush,\
         ushs,ugsh,ugshs,tzsh,tzshs,FCFA,F CFA,F.CFA,CFA,USD,EUR,GBP,NGN,XOF,XAF,GHS,KES,UGX,TZS,RWF,\
         ZAR,MAD,DZD,TND,EGP,AED,SAR,CHF,CNY",
    );
    let word = format!("(?:d')?{word}").replace(' ', r"\s");
    let currency = format!(r"(?:[kmb]|mds?|bn|mn)?(?:\p{{Sc}}|{word}{end})");
    // After a number, one word can stand before the currency: `250 US$`, `250 Canadian dollars`. `F` for
    // francs and `/=` for shillings count only here.
    let after = format!(
        r"(?:{currency}|[\p{{L}}.\x{{ad}}]{{1,15}}(?:[\s\x{{ad}}-]*\p{{Sc}}|[\s\x{{ad}}-]+{word}{end})|(?-i:F){end}|/[=-])"
    );
    let amount = format!(
        r"(?i)(?:{number}(?:{gap}(?:{number}|{scale}))*{gap}{after}|(?:\b|_){currency}|\p{{Sc}})(?:{wide_gap}(?:{next_number}|{scale}|{after}))*"
    );
    // Words that a PDF ran together: none that still has a digit and a currency sign stays.
    let glued = r"\S*(?:\d\S*\p{Sc}|\p{Sc}\S*\d)\S*";
    // Eight digits or more. A date such as 27/12/2026 stays.
    let date = r"\b(?:0?[1-9]|[12]\d|3[01])[/.](?:0?[1-9]|1[0-2])[/.](?:19|20)\d\d\b";
    let phone = format!(r"(?P<date>{date})|\+?\d(?:[\s\x{{ad}}./()‐‑–—−-]{{0,3}}\d){{7,}}");
    Some(PrivateNumbers {
        amount: Regex::new(&amount).ok()?,
        glued: Regex::new(glued).ok()?,
        phone: Regex::new(&phone).ok()?,
    })
});

/// The tag for a word that is a path, an address of a person or an address of a PC, or holds one between
/// its soft hyphens.
fn private_word(word: &str) -> Option<&'static str> {
    let tag = |word: &str| {
        if looks_like_path(word) {
            Some(PATH_TAG)
        } else if looks_like_email(word) {
            Some("[REDACTED:EMAIL]")
        } else {
            looks_like_ipv4(word).then_some("[REDACTED:IP]")
        }
    };
    let parts: Vec<&str> = word.split('\u{ad}').collect();
    (1..=parts.len().min(4)).rev().find_map(|size| parts.windows(size).find_map(|near| tag(&near.concat())))
}

/// Redacts local file paths, emails, phone numbers, IPv4 addresses, and monetary amounts from an
/// excerpt before previewing or sending under Mode B (C-13), and counts the passages it removed.
pub fn redact_excerpt(raw: &str) -> (String, u32) {
    let Some(numbers) = PRIVATE_NUMBERS.as_ref() else {
        return ("[REDACTED]".to_owned(), 1);
    };
    let text = plain(&visible(raw));
    let mut out = String::with_capacity(text.len());
    let mut count = 0u32;
    let mut in_windows_path = false;
    for line in text.lines() {
        let start = out.len();
        for word in line.split_whitespace() {
            // A folder with a space in its name goes on in the next word.
            if in_windows_path && word.contains('\\') {
                continue;
            }
            let tag = private_word(word);
            in_windows_path = tag == Some(PATH_TAG) && word.contains('\\');
            count = count.saturating_add(u32::from(tag.is_some()));
            if out.len() > start {
                out.push(' ');
            }
            out.push_str(tag.unwrap_or(word));
        }
        out.push('\n');
    }
    let out = numbers.amount.replace_all(out.trim_end(), |found: &Captures<'_>| {
        if found[0].contains(char::is_numeric) {
            count = count.saturating_add(1);
            AMOUNT_TAG.to_owned()
        } else {
            found[0].to_owned()
        }
    });
    let out = numbers.glued.replace_all(&out, |_: &Captures<'_>| {
        count = count.saturating_add(1);
        AMOUNT_TAG
    });
    let out = numbers.phone.replace_all(&out, |found: &Captures<'_>| {
        if found.name("date").is_some() {
            found[0].to_owned()
        } else {
            count = count.saturating_add(1);
            "[REDACTED:PHONE]".to_owned()
        }
    });
    (out.replace('\u{ad}', ""), count)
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
                title: None,
                passage: None,
                offered_by: None,
            }],
        );
        suggestion
            .record_checks(Checks { freshness: true, confidentiality: true, consistency: true, coverage: false })
            .map_err(|_| INVALID)?;
        self.save_suggestion(tender_id, &suggestion)?;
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
