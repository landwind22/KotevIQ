//! The Linux secret store (ADR-0020): the freedesktop Secret Service on the session bus, such
//! as GNOME Keyring. Each test files its secrets under its own temporary data folder, so it
//! never touches the keys of the app installed on the same account, and deletes them after.
#![cfg(all(target_os = "linux", feature = "shell"))]
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

use std::path::Path;
use std::sync::Arc;

use kotev_desktop::secrets::{SecretName, SecretStore, os_secret_store};
use kotev_desktop::{App, Config};

const NAMES: [SecretName; 4] =
    [SecretName::StoreKey, SecretName::DeviceIdentity, SecretName::OwnHistory, SecretName::AppLock];

/// Deletes the folder's secrets when the test ends, failed or not.
struct Forget(Arc<dyn SecretStore>);

impl Drop for Forget {
    fn drop(&mut self) {
        for name in NAMES {
            let _ = self.0.delete(name);
        }
    }
}

fn secret_service(data_dir: &Path) -> Forget {
    Forget(os_secret_store(data_dir).expect("a Secret Service answers on the session bus"))
}

/// Every regular file under `dir`, at any depth.
fn files(dir: &Path) -> Vec<std::path::PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    entries
        .map(|entry| entry.unwrap().path())
        .flat_map(|path| if path.is_dir() { files(&path) } else { vec![path] })
        .collect()
}

#[test]
#[ignore = "needs a Secret Service on the session bus, as a GNOME or KDE session has"]
fn adr_0020_the_secret_service_stores_loads_replaces_and_deletes_each_secret() {
    let root = tempfile::tempdir().unwrap();
    let data_dir = root.path().join("data");
    let store = secret_service(&data_dir);
    let other_folder = secret_service(&root.path().join("other"));
    for (n, name) in (1u8..).zip(NAMES) {
        assert_eq!(store.0.load(name).unwrap(), None, "{name:?}: nothing stored yet");
        store.0.store(name, &[n; 80]).unwrap();
        store.0.store(name, &[n + 10; 80]).unwrap();
        let reopened = os_secret_store(&data_dir).unwrap();
        assert_eq!(reopened.load(name).unwrap().unwrap().as_slice(), &[n + 10; 80], "{name:?}: replaced, and kept");
        assert_eq!(other_folder.0.load(name).unwrap(), None, "{name:?}: another data folder has its own secrets");
        store.0.delete(name).unwrap();
        assert_eq!(store.0.load(name).unwrap(), None, "{name:?}: deleted");
        store.0.delete(name).unwrap();
    }
    assert!(!data_dir.exists(), "the store wrote nothing in the data folder");
}

#[test]
#[ignore = "needs a Secret Service on the session bus, as a GNOME or KDE session has"]
fn adr_0020_on_linux_the_app_starts_with_its_keys_in_the_secret_service_and_none_in_a_file() {
    let root = tempfile::tempdir().unwrap();
    let config = Config { data_dir: root.path().join("data"), workpack_dir: root.path().to_path_buf() };
    let store = secret_service(&config.data_dir);
    let device_id = App::start(&config).unwrap().device_id();
    let key = store.0.load(SecretName::StoreKey).unwrap().expect("the first run made the store key");
    let identity = store.0.load(SecretName::DeviceIdentity).unwrap().expect("and the device identity");
    assert_eq!(App::start(&config).unwrap().device_id(), device_id, "a restart loads the same identity");

    let written = files(&config.data_dir);
    assert_ne!(written.len(), 0, "the store file is there to search");
    for path in written {
        let bytes = std::fs::read(&path).unwrap();
        for (what, secret) in [("store key", &key[..]), ("device identity", &identity[16..])] {
            assert!(!bytes.windows(secret.len()).any(|w| w == secret), "the {what} is in {}", path.display());
        }
    }
}
