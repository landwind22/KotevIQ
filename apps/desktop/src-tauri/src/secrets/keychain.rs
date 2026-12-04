//! The macOS login Keychain. Each secret is a generic password item of the service
//! `KotevIQ`, readable by this signed app without a prompt. Its account adds the data folder, so
//! two data folders never share a key, an identity or an own-history record.

use std::path::Path;

use kotev_app::ports::PortResult;
use security_framework::passwords::{delete_generic_password, get_generic_password, set_generic_password};
use zeroize::Zeroizing;

use super::{SECRET_STORE_FAILED, SecretName, SecretStore};

const SERVICE: &str = "KotevIQ";
/// `errSecItemNotFound` from Security.framework's SecBase.h.
const ITEM_NOT_FOUND: i32 = -25_300;

pub(super) struct KeychainStore {
    data_folder: String,
}

impl KeychainStore {
    pub(super) fn new(data_dir: &Path) -> Self {
        Self { data_folder: data_dir.to_string_lossy().into_owned() }
    }

    fn account(&self, name: SecretName) -> String {
        format!("{} {}", name.as_str(), self.data_folder)
    }
}

impl SecretStore for KeychainStore {
    fn store(&self, name: SecretName, secret: &[u8]) -> PortResult<()> {
        set_generic_password(SERVICE, &self.account(name), secret).map_err(|_| SECRET_STORE_FAILED)
    }

    fn load(&self, name: SecretName) -> PortResult<Option<Zeroizing<Vec<u8>>>> {
        match get_generic_password(SERVICE, &self.account(name)) {
            Ok(secret) => Ok(Some(Zeroizing::new(secret))),
            Err(e) if e.code() == ITEM_NOT_FOUND => Ok(None),
            Err(_) => Err(SECRET_STORE_FAILED),
        }
    }

    fn delete(&self, name: SecretName) -> PortResult<()> {
        match delete_generic_password(SERVICE, &self.account(name)) {
            Err(e) if e.code() != ITEM_NOT_FOUND => Err(SECRET_STORE_FAILED),
            _ => Ok(()),
        }
    }
}
