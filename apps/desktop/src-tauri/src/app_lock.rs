//! Local application passcode lock with automatic idle timeout (FR-74).
//!
//! Stretches passcodes using RFC 9106 `Argon2id` (`m = 64 MiB`, `t = 3`, `p = 1`) and stores
//! salted parameters plus persistent brute-force lockout counters in [`SecretStore`] under
//! [`SecretName::AppLock`]. Spaces are preserved verbatim per NIST SP 800-63B-4, verification
//! runs in constant time via `subtle::ConstantTimeEq`, and intermediate buffers are zeroized.

use argon2::{Algorithm, Argon2, Params, Version};
use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use kotev_crypto::Entropy;
use kotev_domain::time::UtcMillis;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use subtle::ConstantTimeEq as _;
use zeroize::Zeroizing;

use crate::secrets::{SecretName, SecretStore};

const MIN_PASSCODE_LEN: usize = 15;
const BLOCKED_PASSCODES: &[&str] = &["passwordpassword", "123456789012345", "qwertyuiopasdfg", "koteviqkoteviq1"];
const MAX_PASSCODE_LEN: usize = 128;
const CURRENT_VERSION: u8 = 2;
const ARGON2_MEMORY_KIB: u32 = 65_536;
const ARGON2_TIME_COST: u32 = 3;
const ARGON2_PARALLELISM: u32 = 1;
const LEGACY_KDF_ROUNDS: u32 = 200_000;
const LEGACY_DOMAIN_TAG: &[u8] = b"KotevIQ/app-lock/v1";
const LOCKOUT_THRESHOLD: u32 = 5;
const BASE_LOCKOUT_SECS: i64 = 30;
const MAX_LOCKOUT_SECS: i64 = 900;
const DEFAULT_TIMEOUT_MINUTES: u32 = 15;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredPasscode {
    #[serde(default = "default_legacy_version")]
    v: u8,
    salt_hex: String,
    digest_hex: String,
    timeout_minutes: u32,
    #[serde(default)]
    memory_kib: Option<u32>,
    #[serde(default)]
    time_cost: Option<u32>,
    #[serde(default)]
    parallelism: Option<u32>,
    #[serde(default)]
    failed_attempts: u32,
    #[serde(default)]
    locked_until_ms: Option<i64>,
}

