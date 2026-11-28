//! The freedesktop Secret Service on the session bus, which GNOME Keyring and `KWallet`
//! provide. Each secret is an item in the default collection, the login keyring the desktop
//! unlocks at login, and never in the `session` collection, which forgets at logout.
//!
//! The session is `Plain`, so the secret crosses the bus unencrypted. The bus is this user's
//! own socket, and any program of this user may ask the keyring for the item anyway, which
//! ADR-0020 accepts for DPAPI too, so encrypting that hop would protect nothing more.

use std::collections::HashMap;
use std::path::Path;

use dbus_secret_service::{Collection, EncryptionType, Error, Item, SecretService};
use kotev_app::ports::PortResult;
use zeroize::Zeroizing;

use super::{SECRET_STORE_FAILED, SecretName, SecretStore};

pub(super) struct SecretServiceStore {
    /// Items are filed under the data folder as well as the name, as DPAPI's blobs live in it,
    /// so two data folders, a test's among them, never share or overwrite a key.
    data_folder: String,
}

impl SecretServiceStore {
    /// `None` when no Secret Service answers on the session bus.
    pub(super) fn connect(data_dir: &Path) -> Option<Self> {
        SecretService::connect(EncryptionType::Plain).ok()?;
        Some(Self { data_folder: data_dir.to_string_lossy().into_owned() })
    }

    fn attributes(&self, name: SecretName) -> HashMap<&str, &str> {
        HashMap::from([
            ("application", "KotevIQ"),
            ("data-folder", self.data_folder.as_str()),
            ("secret", name.as_str()),
        ])
    }
}

/// Runs `op` on the unlocked login keyring over a new connection, so a keyring daemon that
/// restarted is found again. A locked keyring asks the user to unlock it, and the call waits.
// shortcut: the crate gives each call 2 s, and a keyring busy rewriting its file can take longer,
// which fails that start and a restart tries again; retry the call once if users meet it.
fn in_keyring<T>(op: impl FnOnce(&Collection<'_>) -> Result<T, Error>) -> PortResult<T> {
    let service = SecretService::connect(EncryptionType::Plain).map_err(|_| SECRET_STORE_FAILED)?;
    let keyring = service.get_default_collection().map_err(|_| SECRET_STORE_FAILED)?;
    keyring.ensure_unlocked().and_then(|()| op(&keyring)).map_err(|_| SECRET_STORE_FAILED)
}

impl SecretStore for SecretServiceStore {
    fn store(&self, name: SecretName, secret: &[u8]) -> PortResult<()> {
        let label = format!("KotevIQ {}", name.as_str());
        in_keyring(|keyring| {
            keyring.create_item(&label, self.attributes(name), secret, true, "application/octet-stream").map(drop)
        })
    }

    fn load(&self, name: SecretName) -> PortResult<Option<Zeroizing<Vec<u8>>>> {
        in_keyring(|keyring| keyring.search_items(self.attributes(name))?.first().map(Item::get_secret).transpose())
            .map(|secret| secret.map(Zeroizing::new))
    }

    fn delete(&self, name: SecretName) -> PortResult<()> {
        in_keyring(|keyring| keyring.search_items(self.attributes(name))?.iter().try_for_each(Item::delete))
    }
}
