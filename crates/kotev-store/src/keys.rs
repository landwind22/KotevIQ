//! Key material in the encrypted store: the tender content keys (`KeyVault`) and the pinned
//! Authority key with its newest device directory (`PinStore`).
//!
//! # What shredding guarantees
//!
//! After `delete` or `shred` returns, no page of the database file and no frame of its
//! write-ahead log holds the key. Three things make that true, and a test reads every page
//! back to check it:
//!
//! - `PRAGMA secure_delete = ON` (set when the store opens) overwrites the deleted row with
//!   zeros instead of leaving it in the page's free space;
//! - `content_key` has no rowid, so the key is in one b-tree and nowhere else;
//! - a `TRUNCATE` checkpoint then copies the zeroed page into the database file and cuts the
//!   write-ahead log to zero bytes, because the log still held the page as it was before.
//!
//! What can remain is outside the file: disk blocks the file system freed without
//! overwriting (the truncated log's old blocks, or blocks an SSD remapped), and any earlier
//! copy or backup of the file. Those are ciphertext under the store key. Full-disk encryption
//! and not backing up the store file are the measures for them.

use std::collections::BTreeMap;

use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use kotev_crypto::content_key::ContentKeyId;
use kotev_crypto::enrolment::{PinStore, Pinned};
use kotev_crypto::vault::{KEY_CONFLICT, VAULT_CORRUPT};
use kotev_crypto::{ContentKey, KeyVault, VerifyingKey};
use kotev_domain::ids::DeviceId;
use kotev_domain::ids::WorkpackId;
use kotev_domain::time::UtcMillis;
use rusqlite::{Connection, OptionalExtension, params};
use zeroize::Zeroizing;

use crate::{Store, db, shred};

/// The write-ahead log could not be emptied, so an earlier page image may still hold the key.
/// The delete itself is done. Running it again is safe.
pub const SHRED_INCOMPLETE: PortError =
    PortError::new(PortErrorKind::Unavailable, "the write-ahead log could not be emptied after a key delete");
/// The Work Pack was shredded on this PC, so no key of it is kept.
pub const SHREDDED: PortError = PortError::new(PortErrorKind::Denied, "the work pack was shredded on this PC");
/// The stored pin is not a public key, an organisation ID and a serial.
pub const PIN_CORRUPT: PortError = PortError::new(PortErrorKind::Corrupt, "pinned directory row");

impl KeyVault for Store {
    /// A Work Pack this PC has shredded holds no key again.
    fn store(&self, key: &ContentKey) -> PortResult<()> {
        self.with_conn(|conn| {
            let (id, bytes) = (key.id(), key.to_keystore_bytes());
            if shred::tombstone(conn, id.workpack_id)?.is_some() {
                return Err(SHREDDED);
            }
            match read_key(conn, id)? {
                Some(held) if *held == *bytes => Ok(()),
                Some(_) => Err(KEY_CONFLICT),
                None => conn
                    .execute(
                        "INSERT INTO content_key (workpack_id, epoch, key) VALUES (?1, ?2, ?3)",
                        params![id.workpack_id.to_string(), id.epoch, &bytes[..]],
                    )
                    .map(|_| ())
                    .map_err(db("store a content key")),
            }
        })
    }

    fn load(&self, id: ContentKeyId) -> PortResult<Option<ContentKey>> {
        self.with_conn(|conn| Ok(read_key(conn, id)?.map(|bytes| ContentKey::from_keystore_bytes(id, &bytes))))
    }

    fn delete(&self, id: ContentKeyId) -> PortResult<()> {
        self.with_conn(|conn| {
            conn.execute(
                "DELETE FROM content_key WHERE workpack_id = ?1 AND epoch = ?2",
                params![id.workpack_id.to_string(), id.epoch],
            )
            .map_err(db("delete a content key"))?;
            self.empty_the_log_quiesced(conn)
        })
    }

    /// Deletes every key held for the Work Pack, whatever its epoch, in one statement.
    fn shred(&self, workpack_id: WorkpackId, _latest_epoch: u32) -> PortResult<()> {
        self.with_conn(|conn| {
            conn.execute("DELETE FROM content_key WHERE workpack_id = ?1", [workpack_id.to_string()])
                .map_err(db("shred a work pack's keys"))?;
            self.empty_the_log_quiesced(conn)
        })
    }
}