const fn default_legacy_version() -> u8 {
    1
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppLockStatus {
    pub configured: bool,
    pub locked: bool,
    pub timeout_minutes: u32,
}

#[derive(Debug)]
pub struct AppLockState {
    configured: bool,
    locked: bool,
    timeout_minutes: u32,
    last_activity: UtcMillis,
}

impl AppLockState {
    /// Loads passcode metadata once from the OS secret store; subsequent checks stay in memory.
    pub fn load(secrets: &dyn SecretStore, now: UtcMillis) -> PortResult<Self> {
        let cfg = load_config(secrets)?;
        Ok(Self {
            configured: cfg.is_some(),
            locked: cfg.is_some(),
            timeout_minutes: cfg.map_or(DEFAULT_TIMEOUT_MINUTES, |c| c.timeout_minutes),
            last_activity: now,
        })
    }

    pub fn touch(&mut self, now: UtcMillis) {
        self.last_activity = now;
    }

    pub fn lock_now(&mut self) {
        if self.configured {
            self.locked = true;
        }
    }

    pub fn unlock(&mut self, now: UtcMillis) {
        self.locked = false;
        self.last_activity = now;
    }

    pub fn mark_configured(&mut self, timeout_minutes: u32, now: UtcMillis) {
        self.configured = true;
        self.locked = false;
        self.timeout_minutes = timeout_minutes.clamp(1, 240);
        self.last_activity = now;
    }

    pub fn last_activity(&self) -> UtcMillis {
        self.last_activity
    }

    pub fn status_snapshot(&self) -> AppLockStatus {
        AppLockStatus {
            configured: self.configured,
            locked: self.configured && self.locked,
            timeout_minutes: if self.configured { self.timeout_minutes } else { DEFAULT_TIMEOUT_MINUTES },
        }
    }

    pub fn status(&mut self, now: UtcMillis) -> AppLockStatus {
        if !self.configured {
            self.locked = false;
            return AppLockStatus { configured: false, locked: false, timeout_minutes: DEFAULT_TIMEOUT_MINUTES };
        }
        let timeout_ms = i64::from(self.timeout_minutes.max(1)).saturating_mul(60_000);
        if !self.locked && now.get().saturating_sub(self.last_activity.get()) >= timeout_ms {
            self.locked = true;
        }
        AppLockStatus { configured: true, locked: self.locked, timeout_minutes: self.timeout_minutes }
    }
}

pub fn configure_passcode(
    secrets: &dyn SecretStore,
    passcode: &str,
    timeout_minutes: u32,
    entropy: &dyn Entropy,
) -> PortResult<u32> {
    let char_count = passcode.chars().count();
    if !(MIN_PASSCODE_LEN..=MAX_PASSCODE_LEN).contains(&char_count) {
        return Err(PortError::new(PortErrorKind::Invalid, "passcode must be 15 to 128 characters"));
    }
    let folded = passcode.to_lowercase();
    if BLOCKED_PASSCODES.iter().any(|blocked| folded == *blocked) {
        return Err(PortError::new(PortErrorKind::Invalid, "passcode is too common"));
    }
    let timeout = timeout_minutes.clamp(1, 240);
    let stored = build_v2_record(passcode, timeout, entropy)?;
    save_config(secrets, &stored)?;
    Ok(timeout)
}

pub fn verify_passcode(
    secrets: &dyn SecretStore,
    passcode: &str,
    now: UtcMillis,
    entropy: &dyn Entropy,
) -> PortResult<bool> {
    let Some(mut stored) = load_config(secrets)? else {
        return Ok(true);
    };
    if let Some(until) = stored.locked_until_ms
        && now.get() < until
    {
        return Err(PortError::new(PortErrorKind::Denied, "too many failed passcode attempts; try again later"));
    }
    let salt = hex::decode(&stored.salt_hex).map_err(|_| PortError::new(PortErrorKind::Corrupt, "app lock salt"))?;
    let expected =
        hex::decode(&stored.digest_hex).map_err(|_| PortError::new(PortErrorKind::Corrupt, "app lock digest"))?;
    if salt.len() != 16 || expected.len() != 32 {
        return Err(PortError::new(PortErrorKind::Corrupt, "app lock shape"));
    }
    let actual = match stored.v {
        CURRENT_VERSION => {
            let mem = stored.memory_kib.unwrap_or(ARGON2_MEMORY_KIB);
            let time = stored.time_cost.unwrap_or(ARGON2_TIME_COST);
            let par = stored.parallelism.unwrap_or(ARGON2_PARALLELISM);
            if mem < ARGON2_MEMORY_KIB || time < ARGON2_TIME_COST || par < ARGON2_PARALLELISM {
                return Err(PortError::new(PortErrorKind::Corrupt, "app lock parameters below the floor"));
            }
            stretch_argon2id(&salt, passcode.as_bytes(), mem, time, par)?
        }
        1 => stretch_legacy_sha256(&salt, passcode.trim().as_bytes()),
        _ => return Err(PortError::new(PortErrorKind::Corrupt, "unsupported app lock version")),
    };
    let matched = bool::from(expected.as_slice().ct_eq(actual.as_slice()));
    if matched {
        if stored.v != CURRENT_VERSION {
            let upgraded = build_v2_record(passcode.trim(), stored.timeout_minutes, entropy)?;
            save_config(secrets, &upgraded)?;
        } else if stored.failed_attempts > 0 || stored.locked_until_ms.is_some() {
            stored.failed_attempts = 0;
            stored.locked_until_ms = None;
            save_config(secrets, &stored)?;
        }
        Ok(true)
    } else {
        stored.failed_attempts = stored.failed_attempts.saturating_add(1);
        if stored.failed_attempts >= LOCKOUT_THRESHOLD {
            let exp = stored.failed_attempts.saturating_sub(LOCKOUT_THRESHOLD).min(10);
            let backoff_secs = BASE_LOCKOUT_SECS.saturating_mul(1i64 << exp).min(MAX_LOCKOUT_SECS);
            stored.locked_until_ms = Some(now.get().saturating_add(backoff_secs.saturating_mul(1000)));
        }
        save_config(secrets, &stored)?;
        Ok(false)
    }
}

fn build_v2_record(passcode: &str, timeout_minutes: u32, entropy: &dyn Entropy) -> PortResult<StoredPasscode> {
    let mut salt = [0u8; 16];
    entropy.fill(&mut salt)?;
    let digest = stretch_argon2id(&salt, passcode.as_bytes(), ARGON2_MEMORY_KIB, ARGON2_TIME_COST, ARGON2_PARALLELISM)?;
    Ok(StoredPasscode {
        v: CURRENT_VERSION,
        salt_hex: hex::encode(salt),
        digest_hex: hex::encode(*digest),
        timeout_minutes,
        memory_kib: Some(ARGON2_MEMORY_KIB),
        time_cost: Some(ARGON2_TIME_COST),
        parallelism: Some(ARGON2_PARALLELISM),
        failed_attempts: 0,
        locked_until_ms: None,
    })
}

fn save_config(secrets: &dyn SecretStore, stored: &StoredPasscode) -> PortResult<()> {
    let json = Zeroizing::new(
        serde_json::to_vec(stored)
            .map_err(|_| PortError::new(PortErrorKind::Invalid, "app lock could not be encoded"))?,
    );
    secrets.store(SecretName::AppLock, &json)
}

fn load_config(secrets: &dyn SecretStore) -> PortResult<Option<StoredPasscode>> {
    let Some(bytes) = secrets.load(SecretName::AppLock)? else {
        return Ok(None);
    };
    serde_json::from_slice(&bytes).map(Some).map_err(|_| PortError::new(PortErrorKind::Corrupt, "app lock json"))
}

fn stretch_argon2id(
    salt: &[u8],
    passcode: &[u8],
    memory_kib: u32,
    time_cost: u32,
    parallelism: u32,
) -> PortResult<Zeroizing<[u8; 32]>> {
    let params = Params::new(memory_kib, time_cost, parallelism, Some(32))
        .map_err(|_| PortError::new(PortErrorKind::Corrupt, "invalid argon2id parameters"))?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut out = Zeroizing::new([0u8; 32]);
    argon2
        .hash_password_into(passcode, salt, out.as_mut())
        .map_err(|_| PortError::new(PortErrorKind::Unavailable, "argon2id key derivation failed"))?;
    Ok(out)
}

fn stretch_legacy_sha256(salt: &[u8], passcode: &[u8]) -> Zeroizing<[u8; 32]> {
    let mut state = Zeroizing::new([0u8; 32]);
    let mut hasher = Sha256::new();
    hasher.update(LEGACY_DOMAIN_TAG);
    hasher.update(salt);
    hasher.update(passcode);
    state.copy_from_slice(&hasher.finalize());
    for round in 0..LEGACY_KDF_ROUNDS {
        let mut next = Sha256::new();
        next.update(*state);
        next.update(salt);
        next.update(round.to_le_bytes());
        state.copy_from_slice(&next.finalize());
    }
    state
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]
mod tests {
    use kotev_crypto::entropy::SeededEntropy;

    use super::*;
    use crate::secrets::MemorySecretStore;

    #[test]
    fn fr_74_passcode_locks_on_idle_timeout_resets_on_touch_and_unlocks_only_with_matching_code() {
        let secrets = MemorySecretStore::default();
        let start = UtcMillis::new(1_800_000_000_000).unwrap();
        let entropy = SeededEntropy::new(7);
        configure_passcode(&secrets, "kotev-pilot-2026", 10, &entropy).unwrap();
        assert!(verify_passcode(&secrets, "kotev-pilot-2026", start, &entropy).unwrap());
        assert!(!verify_passcode(&secrets, "wrong-code", start, &entropy).unwrap());

        let mut state = AppLockState::load(&secrets, start).unwrap();
        assert!(state.status(start).locked);
        state.unlock(start);
        let at_five = UtcMillis::new(start.get() + 5 * 60_000).unwrap();
        assert!(!state.status(at_five).locked);
        state.touch(at_five);
        let at_twelve = UtcMillis::new(start.get() + 12 * 60_000).unwrap();
        assert!(!state.status(at_twelve).locked, "activity touch resets idle timer");
        let at_sixteen = UtcMillis::new(start.get() + 16 * 60_000).unwrap();
        assert!(state.status(at_sixteen).locked);
    }

    #[test]
    fn fr_74_preserves_spaces_rejects_short_codes_and_enforces_persistent_exponential_lockout() {
        let secrets = MemorySecretStore::default();
        let now = UtcMillis::new(1_800_000_000_000).unwrap();
        let entropy = SeededEntropy::new(11);
        assert!(configure_passcode(&secrets, "12345678901234", 15, &entropy).is_err());
        assert!(configure_passcode(&secrets, "passwordpassword", 15, &entropy).is_err());

        configure_passcode(&secrets, "  alpha beta xx  ", 15, &entropy).unwrap();
        assert!(verify_passcode(&secrets, "  alpha beta xx  ", now, &entropy).unwrap());
        assert!(!verify_passcode(&secrets, "alpha beta xx", now, &entropy).unwrap());

        for _ in 0..4 {
            assert!(!verify_passcode(&secrets, "wrong-guess", now, &entropy).unwrap());
        }
        let err = verify_passcode(&secrets, "  alpha beta xx  ", now, &entropy).unwrap_err();
        assert_eq!(err.kind, PortErrorKind::Denied);

        let after_backoff = UtcMillis::new(now.get() + 31_000).unwrap();
        assert!(verify_passcode(&secrets, "  alpha beta xx  ", after_backoff, &entropy).unwrap());
        assert_eq!(load_config(&secrets).unwrap().unwrap().failed_attempts, 0);
    }

    #[test]
    fn fr_74_upgrades_legacy_v1_sha256_record_to_v2_argon2id_on_unlock() {
        let secrets = MemorySecretStore::default();
        let now = UtcMillis::new(1_800_000_000_000).unwrap();
        let entropy = SeededEntropy::new(19);
        let salt = [0x42u8; 16];
        let digest = stretch_legacy_sha256(&salt, b"legacy-2026!");
        let legacy = serde_json::json!({
            "salt_hex": hex::encode(salt),
            "digest_hex": hex::encode(*digest),
            "timeout_minutes": 15
        });
        secrets.store(SecretName::AppLock, &serde_json::to_vec(&legacy).unwrap()).unwrap();
        assert!(verify_passcode(&secrets, "  legacy-2026!  ", now, &entropy).unwrap());
        let upgraded = load_config(&secrets).unwrap().unwrap();
        assert_eq!(upgraded.v, CURRENT_VERSION);
        assert_eq!(upgraded.memory_kib, Some(ARGON2_MEMORY_KIB));
        assert!(verify_passcode(&secrets, "legacy-2026!", now, &entropy).unwrap());
        assert!(!verify_passcode(&secrets, "  legacy-2026!  ", now, &entropy).unwrap());
    }

    #[test]
    fn fr_74_a_stored_record_below_the_argon2_floor_is_refused() {
        let secrets = MemorySecretStore::default();
        let now = UtcMillis::new(1_800_000_000_000).unwrap();
        let entropy = SeededEntropy::new(23);
        configure_passcode(&secrets, "kotev-pilot-2026", 10, &entropy).unwrap();
        let mut stored = load_config(&secrets).unwrap().unwrap();
        stored.memory_kib = Some(8_192);
        save_config(&secrets, &stored).unwrap();
        let err = verify_passcode(&secrets, "kotev-pilot-2026", now, &entropy).unwrap_err();
        assert_eq!(err.kind, PortErrorKind::Corrupt);
    }
}
