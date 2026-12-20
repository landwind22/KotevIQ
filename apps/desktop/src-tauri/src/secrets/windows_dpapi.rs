//! DPAPI in the current user's scope, through the `WinRT` data protection API. Its descriptor
//! `LOCAL=user` binds the blob to this Windows user on this PC, and the projection is safe
//! Rust, so the workspace ban on `unsafe` holds here too. The protected blob lives in the
//! app-data folder; without the user's logon secrets it does not open.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use kotev_app::ports::PortResult;
use windows::Security::Cryptography::CryptographicBuffer;
use windows::Security::Cryptography::DataProtection::DataProtectionProvider;
use windows::Storage::Streams::IBuffer;
use windows::core::{Array, HSTRING};
use zeroize::{Zeroize as _, Zeroizing};

use super::{SECRET_STORE_FAILED, SecretName, SecretStore};
use crate::files::write_atomically;

/// A blob larger than this is not one this app wrote.
const MAX_BLOB_BYTES: u64 = 64 * 1024;

pub(super) struct DpapiStore {
    dir: PathBuf,
}

impl DpapiStore {
    pub(super) fn new(data_dir: &Path) -> Self {
        Self { dir: data_dir.join("secrets") }
    }

    fn path(&self, name: SecretName) -> PathBuf {
        self.dir.join(format!("{}.dpapi", name.as_str()))
    }
}

fn bytes_of(buffer: &IBuffer) -> PortResult<Zeroizing<Vec<u8>>> {
    let mut array = Array::<u8>::new();
    CryptographicBuffer::CopyToByteArray(buffer, &mut array).map_err(|_| SECRET_STORE_FAILED)?;
    let out = Zeroizing::new(array.to_vec());
    (*array).zeroize();
    Ok(out)
}

impl SecretStore for DpapiStore {
    fn store(&self, name: SecretName, secret: &[u8]) -> PortResult<()> {
        let provider = DataProtectionProvider::CreateOverloadExplicit(&HSTRING::from("LOCAL=user"))
            .map_err(|_| SECRET_STORE_FAILED)?;
        let plain = CryptographicBuffer::CreateFromByteArray(secret).map_err(|_| SECRET_STORE_FAILED)?;
        let sealed = provider.ProtectAsync(&plain).and_then(|op| op.join()).map_err(|_| SECRET_STORE_FAILED)?;
        fs::create_dir_all(&self.dir).map_err(|_| SECRET_STORE_FAILED)?;
        write_atomically(&self.path(name), &bytes_of(&sealed)?).map_err(|_| SECRET_STORE_FAILED)
    }

    fn load(&self, name: SecretName) -> PortResult<Option<Zeroizing<Vec<u8>>>> {
        let path = self.path(name);
        match fs::metadata(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(SECRET_STORE_FAILED),
            Ok(meta) if !meta.is_file() || meta.len() > MAX_BLOB_BYTES => return Err(SECRET_STORE_FAILED),
            Ok(_) => {}
        }
        let blob = fs::read(&path).map_err(|_| SECRET_STORE_FAILED)?;
        // Unprotecting reads the descriptor from the blob itself.
        let provider = DataProtectionProvider::new().map_err(|_| SECRET_STORE_FAILED)?;
        let sealed = CryptographicBuffer::CreateFromByteArray(&blob).map_err(|_| SECRET_STORE_FAILED)?;
        let plain = provider.UnprotectAsync(&sealed).and_then(|op| op.join()).map_err(|_| SECRET_STORE_FAILED)?;
        bytes_of(&plain).map(Some)
    }

    fn delete(&self, name: SecretName) -> PortResult<()> {
        match fs::remove_file(self.path(name)) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(SECRET_STORE_FAILED),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]
mod tests {
    use super::*;

    #[test]
    fn dpapi_roundtrips_and_deletes_a_secret_on_windows() {
        let dir = tempfile::tempdir().unwrap();
        let store = DpapiStore::new(dir.path());
        assert!(store.load(SecretName::StoreKey).unwrap().is_none());
        let secret = b"koteviq-dpapi-roundtrip-key-material-32b";
        store.store(SecretName::StoreKey, secret).unwrap();
        let loaded = store.load(SecretName::StoreKey).unwrap().unwrap();
        assert_eq!(loaded.as_slice(), secret);
        store.delete(SecretName::StoreKey).unwrap();
        assert!(store.load(SecretName::StoreKey).unwrap().is_none());
    }
}
