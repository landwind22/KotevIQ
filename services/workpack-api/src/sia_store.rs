//! Decentralized blob storage for the hosted Work Pack API via the Sia SDK architecture
//! (ADR-0056).
//!
//! `workpack-api` keeps per-device Ed25519 authentication, immutability (`409 Conflict`),
//! epoch-aware key-grant rules, recipient-only `set_aside`, and the monotonic `stored_at` index
//! inside an indexed SQLite WAL database (`sia-index.sqlite`) with a durable `pending_unpins`
//! garbage-collection queue, while delegating encrypted blob durability to a [`SiaBlobClient`].

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use kotev_crypto::digest;
use kotev_domain::ids::WorkpackId;
use kotev_domain::tender::Sha256Hex;
use rusqlite::{Connection, OptionalExtension as _, params};
use serde::{Deserialize, Serialize};

use crate::store::{IndexEntry, ObjectName, Put, Store, StoreError, StoreMetricsSnapshot, next_stored_at};

const LEGACY_INDEX_FILE: &str = "sia-index.json";
const LEGACY_INDEX_TMP: &str = "sia-index.json.tmp";
const SQLITE_INDEX_FILE: &str = "sia-index.sqlite";

const SCHEMA_SQL: &str = "
CREATE TABLE IF NOT EXISTS workpacks (
    workpack_id      TEXT PRIMARY KEY,
    deleted          INTEGER NOT NULL DEFAULT 0,
    newest_stored_at INTEGER
) STRICT;

CREATE TABLE IF NOT EXISTS objects (
    workpack_id    TEXT NOT NULL,
    name           TEXT NOT NULL,
    size           INTEGER NOT NULL,
    stored_at      INTEGER NOT NULL,
    content_sha256 TEXT NOT NULL,
    sia_id         TEXT NOT NULL,
    sia_descriptor BLOB NOT NULL,
    PRIMARY KEY (workpack_id, name)
) STRICT;

CREATE INDEX IF NOT EXISTS idx_objects_cursor
    ON objects (workpack_id, stored_at);

CREATE TABLE IF NOT EXISTS pending_unpins (
    sia_id         TEXT PRIMARY KEY,
    size           INTEGER NOT NULL,
    content_sha256 TEXT NOT NULL,
    descriptor     BLOB NOT NULL
) STRICT;
";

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

/// Low-level Sia blob client seam implemented by a `sia_storage::Sdk` / `S3d` adapter or by
/// [`InMemorySiaClient`] for deterministic offline tests and simulations.
pub trait SiaBlobClient: Send + Sync + fmt::Debug {
    /// Uploads encrypted Work Pack bytes, erasure-codes/packs them, pins the object on `indexd`,
    /// and returns its reference.
    fn upload_and_pin(&self, bytes: &[u8]) -> Result<SiaObjectRef, StoreError>;
    /// Same as [`Self::upload_and_pin`] when the caller already computed `content_sha256`.
    fn upload_and_pin_with_sha256(
        &self,
        bytes: &[u8],
        _content_sha256: &Sha256Hex,
    ) -> Result<SiaObjectRef, StoreError> {
        self.upload_and_pin(bytes)
    }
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
    fail_delete: Option<ErrorKind>,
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
                fail_delete: None,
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

    /// Causes the next [`SiaBlobClient::delete`] call to fail with `kind`.
    pub fn fail_next_delete(&self, kind: ErrorKind) {
        let mut guard = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        guard.fail_delete = Some(kind);
    }

    /// Replaces the stored bytes of `id` to simulate host/indexer tampering or corruption.
    pub fn corrupt_blob(&self, id: &Sha256Hex, replacement: &[u8]) {
        let mut guard = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, bytes)) = guard.blobs.get_mut(id) {
            *bytes = replacement.to_vec();
        }
    }

    /// Removes `id` directly from the simulated Sia backend without updating any store index,
    /// simulating unexpected host/indexer loss for fault-tolerance tests.
    pub fn drop_blob(&self, id: &Sha256Hex) {
        let mut guard = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        guard.blobs.remove(id);
    }
}

