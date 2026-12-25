//! Where this PC keeps its long-lived secrets: store key, device identity, passcode lock, and
//! optional Mode B API key (ADR-0020, ADR-0023, FR-102). Only the operating system protects them.
//! There is no file fallback: where the operating system has no store the product supports, or it
//! does not answer, the app does not start.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use zeroize::Zeroizing;

#[cfg(target_os = "macos")]
mod keychain;
#[cfg(all(target_os = "linux", feature = "shell"))]
mod secret_service;
#[cfg(windows)]
mod windows_dpapi;

/// The secrets the app keeps. Names are fixed, so no secret is ever filed under user text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SecretName {
    /// The 32-byte raw key of the `SQLCipher` store.
    StoreKey,
    /// This PC's device ID (16 bytes) followed by the 64 secret bytes of its identity.
    DeviceIdentity,
    /// For each Work Pack, its ID and the last of this PC's own events a listing showed, 64
    /// bytes a pair. Not a secret, but kept here so that a restore of the data folder does not
    /// roll it back, except on Windows, where `DpapiStore` writes its DPAPI blob into that folder
    /// (ADR-0043).
    OwnHistory,
    /// Salted KDF digest and idle timeout for this PC's local application passcode lock (FR-74).
    AppLock,
    /// Bearer API key for the verified Mode B online drafting provider (FR-72, FR-102).
    ModeBApiKey,
    /// SMTP, ntfy and SMS gateway passwords for reminder routes. Never returned to the window.
    NotificationSecrets,
}

impl SecretName {
    /// The name the operating system files the secret under.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::StoreKey => "store-key",
            Self::DeviceIdentity => "device-identity",
            Self::OwnHistory => "own-history",
            Self::AppLock => "app-lock",
            Self::ModeBApiKey => "mode-b-api-key",
            Self::NotificationSecrets => "notification-secrets",
        }
    }
}

/// Store, load and delete a named secret.
pub trait SecretStore: Send + Sync {
    /// Stores the secret, replacing one of the same name.
    fn store(&self, name: SecretName, secret: &[u8]) -> PortResult<()>;
    /// `None` when no secret of that name is stored.
    fn load(&self, name: SecretName) -> PortResult<Option<Zeroizing<Vec<u8>>>>;
    /// Deleting a secret that is not there succeeds, so a retry is safe.
    fn delete(&self, name: SecretName) -> PortResult<()>;
}

/// The operating system refused to protect or unprotect a secret.
pub const SECRET_STORE_FAILED: PortError = PortError::new(PortErrorKind::Denied, "os secret store");

/// The secret store of the operating system this build runs on: DPAPI on Windows, the login
/// Keychain on macOS, and on Linux the Secret Service, in shell builds and when it answers on
/// the session bus. `None` everywhere else, and then the app refuses to start.
#[cfg(windows)]
pub fn os_secret_store(data_dir: &Path) -> Option<Arc<dyn SecretStore>> {
    Some(Arc::new(windows_dpapi::DpapiStore::new(data_dir)))
}

/// The secret store of the operating system this build runs on: DPAPI on Windows, the login
/// Keychain on macOS, and on Linux the Secret Service, in shell builds and when it answers on
/// the session bus. `None` everywhere else, and then the app refuses to start.
#[cfg(target_os = "macos")]
pub fn os_secret_store(data_dir: &Path) -> Option<Arc<dyn SecretStore>> {
    Some(Arc::new(keychain::KeychainStore::new(data_dir)))
}

/// The secret store of the operating system this build runs on: DPAPI on Windows, the login
/// Keychain on macOS, and on Linux the Secret Service, in shell builds and when it answers on
/// the session bus. `None` everywhere else, and then the app refuses to start.
#[cfg(all(target_os = "linux", feature = "shell"))]
pub fn os_secret_store(data_dir: &Path) -> Option<Arc<dyn SecretStore>> {
    Some(Arc::new(secret_service::SecretServiceStore::connect(data_dir)?))
}

/// The secret store of the operating system this build runs on: DPAPI on Windows, the login
/// Keychain on macOS, and on Linux the Secret Service, in shell builds and when it answers on
/// the session bus. `None` everywhere else, and then the app refuses to start.
#[cfg(not(any(windows, target_os = "macos", all(target_os = "linux", feature = "shell"))))]
pub fn os_secret_store(_data_dir: &Path) -> Option<Arc<dyn SecretStore>> {
    None
}

/// Secrets in memory, for tests. They are gone when the process ends.
#[derive(Debug, Default)]
pub struct MemorySecretStore(Mutex<BTreeMap<SecretName, Zeroizing<Vec<u8>>>>);

const POISONED: PortError = PortError::new(PortErrorKind::Unavailable, "secret store lock poisoned");

impl SecretStore for MemorySecretStore {
    fn store(&self, name: SecretName, secret: &[u8]) -> PortResult<()> {
        self.0.lock().map_err(|_| POISONED)?.insert(name, Zeroizing::new(secret.to_vec()));
        Ok(())
    }

    fn load(&self, name: SecretName) -> PortResult<Option<Zeroizing<Vec<u8>>>> {
        Ok(self.0.lock().map_err(|_| POISONED)?.get(&name).cloned())
    }

    fn delete(&self, name: SecretName) -> PortResult<()> {
        self.0.lock().map_err(|_| POISONED)?.remove(&name);
        Ok(())
    }
}
