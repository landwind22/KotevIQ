//! The encrypted local store: one SQLCipher file per OS user per PC.
//!
//! It holds every Work Pack's event log and upload outbox, the read models rebuilt from the
//! events, the hash-chained audit log, the keyword and vector index over this PC's own files,
//! the resumable job queue, the local policy, the tender content keys this PC holds and the
//! Authority key it has pinned, this PC's copies of section files, and the reminder rows with
//! the log of every attempt to send one and the copies placed outside the app (`reminders.rs`).
//! Shredding a tender
//! deletes all of it for that Work Pack and leaves a tombstone (`shred.rs`).
//! `docs/architecture/data-model.md` lists the
//! tables, which of them are rebuilt from events, and the triggers that guard them.
//!
//! Every port call takes the one connection behind a mutex. A commit is a single
//! `BEGIN IMMEDIATE` transaction, so it lands whole or not at all.

mod analytics;
mod archive;
mod audit;
mod blind_test;
mod index;
mod jobs;
mod keys;
mod learning;
mod library;
mod migrate;
mod offers;
mod pilot;
mod policy;
mod project;
mod reminders;
mod shred;
mod suggestions;
mod vec;
mod work_pack;

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

use kotev_app::ports::{Digest, PortError, PortErrorKind, PortResult};
use rusqlite::{Connection, ErrorCode, OpenFlags, OptionalExtension};
use zeroize::Zeroizing;

pub use analytics::{
    AiModelTelemetrySummary, AiTelemetryEvent, AutomationHygieneSummary, ChannelDeliveryMetric, DeptRoiRollup,
    JobQueueSummary, MIN_ROI_COHORT_TENDERS, OperationalAnalytics, PolishRoiSummary, RAPID_ACCEPT_THRESHOLD_MS,
    ReminderSlaSummary, StoredEvalRun, TenderReadinessPoint,
};
pub use archive::{NewOcrRun, ProvenSetHandover, ProvenSetItem, StoredOcrRun, TenderPageProvenance};
pub use audit::AuditVerification;
pub use blind_test::{BlindPack, BlindScore};
pub use index::{EMBEDDING_DIM, IndexedChunk, IndexedPolicyFile, NewChunk, NotedFile, SourceFile};
pub use jobs::{Job, JobId};
pub use keys::{PIN_CORRUPT, SHRED_INCOMPLETE, SHREDDED};
pub use library::{InstalledLibrary, LibraryHit, LibrarySource, NewLibrarySource, OLDER_LIBRARY};
pub use offers::{NameSearch, Offer, OfferList};
pub use pilot::{
    FolderRuleKind, HeritageFolderRule, InAppAlert, NewMatchRating, StoredMatchRating, StoredNotificationAddress,
    StoredReleaseFile, SuccessLogEntry, TenderOutcome,
};
pub use policy::{SignedNames, StatusSwitch};
pub use reminders::{
    Claim, LoggedAttempt, NewReminder, ReminderAttempt, ReminderRow, ReminderSlot, StagedKind, StagedTrigger,
};
pub use suggestions::{
    PendingDecisionTrail, StepKind, StoredSuggestion, SuggestionDecision, SuggestionStep, TransferredDecision,
};

/// The local store. It implements `WorkPackStore`, `SectionFiles`, `AuditLog`, `ChunkIndex`,
/// `LocalPolicy`, and from `kotev-crypto` the `KeyVault` and the `PinStore`.
///
/// File-backed stores keep a dedicated read-only WAL connection alongside the writer so analytics,
/// audit reads, and hybrid search do not block behind write transactions. Lock acquisition order
/// is always `conn` then `read_conn` to prevent deadlocks during FR-74 lock/unlock sealing.
pub struct Store {
    path: Option<PathBuf>,
    conn: Mutex<Option<Connection>>,
    read_conn: Mutex<Option<Connection>>,
    digest: Arc<dyn Digest>,
}