impl SiaBlobClient for InMemorySiaClient {
    fn upload_and_pin(&self, bytes: &[u8]) -> Result<SiaObjectRef, StoreError> {
        let content_sha256 = Sha256Hex::from_digest(digest::sha256(bytes));
        self.upload_and_pin_with_sha256(bytes, &content_sha256)
    }

    fn upload_and_pin_with_sha256(&self, bytes: &[u8], content_sha256: &Sha256Hex) -> Result<SiaObjectRef, StoreError> {
        let mut guard = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(kind) = guard.fail_upload.take() {
            return Err(StoreError(kind));
        }
        let nonce = guard.next_nonce;
        guard.next_nonce = guard.next_nonce.saturating_add(1);

        let mut id_input = Vec::with_capacity(8 + 64);
        id_input.extend_from_slice(&nonce.to_be_bytes());
        id_input.extend_from_slice(content_sha256.as_str().as_bytes());
        let id = Sha256Hex::from_digest(digest::sha256(&id_input));

        let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        let descriptor = serde_json::to_vec(&(guard.config.data_shards, guard.config.parity_shards, nonce))
            .map_err(|_| StoreError(ErrorKind::InvalidData))?;
        let obj_ref = SiaObjectRef { id: id.clone(), size, content_sha256: content_sha256.clone(), descriptor };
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
        if let Some(kind) = guard.fail_delete.take() {
            return Err(StoreError(kind));
        }
        if guard.blobs.remove(&object.id).is_some() {
            guard.unpins = guard.unpins.saturating_add(1);
        }
        Ok(())
    }
}

#[derive(Deserialize)]
struct LegacyPersistedIndex {
    workpacks: BTreeMap<String, LegacyPackRecord>,
}

#[derive(Deserialize)]
struct LegacyPackRecord {
    deleted: bool,
    newest_stored_at: Option<u64>,
    entries: Vec<LegacyStoredObject>,
}

#[derive(Deserialize)]
struct LegacyStoredObject {
    name: String,
    size: u64,
    stored_at: u64,
    content_sha256: Sha256Hex,
    sia_ref: SiaObjectRef,
}

/// A [`Store`] backed by a [`SiaBlobClient`] for ciphertext blobs and an indexed SQLite WAL
/// database for O(log N) lookups, cursor pagination, retryable deletion tombstones, and a
/// durable `pending_unpins` garbage-collection queue.
pub struct SiaStore<C: SiaBlobClient> {
    client: Arc<C>,
    db: Mutex<Connection>,
    gc_drained: AtomicU64,
    tamper_detected: AtomicU64,
}

impl<C: SiaBlobClient> fmt::Debug for SiaStore<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SiaStore").field("client", &self.client).finish_non_exhaustive()
    }
}

fn queue_unpin(conn: &Connection, obj_ref: &SiaObjectRef) -> Result<(), StoreError> {
    conn.execute(
        "INSERT OR IGNORE INTO pending_unpins (sia_id, size, content_sha256, descriptor) VALUES (?1, ?2, ?3, ?4)",
        params![obj_ref.id.as_str(), to_sql_i64(obj_ref.size)?, obj_ref.content_sha256.as_str(), obj_ref.descriptor],
    )
    .map_err(|e| map_sql_err(&e))?;
    Ok(())
}

fn map_sql_err(error: &rusqlite::Error) -> StoreError {
    match error {
        rusqlite::Error::SqliteFailure(err, _)
            if matches!(err.code, rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase) =>
        {
            StoreError(ErrorKind::InvalidData)
        }
        rusqlite::Error::SqliteFailure(err, _) if err.code == rusqlite::ErrorCode::DiskFull => {
            StoreError(ErrorKind::StorageFull)
        }
        rusqlite::Error::InvalidColumnType(..) | rusqlite::Error::FromSqlConversionFailure(..) => {
            StoreError(ErrorKind::InvalidData)
        }
        _ => StoreError(ErrorKind::Other),
    }
}