fn read_key(conn: &Connection, id: ContentKeyId) -> PortResult<Option<Zeroizing<[u8; 32]>>> {
    conn.query_row(
        "SELECT key FROM content_key WHERE workpack_id = ?1 AND epoch = ?2",
        params![id.workpack_id.to_string(), id.epoch],
        // Copied straight from the row into memory that wipes itself.
        |row| Ok(row.get_ref(0)?.as_blob().ok().and_then(|blob| <[u8; 32]>::try_from(blob).ok()).map(Zeroizing::new)),
    )
    .optional()
    .map_err(db("read a content key"))?
    .map(|key| key.ok_or(VAULT_CORRUPT))
    .transpose()
}

/// Copies every changed page into the database file and cuts the log to zero bytes. Until
/// then the log holds the page as it was before the delete, key included.
pub(crate) fn empty_the_log(conn: &Connection) -> PortResult<()> {
    let blocked: i64 =
        conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0)).map_err(|_| SHRED_INCOMPLETE)?;
    if blocked == 0 { Ok(()) } else { Err(SHRED_INCOMPLETE) }
}

impl PinStore for Store {
    fn pinned(&self) -> PortResult<Option<Pinned>> {
        self.with_conn(|conn| {
            let row: Option<(Vec<u8>, String, i64, Vec<u8>)> = conn
                .query_row(
                    "SELECT authority_key, org_id, serial, directory FROM pinned_directory WHERE id = 1",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )
                .optional()
                .map_err(db("read the pinned directory"))?;
            row.map(|(key, org_id, serial, directory)| {
                let key = <[u8; 32]>::try_from(key).map_err(|_| PIN_CORRUPT)?;
                Ok(Pinned {
                    authority: VerifyingKey::from_bytes(&key).map_err(|_| PIN_CORRUPT)?,
                    org_id: org_id.parse().map_err(|_| PIN_CORRUPT)?,
                    serial: u64::try_from(serial).map_err(|_| PIN_CORRUPT)?,
                    directory,
                })
            })
            .transpose()
        })
    }

    fn first_listed(&self) -> PortResult<BTreeMap<DeviceId, UtcMillis>> {
        self.with_conn(|conn| {
            let mut stmt = conn
                .prepare_cached("SELECT device_id, first_listed_at FROM device_listed")
                .map_err(db("read when devices were first listed"))?;
            let rows = stmt
                .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)))
                .map_err(db("read when devices were first listed"))?;
            rows.map(|row| {
                let (device_id, at) = row.map_err(db("read when a device was first listed"))?;
                Ok((device_id.parse().map_err(|_| PIN_CORRUPT)?, UtcMillis::new(at).map_err(|_| PIN_CORRUPT)?))
            })
            .collect()
        })
    }

    fn record_listed(&self, devices: &[DeviceId], at: UtcMillis) -> PortResult<()> {
        self.with_conn(|conn| {
            let tx = conn.transaction().map_err(db("begin recording listed devices"))?;
            for device_id in devices {
                tx.execute(
                    "INSERT INTO device_listed (device_id, first_listed_at) VALUES (?1, ?2) ON CONFLICT (device_id) DO NOTHING",
                    params![device_id.to_string(), at.get()],
                )
                .map_err(db("record a listed device"))?;
            }
            tx.commit().map_err(db("commit the listed devices"))
        })
    }

    fn pin(&self, pinned: &Pinned) -> PortResult<()> {
        let serial = i64::try_from(pinned.serial)
            .map_err(|_| PortError::new(PortErrorKind::Invalid, "directory serial too large for the store"))?;
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO pinned_directory (id, authority_key, org_id, serial, directory) VALUES (1, ?1, ?2, ?3, ?4)
                 ON CONFLICT (id) DO UPDATE SET authority_key = excluded.authority_key, org_id = excluded.org_id,
                     serial = excluded.serial, directory = excluded.directory",
                params![&pinned.authority.to_bytes()[..], pinned.org_id.to_string(), serial, pinned.directory],
            )
            .map(|_| ())
            .map_err(db("pin the directory"))
        })
    }
}