/// More events of this PC wait for the Work Pack than the person who destroys its data was told.
pub const MORE_WAIT: PortError = PortError::new(PortErrorKind::Conflict, "more events wait than were told");

impl fmt::Debug for Store {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Store").finish_non_exhaustive()
    }
}

impl Store {
    /// Opens or creates the store file, unlocks it with a 32-byte raw key and brings its schema
    /// up to date. The key is used as key material directly, never stretched from a passphrase.
    /// A wrong key fails with `PortErrorKind::Denied`.
    pub fn open(path: &Path, key: &[u8; 32], digest: Arc<dyn Digest>) -> PortResult<Self> {
        let conn = Self::open_file_conn(path, key, true)?;
        let read_conn = Self::open_read_conn(path, key)?;
        Ok(Self {
            path: Some(path.to_path_buf()),
            conn: Mutex::new(Some(conn)),
            read_conn: Mutex::new(Some(read_conn)),
            digest,
        })
    }

    /// A store in memory, for tests. Nothing reaches the disk, so nothing is encrypted.
    pub fn open_in_memory(digest: Arc<dyn Digest>) -> PortResult<Self> {
        let conn = Connection::open_in_memory().map_err(db("open the store in memory"))?;
        let conn = Self::init_conn(conn, true)?;
        Ok(Self { path: None, conn: Mutex::new(Some(conn)), read_conn: Mutex::new(None), digest })
    }

    /// Closes both writer and reader SQLCipher connections for file-backed stores when the app is
    /// locked (FR-74), releasing SQLCipher's page caches and key contexts until [`Self::reopen_connection`].
    pub fn seal_connection(&self) -> PortResult<()> {
        if self.path.is_none() {
            return Ok(());
        }
        let mut guard =
            self.conn.lock().map_err(|_| PortError::new(PortErrorKind::Unavailable, "the store lock is poisoned"))?;
        self.seal(&mut guard)
    }

    fn seal(&self, writer: &mut Option<Connection>) -> PortResult<()> {
        let mut read_guard = self
            .read_conn
            .lock()
            .map_err(|_| PortError::new(PortErrorKind::Unavailable, "the store read lock is poisoned"))?;
        *read_guard = None;
        *writer = None;
        Ok(())
    }

    /// Wipes the index of past bids and closes the store, before its file is deleted. It refuses while more events of this
    /// PC wait for the Work Pack than `told`, the number that a person knows to be lost. No write comes between the count
    /// and the end. With `None` the person was told that nobody can count them. A store that an earlier try closed holds
    /// nothing up.
    pub fn close_for_good(&self, told: Option<u32>) -> PortResult<()> {
        let mut guard =
            self.conn.lock().map_err(|_| PortError::new(PortErrorKind::Unavailable, "the store lock is poisoned"))?;
        if let Some(conn) = guard.as_mut() {
            match (work_pack::unsent_in(conn), told) {
                (Ok(unsent), _) if unsent > told.unwrap_or(0) => return Err(MORE_WAIT),
                (Err(error), Some(_)) => return Err(error),
                _ => {}
            }
            let _ = self.wipe_index(conn);
        }
        if self.path.is_none() { Ok(()) } else { self.seal(&mut guard) }
    }

    pub fn reopen_connection(&self, key: &[u8; 32]) -> PortResult<()> {
        let Some(path) = self.path.as_deref() else {
            return Ok(());
        };
        let mut guard =
            self.conn.lock().map_err(|_| PortError::new(PortErrorKind::Unavailable, "the store lock is poisoned"))?;
        let mut read_guard = self
            .read_conn
            .lock()
            .map_err(|_| PortError::new(PortErrorKind::Unavailable, "the store read lock is poisoned"))?;
        if guard.is_some() && read_guard.is_some() {
            return Ok(());
        }
        let conn = Self::open_file_conn(path, key, false)?;
        let read_conn = Self::open_read_conn(path, key)?;
        *guard = Some(conn);
        *read_guard = Some(read_conn);
        Ok(())
    }