fn to_sql_i64(value: u64) -> Result<i64, StoreError> {
    i64::try_from(value).map_err(|_| StoreError(ErrorKind::InvalidInput))
}

fn from_sql_u64(value: i64) -> Result<u64, StoreError> {
    u64::try_from(value).map_err(|_| StoreError(ErrorKind::InvalidData))
}

fn init_connection(conn: &Connection, durable: bool) -> Result<(), StoreError> {
    if durable {
        conn.pragma_update(None, "journal_mode", "WAL").map_err(|e| map_sql_err(&e))?;
        conn.pragma_update(None, "synchronous", "FULL").map_err(|e| map_sql_err(&e))?;
    }
    conn.pragma_update(None, "busy_timeout", 5_000_i64).map_err(|e| map_sql_err(&e))?;
    conn.execute_batch(SCHEMA_SQL).map_err(|e| map_sql_err(&e))?;
    Ok(())
}

fn migrate_legacy_json(conn: &mut Connection, index_dir: &Path) -> Result<(), StoreError> {
    match fs::remove_file(index_dir.join(LEGACY_INDEX_TMP)) {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let legacy_path = index_dir.join(LEGACY_INDEX_FILE);
    let bytes = match fs::read(&legacy_path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    let legacy: LegacyPersistedIndex =
        serde_json::from_slice(&bytes).map_err(|_| StoreError(ErrorKind::InvalidData))?;
    let tx = conn.transaction().map_err(|e| map_sql_err(&e))?;
    for (wp_id, pack) in legacy.workpacks {
        tx.execute(
            "INSERT OR REPLACE INTO workpacks (workpack_id, deleted, newest_stored_at) VALUES (?1, ?2, ?3)",
            params![wp_id, i64::from(pack.deleted), pack.newest_stored_at.map(to_sql_i64).transpose()?],
        )
        .map_err(|e| map_sql_err(&e))?;
        for entry in pack.entries {
            tx.execute(
                "INSERT OR REPLACE INTO objects
                 (workpack_id, name, size, stored_at, content_sha256, sia_id, sia_descriptor)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    wp_id,
                    entry.name,
                    to_sql_i64(entry.size)?,
                    to_sql_i64(entry.stored_at)?,
                    entry.content_sha256.as_str(),
                    entry.sia_ref.id.as_str(),
                    entry.sia_ref.descriptor,
                ],
            )
            .map_err(|e| map_sql_err(&e))?;
        }
    }
    tx.commit().map_err(|e| map_sql_err(&e))?;
    let _ = fs::remove_file(&legacy_path);
    Ok(())
}

impl<C: SiaBlobClient> SiaStore<C> {
    /// Creates a `SiaStore` whose metadata index lives in an in-memory SQLite database.
    pub fn in_memory(client: Arc<C>) -> Result<Self, StoreError> {
        let conn = Connection::open_in_memory().map_err(|e| map_sql_err(&e))?;
        init_connection(&conn, false)?;
        Ok(Self { client, db: Mutex::new(conn), gc_drained: AtomicU64::new(0), tamper_detected: AtomicU64::new(0) })
    }

    /// Opens a `SiaStore` backed by an indexed SQLite WAL database under `index_dir`.
    pub fn open(index_dir: &Path, client: Arc<C>) -> Result<Self, StoreError> {
        fs::create_dir_all(index_dir)?;
        let db_path = index_dir.join(SQLITE_INDEX_FILE);
        let mut conn = Connection::open(&db_path).map_err(|e| map_sql_err(&e))?;
        init_connection(&conn, true)?;
        migrate_legacy_json(&mut conn, index_dir)?;
        Ok(Self { client, db: Mutex::new(conn), gc_drained: AtomicU64::new(0), tamper_detected: AtomicU64::new(0) })
    }

    fn with_conn<T>(&self, f: impl FnOnce(&mut Connection) -> Result<T, StoreError>) -> Result<T, StoreError> {
        let mut conn = self.db.lock().unwrap_or_else(PoisonError::into_inner);
        f(&mut conn)
    }

    fn enqueue_pending_unpin(&self, obj_ref: &SiaObjectRef) {
        let _ = self.with_conn(|conn| queue_unpin(conn, obj_ref));
    }

    /// Unpins a blob that is in the queue already. What fails here, the next drain repeats.
    fn unpin_queued(&self, obj_ref: &SiaObjectRef) {
        if self.client.delete(obj_ref).is_ok() {
            let _ = self.with_conn(|conn| {
                conn.execute("DELETE FROM pending_unpins WHERE sia_id = ?1", params![obj_ref.id.as_str()])
                    .map_err(|e| map_sql_err(&e))
            });
        }
    }

    fn unpin_or_enqueue(&self, obj_ref: &SiaObjectRef) {
        if self.client.delete(obj_ref).is_err() {
            self.enqueue_pending_unpin(obj_ref);
        }
    }

    /// Attempts to unpin every blob queued in `pending_unpins`, returning how many succeeded.
    pub fn drain_pending_unpins(&self) -> Result<usize, StoreError> {
        let queued: Vec<SiaObjectRef> = self.with_conn(|conn| {
            let mut stmt = conn
                .prepare("SELECT sia_id, size, content_sha256, descriptor FROM pending_unpins")
                .map_err(|e| map_sql_err(&e))?;
            let rows = stmt
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, Vec<u8>>(3)?,
                    ))
                })
                .map_err(|e| map_sql_err(&e))?;
            let mut out = Vec::new();
            for row in rows {
                let (sia_id, size, sha, descriptor) = row.map_err(|e| map_sql_err(&e))?;
                let id = Sha256Hex::parse(&sia_id).map_err(|_| StoreError(ErrorKind::InvalidData))?;
                let content_sha256 = Sha256Hex::parse(&sha).map_err(|_| StoreError(ErrorKind::InvalidData))?;
                out.push(SiaObjectRef { id, size: from_sql_u64(size)?, content_sha256, descriptor });
            }
            Ok(out)
        })?;
        if queued.is_empty() {
            return Ok(0);
        }
        let mut cleared = Vec::new();
        for obj_ref in &queued {
            if self.client.delete(obj_ref).is_ok() {
                cleared.push(obj_ref.id.as_str().to_owned());
            }
        }
        if !cleared.is_empty() {
            self.with_conn(|conn| {
                let tx = conn.transaction().map_err(|e| map_sql_err(&e))?;
                for sia_id in &cleared {
                    tx.execute("DELETE FROM pending_unpins WHERE sia_id = ?1", params![sia_id])
                        .map_err(|e| map_sql_err(&e))?;
                }
                tx.commit().map_err(|e| map_sql_err(&e))?;
                Ok(())
            })?;
            self.gc_drained.fetch_add(u64::try_from(cleared.len()).unwrap_or(u64::MAX), Ordering::Relaxed);
        }
        Ok(cleared.len())
    }

    /// Number of failed Sia unpins still queued for retry.
    pub fn pending_unpins_count(&self) -> Result<usize, StoreError> {
        self.with_conn(|conn| {
            let count: i64 = conn
                .query_row("SELECT COUNT(*) FROM pending_unpins", [], |row| row.get(0))
                .map_err(|e| map_sql_err(&e))?;
            usize::try_from(count).map_err(|_| StoreError(ErrorKind::InvalidData))
        })
    }

    fn put_inner(
        &self,
        workpack_id: WorkpackId,
        name: ObjectName,
        bytes: &[u8],
        content_sha256: &Sha256Hex,
        now: u64,
    ) -> Result<Put, StoreError> {
        let wp_key = workpack_id.to_string();
        let name_str = name.to_string();
        let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        let size_i64 = to_sql_i64(size)?;

        if let Some(early) = self.with_conn(|conn| check_existing(conn, &wp_key, &name_str, size, content_sha256))? {
            return Ok(early);
        }

        let sia_ref = self.client.upload_and_pin_with_sha256(bytes, content_sha256)?;

        let commit_result: Result<Put, (Put, bool)> = match self.with_conn(|conn| {
            let tx = conn.transaction().map_err(|e| map_sql_err(&e))?;
            let pack_row: Option<(i64, Option<i64>)> = tx
                .query_row(
                    "SELECT deleted, newest_stored_at FROM workpacks WHERE workpack_id = ?1",
                    params![&wp_key],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .map_err(|e| map_sql_err(&e))?;

            if let Some((deleted, _)) = pack_row
                && deleted != 0
            {
                return Ok(Err((Put::WorkpackDeleted, true)));
            }

            let existing: Option<(i64, String, String)> = tx
                .query_row(
                    "SELECT size, content_sha256, sia_id FROM objects WHERE workpack_id = ?1 AND name = ?2",
                    params![&wp_key, &name_str],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()
                .map_err(|e| map_sql_err(&e))?;

            if let Some((existing_size, existing_sha, existing_sia_id)) = existing {
                let same = from_sql_u64(existing_size)? == size && existing_sha == content_sha256.as_str();
                let should_unpin = existing_sia_id != sia_ref.id.as_str();
                return Ok(Err((if same { Put::AlreadyStored } else { Put::Conflict }, should_unpin)));
            }

            let newest = pack_row.and_then(|(_, n)| n).map(from_sql_u64).transpose()?;
            let stored_at = next_stored_at(now, newest);
            tx.execute(
                "INSERT INTO workpacks (workpack_id, deleted, newest_stored_at)
                 VALUES (?1, 0, ?2)
                 ON CONFLICT(workpack_id) DO UPDATE SET newest_stored_at = excluded.newest_stored_at",
                params![&wp_key, to_sql_i64(stored_at)?],
            )
            .map_err(|e| map_sql_err(&e))?;
            tx.execute(
                "INSERT INTO objects (workpack_id, name, size, stored_at, content_sha256, sia_id, sia_descriptor)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    &wp_key,
                    &name_str,
                    size_i64,
                    to_sql_i64(stored_at)?,
                    content_sha256.as_str(),
                    sia_ref.id.as_str(),
                    &sia_ref.descriptor,
                ],
            )
            .map_err(|e| map_sql_err(&e))?;
            tx.commit().map_err(|e| map_sql_err(&e))?;
            Ok(Ok(Put::Created))
        }) {
            Ok(outcome) => outcome,
            Err(err) => {
                self.unpin_or_enqueue(&sia_ref);
                return Err(err);
            }
        };

        match commit_result {
            Ok(outcome) => Ok(outcome),
            Err((raced_outcome, should_unpin)) => {
                if should_unpin {
                    self.unpin_or_enqueue(&sia_ref);
                }
                Ok(raced_outcome)
            }
        }
    }
}

