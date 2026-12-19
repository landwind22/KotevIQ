//! Decentralized blob storage for the hosted Work Pack API via the Sia SDK architecture
//! (ADR-0056).
//!
//! `workpack-api` keeps per-device Ed25519 authentication, immutability (`409 Conflict`),
//! epoch-aware key-grant rules, recipient-only `set_aside`, and the monotonic `stored_at` index,
//! while delegating encrypted blob durability to a [`SiaBlobClient`]. Production deployments run
//! against a self-hosted, geo-pinned `indexd` (via `sia_storage` once its upstream supply-chain
//! blockers resolve, or via Sia's `S3d` gateway); tests and offline simulations use
//! [`InMemorySiaClient`].

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use kotev_crypto::digest;
use kotev_domain::ids::WorkpackId;
use kotev_domain::tender::Sha256Hex;
use serde::{Deserialize, Serialize};

use crate::store::{IndexEntry, ObjectName, Put, Store, StoreError, next_stored_at};

const INDEX_FILE: &str = "sia-index.json";
const INDEX_TMP: &str = "sia-index.json.tmp";

/// Configuration for Sia erasure coding and packed-slab batching (`upload_packed`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiaConfig {
    /// Minimum data shards required to reconstruct a slab (e.g. 10 in Sia's 10-of-30 default).
    pub data_shards: u8,
    /// Parity shards providing fault tolerance across independent `hostd` nodes (e.g. 20).
    pub parity_shards: u8,
    /// Sector/slab packing target in bytes for batching small Work Pack events (default 4 MiB).
    pub packed_slab_bytes: u64,
}

impl Default for SiaConfig {
    fn default() -> Self {
        Self { data_shards: 10, parity_shards: 20, packed_slab_bytes: 4 * 1024 * 1024 }
    }
}

/// An opaque reference to a pinned object on a Sia `indexd` instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiaObjectRef {
    /// The indexer object identifier (`Hash256`, hex-encoded). Unique per upload.
    pub id: Sha256Hex,
    /// Exact ciphertext payload length in bytes.
    pub size: u64,
    /// SHA-256 of the ciphertext bytes, re-checked on every download.
    pub content_sha256: Sha256Hex,
    /// Serialised indexer object metadata (slabs and encryption descriptor for `sia_storage`).
    pub descriptor: Vec<u8>,
}

/// Summary metrics reported by [`InMemorySiaClient`] for simulations and tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SiaStats {
    pub pinned_objects: usize,
    pub total_bytes: u64,
    pub uploads: u64,
    pub downloads: u64,
    pub unpins: u64,
    pub estimated_slabs: u64,
}

/// Low-level Sia blob client seam implemented by a `sia_storage::Sdk` adapter or by
/// [`InMemorySiaClient`] for deterministic offline tests and simulations.
pub trait SiaBlobClient: Send + Sync + fmt::Debug {
    /// Uploads encrypted Work Pack bytes, erasure-codes/packs them, pins the object on `indexd`,
    /// and returns its reference.
    fn upload_and_pin(&self, bytes: &[u8]) -> Result<SiaObjectRef, StoreError>;
    /// Downloads the pinned object's bytes from Sia hosts.
    fn download(&self, object: &SiaObjectRef) -> Result<Vec<u8>, StoreError>;
    /// Unpins/deletes an object record from `indexd`. Deleting a missing object is idempotent.
    fn delete(&self, object: &SiaObjectRef) -> Result<(), StoreError>;
}

/// Deterministic offline Sia `indexd` + packed-slab simulator for tests and local simulations.
#[derive(Debug)]
pub struct InMemorySiaClient {
    inner: Mutex<SimState>,
}

#[derive(Debug)]
struct SimState {
    config: SiaConfig,
    blobs: HashMap<Sha256Hex, (SiaObjectRef, Vec<u8>)>,
    uploads: u64,
    downloads: u64,
    unpins: u64,
    next_nonce: u64,
    fail_upload: Option<ErrorKind>,
}