    pub fn is_sealed(&self) -> bool {
        self.conn.lock().map_or(true, |g| g.is_none())
    }

    fn open_file_conn(path: &Path, key: &[u8; 32], run_migrations: bool) -> PortResult<Connection> {
        wait_for_sqlcipher();
        let conn = Connection::open(path).map_err(db("open the store file"))?;
        conn.busy_timeout(Duration::from_secs(5)).map_err(db("set the store busy timeout"))?;
        conn.execute_batch(&key_pragma(key)).map_err(db("set the store key"))?;
        Self::init_conn(conn, run_migrations)
    }

    fn open_read_conn(path: &Path, key: &[u8; 32]) -> PortResult<Connection> {
        wait_for_sqlcipher();
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let conn = Connection::open_with_flags(path, flags).map_err(db("open the store reader"))?;
        conn.busy_timeout(Duration::from_secs(5)).map_err(db("set the store reader busy timeout"))?;
        conn.execute_batch(&key_pragma(key)).map_err(db("set the store reader key"))?;
        conn.query_row("SELECT count(*) FROM sqlite_schema", [], |row| row.get::<_, i64>(0))
            .map_err(db("verify the store reader schema"))?;
        conn.pragma_update(None, "query_only", true).map_err(db("enable query_only on store reader"))?;
        set_page_cache(&conn)?;
        conn.set_prepared_statement_cache_capacity(128);
        vec::register(&conn)?;
        Ok(conn)
    }

    fn init_conn(mut conn: Connection, run_migrations: bool) -> PortResult<Connection> {
        let cipher: Option<String> =
            conn.query_row("PRAGMA cipher_version", [], |row| row.get(0)).optional().map_err(db("read the cipher"))?;
        if cipher.is_none_or(|version| version.is_empty()) {
            return Err(PortError::new(PortErrorKind::Denied, "the store was built without SQLCipher"));
        }
        conn.query_row("SELECT count(*) FROM sqlite_schema", [], |row| row.get::<_, i64>(0)).map_err(|e| {
            if e.sqlite_error_code() == Some(ErrorCode::NotADatabase) {
                PortError::new(PortErrorKind::Denied, "the store key does not open the file")
            } else {
                db("read the store schema")(e)
            }
        })?;
        conn.pragma_update(None, "foreign_keys", true).map_err(db("enable foreign keys"))?;
        let secure_delete: i64 = conn
            .pragma_update_and_check(None, "secure_delete", "ON", |row| row.get(0))
            .map_err(db("enable secure delete"))?;
        if secure_delete != 1 {
            return Err(PortError::new(PortErrorKind::Denied, "the store cannot overwrite deleted rows"));
        }
        conn.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get::<_, String>(0))
            .map_err(db("enable WAL"))?;
        set_page_cache(&conn)?;
        conn.set_prepared_statement_cache_capacity(128);
        vec::register(&conn)?;
        if run_migrations {
            migrate::to_latest(&mut conn)?;
            jobs::requeue_interrupted(&conn)?;
        }
        Ok(conn)
    }

    pub(crate) fn with_conn<T>(&self, f: impl FnOnce(&mut Connection) -> PortResult<T>) -> PortResult<T> {
        let mut guard =
            self.conn.lock().map_err(|_| PortError::new(PortErrorKind::Unavailable, "the store lock is poisoned"))?;
        let conn = guard.as_mut().ok_or_else(|| PortError::new(PortErrorKind::Denied, "the store is locked"))?;
        f(conn)
    }

    pub(crate) fn with_read_conn<T>(&self, f: impl FnOnce(&Connection) -> PortResult<T>) -> PortResult<T> {
        if self.path.is_none() {
            return self.with_conn(|conn| f(conn));
        }
        let guard = self
            .read_conn
            .lock()
            .map_err(|_| PortError::new(PortErrorKind::Unavailable, "the store read lock is poisoned"))?;
        let conn = guard.as_ref().ok_or_else(|| PortError::new(PortErrorKind::Denied, "the store is locked"))?;
        f(conn)
    }

    /// Runs `PRAGMA wal_checkpoint(TRUNCATE)` while briefly holding the read-connection lock
    /// (always acquired after the writer lock) so no active reader can pin WAL frames during a shred.
    pub(crate) fn empty_the_log_quiesced(&self, writer: &Connection) -> PortResult<()> {
        let _read_guard = self
            .read_conn
            .lock()
            .map_err(|_| PortError::new(PortErrorKind::Unavailable, "the store read lock is poisoned"))?;
        keys::empty_the_log(writer)
    }
}