fn check_existing(
    conn: &Connection,
    wp_key: &str,
    name_str: &str,
    size: u64,
    content_sha256: &Sha256Hex,
) -> Result<Option<Put>, StoreError> {
    let deleted: Option<i64> = conn
        .query_row("SELECT deleted FROM workpacks WHERE workpack_id = ?1", params![wp_key], |row| row.get(0))
        .optional()
        .map_err(|e| map_sql_err(&e))?;
    if deleted.is_some_and(|d| d != 0) {
        return Ok(Some(Put::WorkpackDeleted));
    }
    let existing: Option<(i64, String)> = conn
        .query_row(
            "SELECT size, content_sha256 FROM objects WHERE workpack_id = ?1 AND name = ?2",
            params![wp_key, name_str],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|e| map_sql_err(&e))?;
    if let Some((existing_size, existing_sha)) = existing {
        let same = from_sql_u64(existing_size)? == size && existing_sha == content_sha256.as_str();
        return Ok(Some(if same { Put::AlreadyStored } else { Put::Conflict }));
    }
    Ok(None)
}

impl<C: SiaBlobClient> Store for SiaStore<C> {
    fn put(&self, workpack_id: WorkpackId, name: ObjectName, bytes: &[u8], now: u64) -> Result<Put, StoreError> {
        let content_sha256 = Sha256Hex::from_digest(digest::sha256(bytes));
        self.put_inner(workpack_id, name, bytes, &content_sha256, now)
    }