impl InMemorySiaClient {
    /// Creates an empty offline Sia `indexd` simulator with the given erasure/slab config.
    pub fn new(config: SiaConfig) -> Self {
        Self {
            inner: Mutex::new(SimState {
                config,
                blobs: HashMap::new(),
                uploads: 0,
                downloads: 0,
                unpins: 0,
                next_nonce: 0,
                fail_upload: None,
            }),
        }
    }

    /// Returns current pin, transfer, and packed-slab counts.
    pub fn stats(&self) -> SiaStats {
        let guard = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let total_bytes: u64 = guard.blobs.values().map(|(r, _)| r.size).sum();
        let slab_size = guard.config.packed_slab_bytes.max(1);
        let estimated_slabs = if total_bytes == 0 { 0 } else { total_bytes.div_ceil(slab_size) };
        SiaStats {
            pinned_objects: guard.blobs.len(),
            total_bytes,
            uploads: guard.uploads,
            downloads: guard.downloads,
            unpins: guard.unpins,
            estimated_slabs,
        }
    }

    /// Returns references to all currently pinned Sia objects.
    pub fn pinned_refs(&self) -> Vec<SiaObjectRef> {
        let guard = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        guard.blobs.values().map(|(r, _)| r.clone()).collect()
    }

    /// Causes the next [`SiaBlobClient::upload_and_pin`] call to fail with `kind`.
    pub fn fail_next_upload(&self, kind: ErrorKind) {
        let mut guard = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        guard.fail_upload = Some(kind);
    }

    /// Replaces the stored bytes of `id` to simulate host/indexer tampering or corruption.
    pub fn corrupt_blob(&self, id: &Sha256Hex, replacement: &[u8]) {
        let mut guard = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, bytes)) = guard.blobs.get_mut(id) {
            *bytes = replacement.to_vec();
        }
    }
}

impl SiaBlobClient for InMemorySiaClient {
    fn upload_and_pin(&self, bytes: &[u8]) -> Result<SiaObjectRef, StoreError> {
        let mut guard = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(kind) = guard.fail_upload.take() {
            return Err(StoreError(kind));
        }
        let nonce = guard.next_nonce;
        guard.next_nonce = guard.next_nonce.saturating_add(1);
        let content_sha256 = Sha256Hex::from_digest(digest::sha256(bytes));

        // Each Sia upload generates a fresh per-object key/ID so concurrent uploads of identical
        // bytes hold independent pins and unpinning a losing upload never drops the winner's blob.
        let mut id_input = Vec::with_capacity(8 + 32);
        id_input.extend_from_slice(&nonce.to_be_bytes());
        id_input.extend_from_slice(&digest::sha256(bytes));
        let id = Sha256Hex::from_digest(digest::sha256(&id_input));

        let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        let descriptor = serde_json::to_vec(&(guard.config.data_shards, guard.config.parity_shards, nonce))
            .map_err(|_| StoreError(ErrorKind::InvalidData))?;
        let obj_ref = SiaObjectRef { id: id.clone(), size, content_sha256, descriptor };
        guard.blobs.insert(id, (obj_ref.clone(), bytes.to_vec()));
        guard.uploads = guard.uploads.saturating_add(1);
        Ok(obj_ref)
    }

    fn download(&self, object: &SiaObjectRef) -> Result<Vec<u8>, StoreError> {
        let mut guard = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let (_, bytes) = guard.blobs.get(&object.id).ok_or(StoreError(ErrorKind::NotFound))?;
        let out = bytes.clone();
        guard.downloads = guard.downloads.saturating_add(1);
        Ok(out)
    }

    fn delete(&self, object: &SiaObjectRef) -> Result<(), StoreError> {
        let mut guard = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if guard.blobs.remove(&object.id).is_some() {
            guard.unpins = guard.unpins.saturating_add(1);
        }
        Ok(())
    }
}

