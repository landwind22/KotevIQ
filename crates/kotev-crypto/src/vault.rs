//! Where this PC keeps its content keys, and how a tender is destroyed.
//!
//! A Work Pack is deleted by deleting its keys (crypto-shredding, UC-12 and FR-88). The
//! ciphertext may stay in a shared folder or on a server for ever. Once no vault holds the
//! key, nobody can read it.

use std::collections::BTreeMap;
use std::sync::Mutex;

use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use kotev_domain::ids::WorkpackId;

use crate::content_key::{ContentKey, ContentKeyId};

/// A different key is already stored under this Work Pack and epoch.
pub const KEY_CONFLICT: PortError = PortError::new(PortErrorKind::Conflict, "content key already stored");
/// The vault cannot be reached now.
pub const VAULT_UNAVAILABLE: PortError = PortError::new(PortErrorKind::Unavailable, "key vault");
/// The vault holds something that is not a content key.
pub const VAULT_CORRUPT: PortError = PortError::new(PortErrorKind::Corrupt, "key vault entry");

/// Storage for content keys, addressed by Work Pack and epoch.
///
/// This crate ships only the in-memory vault. The vault that lasts is `kotev_store::Store`,
/// a table in the encrypted local store. An implementation turns a key into bytes and back
/// with [`ContentKey::to_keystore_bytes`] and [`ContentKey::from_keystore_bytes`], and must
/// keep the rules documented on the methods below.
pub trait KeyVault: Send + Sync {
    /// Stores a key. Storing the same key again succeeds. A different key under the same
    /// Work Pack and epoch is refused, because overwriting would make that epoch unreadable.
    fn store(&self, key: &ContentKey) -> PortResult<()>;

    /// `None` when this PC does not hold the key: it was never shared with it, or it was shredded.
    fn load(&self, id: ContentKeyId) -> PortResult<Option<ContentKey>>;

    /// Deletes one key, so that its bytes cannot be read back from the vault's storage.
    /// Deleting a key that is not there succeeds, so a retry is safe.
    fn delete(&self, id: ContentKeyId) -> PortResult<()>;

    /// Destroys a tender: deletes the key of every epoch up to `latest_epoch`, the tender's
    /// current `key_epoch`. Safe to run again after a crash part of the way through.
    fn shred(&self, workpack_id: WorkpackId, latest_epoch: u32) -> PortResult<()> {
        (0..=latest_epoch).try_for_each(|epoch| self.delete(ContentKeyId { workpack_id, epoch }))
    }
}

/// A vault in memory, for tests and for a PC before its keystore is unlocked.
#[derive(Debug, Default)]
pub struct MemoryKeyVault(Mutex<BTreeMap<ContentKeyId, ContentKey>>);

impl MemoryKeyVault {
    /// An empty vault.
    pub fn new() -> Self {
        Self::default()
    }
}

impl KeyVault for MemoryKeyVault {
    fn store(&self, key: &ContentKey) -> PortResult<()> {
        let mut keys = self.0.lock().map_err(|_| VAULT_UNAVAILABLE)?;
        match keys.get(&key.id()) {
            Some(held) if held.same_as(key) => Ok(()),
            Some(_) => Err(KEY_CONFLICT),
            None => {
                keys.insert(key.id(), key.duplicate());
                Ok(())
            }
        }
    }

    fn load(&self, id: ContentKeyId) -> PortResult<Option<ContentKey>> {
        Ok(self.0.lock().map_err(|_| VAULT_UNAVAILABLE)?.get(&id).map(ContentKey::duplicate))
    }

    fn delete(&self, id: ContentKeyId) -> PortResult<()> {
        self.0.lock().map_err(|_| VAULT_UNAVAILABLE)?.remove(&id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use kotev_testkit::fixtures::workpack;

    use super::*;
    use crate::entropy::SeededEntropy;

    fn key(n: u64, epoch: u32, entropy: &SeededEntropy) -> ContentKey {
        ContentKey::generate(ContentKeyId { workpack_id: workpack(n), epoch }, entropy).unwrap()
    }

    #[test]
    fn a_stored_key_loads_back_as_the_same_key() {
        let entropy = SeededEntropy::new(30);
        let (vault, key) = (MemoryKeyVault::new(), key(50, 1, &entropy));
        vault.store(&key).unwrap();

        assert!(vault.load(key.id()).unwrap().is_some_and(|loaded| loaded.same_as(&key)));
        assert!(vault.load(ContentKeyId { workpack_id: workpack(50), epoch: 2 }).unwrap().is_none());
        assert!(vault.load(ContentKeyId { workpack_id: workpack(51), epoch: 1 }).unwrap().is_none());
    }

    #[test]
    fn storing_the_same_key_twice_succeeds_and_a_different_key_is_refused() {
        let entropy = SeededEntropy::new(31);
        let (vault, first, second) = (MemoryKeyVault::new(), key(50, 1, &entropy), key(50, 1, &entropy));
        vault.store(&first).unwrap();

        assert_eq!(vault.store(&first), Ok(()));
        assert_eq!(vault.store(&second), Err(KEY_CONFLICT));
        assert!(vault.load(first.id()).unwrap().is_some_and(|held| held.same_as(&first)));
    }

    #[test]
    fn uc_12_shredding_deletes_every_epoch_of_one_tender_and_nothing_else() {
        let entropy = SeededEntropy::new(32);
        let vault = MemoryKeyVault::new();
        let (first, second, other) = (key(50, 1, &entropy), key(50, 2, &entropy), key(51, 1, &entropy));
        for key in [&first, &second, &other] {
            vault.store(key).unwrap();
        }

        vault.shred(workpack(50), 2).unwrap();

        assert!(vault.load(first.id()).unwrap().is_none());
        assert!(vault.load(second.id()).unwrap().is_none());
        assert!(vault.load(other.id()).unwrap().is_some());
        assert_eq!(vault.shred(workpack(50), 2), Ok(()), "a second run after a crash is safe");
    }
}