    fn put_with_sha256(
        &self,
        workpack_id: WorkpackId,
        name: ObjectName,
        bytes: &[u8],
        content_sha256: &Sha256Hex,
        now: u64,
    ) -> Result<Put, StoreError> {
        self.put_inner(workpack_id, name, bytes, content_sha256, now)
    }

    fn size(&self, workpack_id: WorkpackId, name: ObjectName) -> Result<Option<u64>, StoreError> {
        let size: Option<i64> = self.with_conn(|conn| {
            conn.query_row(
                "SELECT o.size
                 FROM objects o
                 JOIN workpacks w ON w.workpack_id = o.workpack_id
                 WHERE o.workpack_id = ?1 AND o.name = ?2 AND w.deleted = 0",
                params![workpack_id.to_string(), name.to_string()],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| map_sql_err(&e))
        })?;
        size.map(from_sql_u64).transpose()
    }

    /// The index answers. That it could take one more upload is not checked. The gateway is not asked, because a monitor
    /// may call this every few seconds.
    fn ready(&self) -> Result<(), StoreError> {
        self.pending_unpins_count().map(drop)
    }

    fn get(&self, workpack_id: WorkpackId, name: ObjectName) -> Result<Option<Vec<u8>>, StoreError> {
        let wp_key = workpack_id.to_string();
        let name_str = name.to_string();
        let target: Option<SiaObjectRef> = self.with_conn(|conn| {
            let row: Option<(i64, String, String, Vec<u8>)> = conn
                .query_row(
                    "SELECT o.size, o.content_sha256, o.sia_id, o.sia_descriptor
                     FROM objects o
                     JOIN workpacks w ON w.workpack_id = o.workpack_id
                     WHERE o.workpack_id = ?1 AND o.name = ?2 AND w.deleted = 0",
                    params![&wp_key, &name_str],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()
                .map_err(|e| map_sql_err(&e))?;
            match row {
                None => Ok(None),
                Some((size, sha, sia_id, descriptor)) => Ok(Some(SiaObjectRef {
                    id: Sha256Hex::parse(&sia_id).map_err(|_| StoreError(ErrorKind::InvalidData))?,
                    size: from_sql_u64(size)?,
                    content_sha256: Sha256Hex::parse(&sha).map_err(|_| StoreError(ErrorKind::InvalidData))?,
                    descriptor,
                })),
            }
        })?;
        let Some(record) = target else {
            return Ok(None);
        };
        let bytes = match self.client.download(&record) {
            Ok(bytes) => bytes,
            Err(StoreError(ErrorKind::NotFound)) => {
                let still_live: bool = self.with_conn(|conn| {
                    let count: i64 = conn
                        .query_row(
                            "SELECT COUNT(*)
                             FROM objects o
                             JOIN workpacks w ON w.workpack_id = o.workpack_id
                             WHERE o.workpack_id = ?1 AND o.sia_id = ?2 AND w.deleted = 0",
                            params![&wp_key, record.id.as_str()],
                            |r| r.get(0),
                        )
                        .map_err(|e| map_sql_err(&e))?;
                    Ok(count > 0)
                })?;
                return if still_live { Err(StoreError(ErrorKind::NotFound)) } else { Ok(None) };
            }
            Err(err) => return Err(err),
        };
        let actual_size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        let actual_sha = Sha256Hex::from_digest(digest::sha256(&bytes));
        if actual_size != record.size || actual_sha != record.content_sha256 {
            self.tamper_detected.fetch_add(1, Ordering::Relaxed);
            return Err(StoreError(ErrorKind::InvalidData));
        }
        Ok(Some(bytes))
    }

    fn index(&self, workpack_id: WorkpackId, after: Option<u64>, limit: usize) -> Result<Vec<IndexEntry>, StoreError> {
        let wp_key = workpack_id.to_string();
        let after_sql = after.map(to_sql_i64).transpose()?;
        let limit_sql = i64::try_from(limit).unwrap_or(i64::MAX);
        self.with_conn(|conn| {
            let deleted: Option<i64> = conn
                .query_row("SELECT deleted FROM workpacks WHERE workpack_id = ?1", params![&wp_key], |r| r.get(0))
                .optional()
                .map_err(|e| map_sql_err(&e))?;
            if deleted != Some(0) {
                return Ok(Vec::new());
            }
            let mut stmt = conn
                .prepare(
                    "SELECT name, size, stored_at
                     FROM objects
                     WHERE workpack_id = ?1 AND (?2 IS NULL OR stored_at > ?2)
                     ORDER BY stored_at ASC
                     LIMIT ?3",
                )
                .map_err(|e| map_sql_err(&e))?;
            let rows = stmt
                .query_map(params![&wp_key, after_sql, limit_sql], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?, row.get::<_, i64>(2)?))
                })
                .map_err(|e| map_sql_err(&e))?;
            let mut out = Vec::new();
            for row in rows {
                let (name_str, size, stored_at) = row.map_err(|e| map_sql_err(&e))?;
                if let Some(name) = ObjectName::parse(&name_str) {
                    out.push(IndexEntry { name, size: from_sql_u64(size)?, stored_at: from_sql_u64(stored_at)? });
                }
            }
            Ok(out)
        })
    }

    fn set_aside(&self, workpack_id: WorkpackId, name: ObjectName, seen: &[u8]) -> Result<(), StoreError> {
        let wp_key = workpack_id.to_string();
        let name_str = name.to_string();
        let seen_sha = Sha256Hex::from_digest(digest::sha256(seen));
        let seen_size = to_sql_i64(u64::try_from(seen.len()).unwrap_or(u64::MAX))?;

        let removed_ref: Option<SiaObjectRef> = self.with_conn(|conn| {
            let tx = conn.transaction().map_err(|e| map_sql_err(&e))?;
            let row: Option<(i64, String, String, Vec<u8>)> = tx
                .query_row(
                    "SELECT o.size, o.content_sha256, o.sia_id, o.sia_descriptor
                     FROM objects o
                     JOIN workpacks w ON w.workpack_id = o.workpack_id
                     WHERE o.workpack_id = ?1 AND o.name = ?2 AND w.deleted = 0
                       AND o.size = ?3 AND o.content_sha256 = ?4",
                    params![&wp_key, &name_str, seen_size, seen_sha.as_str()],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()
                .map_err(|e| map_sql_err(&e))?;
            let Some((size, sha, sia_id, descriptor)) = row else {
                return Ok(None);
            };
            let removed = SiaObjectRef {
                id: Sha256Hex::parse(&sia_id).map_err(|_| StoreError(ErrorKind::InvalidData))?,
                size: from_sql_u64(size)?,
                content_sha256: Sha256Hex::parse(&sha).map_err(|_| StoreError(ErrorKind::InvalidData))?,
                descriptor,
            };
            tx.execute("DELETE FROM objects WHERE workpack_id = ?1 AND name = ?2", params![&wp_key, &name_str])
                .map_err(|e| map_sql_err(&e))?;
            // In one step with the deletion, or a crash before the unpin would leave a sealed key that nothing names.
            queue_unpin(&tx, &removed)?;
            tx.commit().map_err(|e| map_sql_err(&e))?;
            Ok(Some(removed))
        })?;

        if let Some(obj_ref) = removed_ref {
            self.unpin_queued(&obj_ref);
        }
        Ok(())
    }

    fn delete(&self, workpack_id: WorkpackId) -> Result<(), StoreError> {
        let wp_key = workpack_id.to_string();
        let refs_to_unpin: Vec<SiaObjectRef> = self.with_conn(|conn| {
            let tx = conn.transaction().map_err(|e| map_sql_err(&e))?;
            tx.execute(
                "INSERT INTO workpacks (workpack_id, deleted, newest_stored_at)
                 VALUES (?1, 1, NULL)
                 ON CONFLICT(workpack_id) DO UPDATE SET deleted = 1, newest_stored_at = NULL",
                params![&wp_key],
            )
            .map_err(|e| map_sql_err(&e))?;
            let refs = {
                let mut stmt = tx
                    .prepare("SELECT sia_id, size, content_sha256, sia_descriptor FROM objects WHERE workpack_id = ?1")
                    .map_err(|e| map_sql_err(&e))?;
                let rows = stmt
                    .query_map(params![&wp_key], |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, i64>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, Vec<u8>>(3)?,
                        ))
                    })
                    .map_err(|e| map_sql_err(&e))?;
                let mut out = Vec::new();
                for row in rows {
                    let (sia_id, size, sha, descriptor) = row.map_err(|e| map_sql_err(&e))?;
                    out.push(SiaObjectRef {
                        id: Sha256Hex::parse(&sia_id).map_err(|_| StoreError(ErrorKind::InvalidData))?,
                        size: from_sql_u64(size)?,
                        content_sha256: Sha256Hex::parse(&sha).map_err(|_| StoreError(ErrorKind::InvalidData))?,
                        descriptor,
                    });
                }
                out
            };
            tx.commit().map_err(|e| map_sql_err(&e))?;
            Ok(refs)
        })?;

        let mut unpinned: BTreeSet<String> = BTreeSet::new();
        let mut first_error: Option<StoreError> = None;
        for obj_ref in &refs_to_unpin {
            match self.client.delete(obj_ref) {
                Ok(()) => {
                    unpinned.insert(obj_ref.id.as_str().to_owned());
                }
                Err(err) => {
                    if first_error.is_none() {
                        first_error = Some(err);
                    }
                }
            }
        }

        if !unpinned.is_empty() {
            let prune_res = self.with_conn(|conn| {
                let tx = conn.transaction().map_err(|e| map_sql_err(&e))?;
                for sia_id in &unpinned {
                    tx.execute("DELETE FROM objects WHERE workpack_id = ?1 AND sia_id = ?2", params![&wp_key, sia_id])
                        .map_err(|e| map_sql_err(&e))?;
                }
                tx.commit().map_err(|e| map_sql_err(&e))?;
                Ok(())
            });
            if let Err(err) = prune_res {
                return Err(first_error.unwrap_or(err));
            }
        }

        if first_error.is_none() {
            let _ = self.drain_pending_unpins();
        }
        first_error.map_or(Ok(()), Err)
    }

    fn metrics_snapshot(&self) -> Option<StoreMetricsSnapshot> {
        Some(StoreMetricsSnapshot {
            pending_unpins: self.pending_unpins_count().ok().and_then(|count| u64::try_from(count).ok()),
            gc_drained_total: self.gc_drained.load(Ordering::Relaxed),
            tamper_detected_total: self.tamper_detected.load(Ordering::Relaxed),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn put_unpins_uploaded_blob_when_sqlite_commit_fails() {
        let client = Arc::new(InMemorySiaClient::new(SiaConfig::default()));
        let store = SiaStore::in_memory(Arc::clone(&client)).unwrap();
        store
            .with_conn(|conn| {
                conn.execute_batch(
                    "CREATE TRIGGER fail_object_insert BEFORE INSERT ON objects
                     BEGIN SELECT RAISE(ABORT, 'simulated disk full'); END;",
                )
                .map_err(|e| map_sql_err(&e))?;
                Ok(())
            })
            .unwrap();

        let wp = WorkpackId::from_bytes([0x33; 32]);
        let name = ObjectName::Directory { serial: 1 };
        assert!(store.put(wp, name, b"ciphertext-payload", 1000).is_err());

        let stats = client.stats();
        assert_eq!(stats.uploads, 1);
        assert_eq!(stats.unpins, 1);
        assert_eq!(stats.pinned_objects, 0);
        assert_eq!(store.pending_unpins_count().unwrap(), 0);
    }
}
