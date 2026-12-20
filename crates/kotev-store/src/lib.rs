//! The encrypted local store: one SQLCipher file per OS user per PC.
//!
//! It holds every Work Pack's event log and upload outbox, the read models rebuilt from the
//! events, the hash-chained audit log, the keyword and vector index over this PC's own files,
//! the resumable job queue, the local policy, the tender content keys this PC holds and the
//! Authority key it has pinned, this PC's copies of section files, and the reminder rows with
//! the log of every attempt to send one (`reminders.rs`). Shredding a tender
//! deletes all of it for that Work Pack and leaves a tombstone (`shred.rs`).
//! `docs/architecture/data-model.md` lists the
//! tables, which of them are rebuilt from events, and the triggers that guard them.
//!
//! Every port call takes the one connection behind a mutex. A commit is a single
//! `BEGIN IMMEDIATE` transaction, so it lands whole or not at all.

mod audit;
mod index;
mod jobs;
mod keys;
mod migrate;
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
use rusqlite::{Connection, ErrorCode, OptionalExtension};
use zeroize::Zeroizing;

pub use index::{EMBEDDING_DIM, IndexedChunk, NewChunk, SourceFile};
pub use jobs::{Job, JobId};
pub use keys::{PIN_CORRUPT, SHRED_INCOMPLETE, SHREDDED};
pub use pilot::{
    FolderRuleKind, HeritageFolderRule, InAppAlert, NewMatchRating, StoredMatchRating, StoredNotificationAddress,
    StoredReleaseFile, SuccessLogEntry, TenderOutcome,
};
pub use reminders::{Claim, LoggedAttempt, NewReminder, ReminderAttempt, ReminderRow, ReminderSlot};
pub use suggestions::{StoredSuggestion, SuggestionDecision};

/// The local store. It implements `WorkPackStore`, `SectionFiles`, `AuditLog`, `ChunkIndex`,
/// `LocalPolicy`, and from `kotev-crypto` the `KeyVault` and the `PinStore`.
pub struct Store {
    path: Option<PathBuf>,
    conn: Mutex<Option<Connection>>,
    digest: Arc<dyn Digest>,
}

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
        Ok(Self { path: Some(path.to_path_buf()), conn: Mutex::new(Some(conn)), digest })
    }

    /// A store in memory, for tests. Nothing reaches the disk, so nothing is encrypted.
    pub fn open_in_memory(digest: Arc<dyn Digest>) -> PortResult<Self> {
        let conn = Connection::open_in_memory().map_err(db("open the store in memory"))?;
        let conn = Self::init_conn(conn, true)?;
        Ok(Self { path: None, conn: Mutex::new(Some(conn)), digest })
    }

    /// Closes the live SQLCipher connection for file-backed stores when the app is locked (FR-74),
    /// releasing SQLCipher's in-memory page cache and key context until [`Self::reopen_connection`].
    pub fn seal_connection(&self) -> PortResult<()> {
        if self.path.is_none() {
            return Ok(());
        }
        let mut guard =
            self.conn.lock().map_err(|_| PortError::new(PortErrorKind::Unavailable, "the store lock is poisoned"))?;
        *guard = None;
        Ok(())
    }

    pub fn reopen_connection(&self, key: &[u8; 32]) -> PortResult<()> {
        let Some(path) = self.path.as_deref() else {
            return Ok(());
        };
        let mut guard =
            self.conn.lock().map_err(|_| PortError::new(PortErrorKind::Unavailable, "the store lock is poisoned"))?;
        if guard.is_some() {
            return Ok(());
        }
        let conn = Self::open_file_conn(path, key, false)?;
        *guard = Some(conn);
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
