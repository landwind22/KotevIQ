//! Local application passcode lock with automatic idle timeout (FR-74).
//!
//! Stores a salted iterated SHA-256 digest in the OS [`SecretStore`] under [`SecretName::AppLock`].
//! Passcode verification runs in constant time via `subtle::ConstantTimeEq` and wipes intermediate buffers.

use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use kotev_crypto::Entropy;
use kotev_domain::time::UtcMillis;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use subtle::ConstantTimeEq as _;
use zeroize::Zeroizing;

use crate::secrets::{SecretName, SecretStore};

const MIN_PASSCODE_LEN: usize = 6;
const MAX_PASSCODE_LEN: usize = 128;
const KDF_ROUNDS: u32 = 200_000;
const DOMAIN_TAG: &[u8] = b"KotevIQ/app-lock/v1";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredPasscode {
    salt_hex: String,
    digest_hex: String,
    timeout_minutes: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppLockStatus {
    pub configured: bool,
    pub locked: bool,
    pub timeout_minutes: u32,
}

const DEFAULT_TIMEOUT_MINUTES: u32 = 15;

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
    let trimmed = passcode.trim();
    if !(MIN_PASSCODE_LEN..=MAX_PASSCODE_LEN).contains(&trimmed.chars().count()) {
        return Err(PortError::new(PortErrorKind::Invalid, "passcode must be 6 to 128 characters"));
    }
    let timeout = timeout_minutes.clamp(1, 240);
    let mut salt = [0u8; 16];
    entropy.fill(&mut salt)?;
    let digest = stretch_passcode(&salt, trimmed.as_bytes());
    let stored =
        StoredPasscode { salt_hex: hex::encode(salt), digest_hex: hex::encode(*digest), timeout_minutes: timeout };
    let json = Zeroizing::new(
        serde_json::to_vec(&stored)
            .map_err(|_| PortError::new(PortErrorKind::Invalid, "app lock could not be encoded"))?,
    );
    secrets.store(SecretName::AppLock, &json)?;
    Ok(timeout)
}

pub fn verify_passcode(secrets: &dyn SecretStore, passcode: &str) -> PortResult<bool> {
    let Some(stored) = load_config(secrets)? else {
        return Ok(true);
    };
    let salt = hex::decode(&stored.salt_hex).map_err(|_| PortError::new(PortErrorKind::Corrupt, "app lock salt"))?;
    let expected =
        hex::decode(&stored.digest_hex).map_err(|_| PortError::new(PortErrorKind::Corrupt, "app lock digest"))?;
    if salt.len() != 16 || expected.len() != 32 {
        return Err(PortError::new(PortErrorKind::Corrupt, "app lock shape"));
    }
    let actual = stretch_passcode(&salt, passcode.trim().as_bytes());
    Ok(bool::from(expected.as_slice().ct_eq(actual.as_slice())))
}

fn load_config(secrets: &dyn SecretStore) -> PortResult<Option<StoredPasscode>> {
    let Some(bytes) = secrets.load(SecretName::AppLock)? else {
        return Ok(None);
    };
    serde_json::from_slice(&bytes).map(Some).map_err(|_| PortError::new(PortErrorKind::Corrupt, "app lock json"))
}

fn stretch_passcode(salt: &[u8], passcode: &[u8]) -> Zeroizing<[u8; 32]> {
    let mut state = Zeroizing::new([0u8; 32]);
    let mut hasher = Sha256::new();
    hasher.update(DOMAIN_TAG);
    hasher.update(salt);
    hasher.update(passcode);
    state.copy_from_slice(&hasher.finalize());
    for round in 0..KDF_ROUNDS {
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
        configure_passcode(&secrets, "kotev-2026!", 10, &entropy).unwrap();
        assert!(verify_passcode(&secrets, "kotev-2026!").unwrap());
        assert!(!verify_passcode(&secrets, "wrong-code").unwrap());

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
}
