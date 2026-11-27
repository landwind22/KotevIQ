//! How the app gets its two secrets (ADR-0020, ADR-0023): from the operating system only,
//! made on the first run and loaded on every later one.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::sync::Arc;

use common::Pc;
use kotev_app::ports::{PortError, PortErrorKind};
use kotev_desktop::secrets::{MemorySecretStore, SecretName};
use kotev_desktop::{App, Platform, StartError};
use kotev_domain::org::Role;
use kotev_testkit::fixtures::id;

#[cfg(not(any(windows, target_os = "macos")))]
#[test]
fn adr_0020_without_an_os_secret_store_the_app_refuses_to_start_and_writes_nothing() {
    let root = tempfile::tempdir().unwrap();
    let config = kotev_desktop::Config { data_dir: root.path().join("data"), workpack_dir: root.path().to_path_buf() };
    assert_eq!(App::start(&config).err(), Some(StartError::NoSecretStore));
    assert_eq!(Platform::os(&config.data_dir).err(), Some(StartError::NoSecretStore));
    assert!(!config.data_dir.exists(), "no key, store or file was written as a fallback");
}

#[test]
fn adr_0020_the_first_run_makes_both_secrets_and_a_restart_loads_the_same_ones() {
    let root = tempfile::tempdir().unwrap();
    let mut pc = Pc::new(root.path(), "pc", id(1), Role::Authority, root.path(), 1);
    let first = (pc.app().device_id(), pc.app().fingerprint_code().unwrap());
    let platform = pc.platform();
    let key = platform.secrets.load(SecretName::StoreKey).unwrap().unwrap();
    let identity = platform.secrets.load(SecretName::DeviceIdentity).unwrap().unwrap();
    assert_eq!((key.len(), identity.len()), (32, 80));
    pc.restart();
    assert_eq!((pc.app().device_id(), pc.app().fingerprint_code().unwrap()), first);
    assert_eq!(
        pc.platform().secrets.load(SecretName::StoreKey).unwrap().unwrap(),
        key,
        "the key is loaded, not remade"
    );
}

#[test]
fn adr_0020_a_store_the_stored_key_does_not_open_is_refused_and_left_as_it_was() {
    let root = tempfile::tempdir().unwrap();
    let mut pc = Pc::new(root.path(), "pc", id(1), Role::Authority, root.path(), 1);
    let config = pc.config();
    let lost_keystore = Platform { secrets: Arc::new(MemorySecretStore::default()), ..pc.platform() };
    let denied = PortError::new(PortErrorKind::Denied, "the store key does not open the file");
    assert_eq!(App::open(&config, lost_keystore).err(), Some(StartError::Port(denied)));
    pc.app = None;
    assert!(App::open(&config, pc.platform()).is_ok(), "the store still opens with its own key");
}

#[test]
fn a_stored_secret_of_the_wrong_shape_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let pc = Pc::new(root.path(), "pc", id(1), Role::Authority, root.path(), 1);
    let platform = pc.platform();
    platform.secrets.store(SecretName::DeviceIdentity, &[7; 79]).unwrap();
    assert_eq!(App::open(&pc.config(), platform).err(), Some(StartError::Port(kotev_desktop::app::SECRET_CORRUPT)));
}