/// The most memory that each connection keeps for decrypted pages. A search in 200,000 passages reads 28 MiB of codes
/// (ADR-0095). SQLCipher's default of 2 MiB would drop them while the same search still needs them.
const PAGE_CACHE_KIB: i64 = -65_536;

fn set_page_cache(conn: &Connection) -> PortResult<()> {
    conn.pragma_update(None, "cache_size", PAGE_CACHE_KIB).map_err(db("set the store page cache"))
}

/// `PRAGMA key` with the key as a raw hex blob, held in memory that is wiped on drop.
/// SQLite 3.54 marks itself initialised and only then runs SQLCipher's own initialisation, so a
/// key set on another thread in between is refused as "sqlcipher not initialized". Every store
/// therefore waits, once per process, until a throwaway in-memory connection accepts a key.
fn wait_for_sqlcipher() {
    static READY: Once = Once::new();
    READY.call_once(|| {
        for _ in 0..1000 {
            if let Ok(conn) = Connection::open_in_memory()
                && conn.execute_batch(&key_pragma(&[0; 32])).is_ok()
            {
                // Process-global SQLCipher setting: keep stderr clean of failed page checks.
                let _ = conn.pragma_update_and_check(None, "cipher_log_level", "NONE", |_| Ok(()));
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    });
}

fn key_pragma(key: &[u8; 32]) -> Zeroizing<String> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    // Sized up front so the buffer never reallocates and leaves a copy of the key behind.
    let mut sql = Zeroizing::new(String::with_capacity(96));
    sql.push_str("PRAGMA key = \"x'");
    for byte in key {
        sql.push(char::from(HEX[usize::from(byte >> 4)]));
        sql.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    sql.push_str("'\";");
    sql
}

/// Maps a `SQLite` error to a port error that names only the step that failed.
fn db(context: &'static str) -> impl Fn(rusqlite::Error) -> PortError {
    move |error| {
        let kind = match &error {
            rusqlite::Error::SqliteFailure(failure, _) => match failure.code {
                // Constraint covers CHECK, UNIQUE, foreign keys and every trigger's RAISE(ABORT).
                ErrorCode::ConstraintViolation => PortErrorKind::Conflict,
                ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt => PortErrorKind::Corrupt,
                ErrorCode::PermissionDenied | ErrorCode::ReadOnly => PortErrorKind::Denied,
                _ => PortErrorKind::Unavailable,
            },
            rusqlite::Error::FromSqlConversionFailure(..)
            | rusqlite::Error::InvalidColumnType(..)
            | rusqlite::Error::IntegralValueOutOfRange(..) => PortErrorKind::Corrupt,
            _ => PortErrorKind::Unavailable,
        };
        PortError::new(kind, context)
    }
}

fn encoding_error() -> PortError {
    PortError::new(PortErrorKind::Invalid, "a value could not be encoded for the store")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_pragma_is_the_raw_hex_form() {
        let mut key = [0u8; 32];
        key[0] = 0xab;
        key[31] = 0x01;
        let sql = key_pragma(&key);
        assert_eq!(sql.as_str(), format!("PRAGMA key = \"x'ab{}01'\";", "00".repeat(30)));
    }
}