/// A [`Store`] backed by a [`SiaBlobClient`] for ciphertext blobs and an atomic metadata index
/// for immutability, `stored_at` ordering, and deletion tombstones.
#[derive(Debug)]
pub struct SiaStore<C: SiaBlobClient> {
    client: Arc<C>,
    index_dir: Option<PathBuf>,
    state: Mutex<PersistedIndex>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct PersistedIndex {
    workpacks: BTreeMap<String, ShelfRecord>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct ShelfRecord {
    deleted: bool,
    newest_stored_at: Option<u64>,
    entries: Vec<StoredObject>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredObject {
    name: String,
    size: u64,
    stored_at: u64,
    content_sha256: Sha256Hex,
    sia_ref: SiaObjectRef,
}

impl<C: SiaBlobClient> SiaStore<C> {
    /// Creates a `SiaStore` whose metadata index lives in memory only (useful for tests).
    pub fn in_memory(client: Arc<C>) -> Self {
        Self { client, index_dir: None, state: Mutex::new(PersistedIndex::default()) }
    }

    /// Opens a `SiaStore` with an atomic on-disk metadata index under `index_dir`.
    pub fn open(index_dir: &Path, client: Arc<C>) -> Result<Self, StoreError> {
        fs::create_dir_all(index_dir)?;
        let _ = fs::remove_file(index_dir.join(INDEX_TMP));
        let index_path = index_dir.join(INDEX_FILE);
        let persisted = match fs::read(&index_path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| StoreError(ErrorKind::InvalidData))?,
            Err(error) if error.kind() == ErrorKind::NotFound => PersistedIndex::default(),
            Err(error) => return Err(error.into()),
        };
        Ok(Self { client, index_dir: Some(index_dir.to_path_buf()), state: Mutex::new(persisted) })
    }

    fn persist(&self, state: &PersistedIndex) -> Result<(), StoreError> {
        let Some(dir) = &self.index_dir else {
            return Ok(());
        };
        let bytes = serde_json::to_vec(state).map_err(|_| StoreError(ErrorKind::InvalidData))?;
        let tmp = dir.join(INDEX_TMP);
        let final_path = dir.join(INDEX_FILE);
        let mut file = OpenOptions::new().write(true).create(true).truncate(true).open(&tmp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        fs::rename(&tmp, &final_path)?;
        sync_dir(dir)?;
        Ok(())
    }
}

impl<C: SiaBlobClient> Store for SiaStore<C> {
    fn put(&self, workpack_id: WorkpackId, name: ObjectName, bytes: &[u8], now: u64) -> Result<Put, StoreError> {
        let wp_key = workpack_id.to_string();
        let name_str = name.to_string();
        let content_sha256 = Sha256Hex::from_digest(digest::sha256(bytes));
        let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);

        // Fast-path check before touching Sia: reject deleted packs and handle existing objects
        // without uploading duplicate ciphertext.
        {
            let guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(pack) = guard.workpacks.get(&wp_key) {
                if pack.deleted {
                    return Ok(Put::WorkpackDeleted);
                }
                if let Some(existing) = pack.entries.iter().find(|entry| entry.name == name_str) {
                    return Ok(if existing.size == size && existing.content_sha256 == content_sha256 {
                        Put::AlreadyStored
                    } else {
                        Put::Conflict
                    });
                }
            }
        }

        // Upload and pin outside the commit lock so slow network I/O never stalls other readers.
        let sia_ref = self.client.upload_and_pin(bytes)?;

        // Double-checked commit under lock. If a racing writer or deletion won in the meantime,
        // unpin our unreferenced Sia object immediately.
        let commit_result = {
            let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            let pack = guard.workpacks.entry(wp_key.clone()).or_default();
            if pack.deleted {
                Err(Put::WorkpackDeleted)
            } else if let Some(existing) = pack.entries.iter().find(|entry| entry.name == name_str) {
                Err(if existing.size == size && existing.content_sha256 == content_sha256 {
                    Put::AlreadyStored
                } else {
                    Put::Conflict
                })
            } else {
                let stored_at = next_stored_at(now, pack.newest_stored_at);
                let prev_newest = pack.newest_stored_at;
                pack.newest_stored_at = Some(stored_at);
                pack.entries.push(StoredObject {
                    name: name_str,
                    size,
                    stored_at,
                    content_sha256,
                    sia_ref: sia_ref.clone(),
                });
                if let Err(err) = self.persist(&guard) {
                    if let Some(s) = guard.workpacks.get_mut(&wp_key) {
                        s.entries.pop();
                        s.newest_stored_at = prev_newest;
                    }
                    drop(guard);
                    let _ = self.client.delete(&sia_ref);
                    return Err(err);
                }
                Ok(Put::Created)
            }
        };

        match commit_result {
            Ok(outcome) => Ok(outcome),
            Err(raced_outcome) => {
                let _ = self.client.delete(&sia_ref);
                Ok(raced_outcome)
            }
        }
    }

    fn get(&self, workpack_id: WorkpackId, name: ObjectName) -> Result<Option<Vec<u8>>, StoreError> {
        let wp_key = workpack_id.to_string();
        let name_str = name.to_string();
        let target = {
            let guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(pack) = guard.workpacks.get(&wp_key).filter(|s| !s.deleted) else {
                return Ok(None);
            };
            pack.entries.iter().find(|entry| entry.name == name_str).cloned()
        };
        let Some(record) = target else {
            return Ok(None);
        };
        let bytes = self.client.download(&record.sia_ref)?;
        let actual_size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        let actual_sha = Sha256Hex::from_digest(digest::sha256(&bytes));
        if actual_size != record.size || actual_sha != record.content_sha256 {
            return Err(StoreError(ErrorKind::InvalidData));
        }
        Ok(Some(bytes))
    }

    fn index(&self, workpack_id: WorkpackId, after: Option<u64>, limit: usize) -> Result<Vec<IndexEntry>, StoreError> {
        let wp_key = workpack_id.to_string();
        let guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(pack) = guard.workpacks.get(&wp_key).filter(|s| !s.deleted) else {
            return Ok(Vec::new());
        };
        let entries = pack
            .entries
            .iter()
            .filter(|entry| after.is_none_or(|cursor| entry.stored_at > cursor))
            .filter_map(|entry| {
                Some(IndexEntry { name: ObjectName::parse(&entry.name)?, size: entry.size, stored_at: entry.stored_at })
            })
            .take(limit)
            .collect();
        Ok(entries)
    }

    fn set_aside(&self, workpack_id: WorkpackId, name: ObjectName, seen: &[u8]) -> Result<(), StoreError> {
        let wp_key = workpack_id.to_string();
        let name_str = name.to_string();
        let seen_sha = Sha256Hex::from_digest(digest::sha256(seen));
        let seen_size = u64::try_from(seen.len()).unwrap_or(u64::MAX);

        let removed_ref = {
            let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(pack) = guard.workpacks.get_mut(&wp_key).filter(|s| !s.deleted) else {
                return Ok(());
            };
            let Some(pos) = pack.entries.iter().position(|entry| {
                entry.name == name_str && entry.size == seen_size && entry.content_sha256 == seen_sha
            }) else {
                return Ok(());
            };
            let removed = pack.entries.remove(pos);
            if let Err(err) = self.persist(&guard) {
                if let Some(s) = guard.workpacks.get_mut(&wp_key) {
                    s.entries.insert(pos, removed);
                }
                return Err(err);
            }
            removed.sia_ref
        };
        let _ = self.client.delete(&removed_ref);
        Ok(())
    }

    fn delete(&self, workpack_id: WorkpackId) -> Result<(), StoreError> {
        let wp_key = workpack_id.to_string();
        let refs_to_unpin = {
            let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            let previous = guard.workpacks.get(&wp_key).cloned();
            let pack = guard.workpacks.entry(wp_key.clone()).or_default();
            if pack.deleted && pack.entries.is_empty() {
                return Ok(());
            }
            let refs: Vec<SiaObjectRef> = pack.entries.drain(..).map(|entry| entry.sia_ref).collect();
            pack.deleted = true;
            pack.newest_stored_at = None;
            if let Err(err) = self.persist(&guard) {
                match previous {
                    Some(prev) => {
                        guard.workpacks.insert(wp_key, prev);
                    }
                    None => {
                        guard.workpacks.remove(&wp_key);
                    }
                }
                return Err(err);
            }
            refs
        };
        for obj_ref in refs_to_unpin {
            let _ = self.client.delete(&obj_ref);
        }
        Ok(())
    }
}

#[cfg(unix)]
fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

#[cfg(not(unix))]
fn sync_dir(dir: &Path) -> io::Result<()> {
    fs::metadata(dir).map(drop)
}
