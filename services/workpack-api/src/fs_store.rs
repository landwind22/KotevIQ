//! A [`Store`] on the local filesystem: one folder per Work Pack.
//!
//! ```text
//! <root>/tmp/<n>                                 writes that have not been committed
//! <root>/workpacks/<workpack_id>/events/...      the objects, under their names
//! <root>/deleted/<workpack_id>                   an empty marker: deleted, takes nothing new
//! ```
//!
//! An object is written to a temporary file, flushed, and then hard-linked under its name.
//! A link never replaces a file, so two writers of one name cannot overwrite each other, and
//! a reader sees a whole object or none. An object's modification time is its `stored_at`.
//! Every path is built from a [`WorkpackId`] and an [`ObjectName`], never from request text.
//!
//! A marker in `deleted` is stronger than a folder in `workpacks`. The store deletes a Work Pack that has
//! both when it opens.
//!
//! The server needs a filesystem with millisecond file times (ext4, XFS) and Unix
//! directory flushing.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kotev_domain::ids::WorkpackId;

use crate::canonical;
use crate::store::{IndexEntry, ObjectName, Put, Store, StoreError, next_stored_at};

const TMP: &str = "tmp";
const WORKPACKS: &str = "workpacks";
const DELETED: &str = "deleted";
/// How much of a stored object is read at a time to compare it with an upload.
const COMPARE_PIECE: usize = 64 * 1024;
/// Uploads are refused below this much free space. A deletion then still has room for its marker,
/// and the operator has time to act.
pub const MIN_FREE_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Debug, Default)]
struct WorkpackCommitState {
    newest_stored_at: Option<u64>,
}

/// A [`Store`] in a local folder.
#[derive(Debug)]
pub struct FsStore {
    root: PathBuf,
    commit_locks: Mutex<HashMap<WorkpackId, Weak<Mutex<WorkpackCommitState>>>>,
    next_temp: AtomicU64,
    min_free: u64,
}

impl FsStore {
    /// Opens the store at `root`, creating its folders. Temporary files left by a write that
    /// never committed are removed, and so are the objects of a Work Pack that has a marker. Objects that a restore gave one
    /// time get different ones.
    pub fn open(root: &Path) -> Result<Self, StoreError> {
        for folder in [TMP, WORKPACKS, DELETED] {
            fs::create_dir_all(root.join(folder))?;
        }
        for leftover in fs::read_dir(root.join(TMP))? {
            fs::remove_file(leftover?.path())?;
        }
        for marker in fs::read_dir(root.join(DELETED))? {
            let marker = marker?.file_name();
            if marker.to_str().and_then(canonical::<WorkpackId>).is_some() {
                remove_dir_if_there(&root.join(WORKPACKS).join(marker))?;
            }
        }
        sync_dir(&root.join(WORKPACKS))?;
        let store = Self {
            root: root.to_path_buf(),
            commit_locks: Mutex::new(HashMap::new()),
            next_temp: AtomicU64::new(0),
            min_free: MIN_FREE_BYTES,
        };
        store.part_equal_times()?;
        Ok(store)
    }

    /// A backup that keeps whole seconds only gives several objects one time. A client that reads the index in pages would
    /// then miss those behind the end of a page. The files keep their new times, because a grant that is taken out must
    /// not move the others between two pages. A crash that loses them costs nothing: the next start does this again.
    fn part_equal_times(&self) -> io::Result<()> {
        for folder in fs::read_dir(self.root.join(WORKPACKS))? {
            let Some(workpack_id) = folder?.file_name().to_str().and_then(canonical::<WorkpackId>) else { continue };
            let mut newest = None;
            for entry in self.scan(workpack_id)? {
                let stored_at = next_stored_at(entry.stored_at, newest);
                if stored_at != entry.stored_at {
                    let path = self.workpack_dir(workpack_id).join(entry.name.to_string());
                    let file = OpenOptions::new().write(true).open(path)?;
                    file.set_modified(UNIX_EPOCH + Duration::from_millis(stored_at))?;
                }
                newest = Some(stored_at);
            }
        }
        Ok(())
    }

    /// The same store with another limit than [`MIN_FREE_BYTES`].
    #[must_use]
    pub fn with_min_free(self, min_free: u64) -> Self {
        Self { min_free, ..self }
    }

    fn has_room_for(&self, length: usize) -> io::Result<bool> {
        let needed = self.min_free.saturating_add(u64::try_from(length).unwrap_or(u64::MAX));
        Ok(free_space(&self.root.join(TMP))?.is_none_or(|free| free >= needed))
    }

    fn workpack_lock(&self, workpack_id: WorkpackId) -> Arc<Mutex<WorkpackCommitState>> {
        let mut map = self.commit_locks.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(existing) = map.get(&workpack_id).and_then(Weak::upgrade) {
            return existing;
        }
        if map.len() >= 1024 {
            map.retain(|_, weak| weak.strong_count() > 0);
        }
        let lock = Arc::new(Mutex::new(WorkpackCommitState::default()));
        map.insert(workpack_id, Arc::downgrade(&lock));
        lock
    }

    fn workpack_dir(&self, workpack_id: WorkpackId) -> PathBuf {
        self.root.join(WORKPACKS).join(workpack_id.to_string())
    }

    fn tombstone(&self, workpack_id: WorkpackId) -> PathBuf {
        self.root.join(DELETED).join(workpack_id.to_string())
    }

    fn is_deleted(&self, workpack_id: WorkpackId) -> io::Result<bool> {
        self.tombstone(workpack_id).try_exists()
    }

    /// Every entry of a Work Pack, oldest first. Files that are not ours are skipped.
    fn scan(&self, workpack_id: WorkpackId) -> io::Result<Vec<IndexEntry>> {
        let mut entries = Vec::new();
        let folders = match fs::read_dir(self.workpack_dir(workpack_id)) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(entries),
            folders => folders?,
        };
        for folder in folders {
            let folder = match folder {
                Ok(entry) => entry,
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            let Some(folder_name) = folder.file_name().to_str().map(str::to_owned) else { continue };
            let is_dir = match folder.file_type() {
                Ok(ft) => ft.is_dir(),
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            if !is_dir {
                continue;
            }
            let files = match fs::read_dir(folder.path()) {
                Ok(files) => files,
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            for file in files {
                let file = match file {
                    Ok(entry) => entry,
                    Err(error) if error.kind() == ErrorKind::NotFound => continue,
                    Err(error) => return Err(error),
                };
                let name =
                    file.file_name().to_str().and_then(|file| ObjectName::parse(&format!("{folder_name}/{file}")));
                let Some(name) = name else { continue };
                let metadata = match file.metadata() {
                    Err(error) if error.kind() == ErrorKind::NotFound => continue,
                    metadata => metadata?,
                };
                entries.push(IndexEntry { name, size: metadata.len(), stored_at: millis(metadata.modified()?) });
            }
        }
        entries.sort_by_key(|entry| (entry.stored_at, entry.name.to_string()));
        Ok(entries)
    }

    fn write_and_commit(
        &self,
        workpack_id: WorkpackId,
        path: &Path,
        temp: &Path,
        bytes: &[u8],
        now: u64,
    ) -> io::Result<Put> {
        if self.is_deleted(workpack_id)? {
            return Ok(Put::WorkpackDeleted);
        }
        if let Some(outcome) = compare(path, bytes)? {
            return Ok(outcome);
        }
        if !self.has_room_for(bytes.len())? {
            return Err(ErrorKind::StorageFull.into());
        }
        let mut file = OpenOptions::new().write(true).create_new(true).open(temp)?;
        file.write_all(bytes)?;

        let wp_lock = self.workpack_lock(workpack_id);
        let mut state = wp_lock.lock().unwrap_or_else(PoisonError::into_inner);
        if self.is_deleted(workpack_id)? {
            return Ok(Put::WorkpackDeleted);
        }
        let known = match state.newest_stored_at {
            Some(known) => Some(known),
            None => self.scan(workpack_id)?.last().map(|entry| entry.stored_at),
        };
        let stored_at = next_stored_at(now, known);
        file.set_modified(UNIX_EPOCH + Duration::from_millis(stored_at))?;
        file.sync_all()?;
        let folder = path.parent().ok_or(ErrorKind::InvalidInput)?;
        create_dir_durably(folder)?;
        match fs::hard_link(temp, path) {
            Ok(()) => {
                sync_dir(folder)?;
                state.newest_stored_at = Some(stored_at);
                Ok(Put::Created)
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                Ok(compare(path, bytes)?.unwrap_or(Put::Conflict))
            }
            Err(error) => Err(error),
        }
    }
}

impl Store for FsStore {
    fn put(&self, workpack_id: WorkpackId, name: ObjectName, bytes: &[u8], now: u64) -> Result<Put, StoreError> {
        let temp = self.root.join(TMP).join(self.next_temp.fetch_add(1, Ordering::Relaxed).to_string());
        let path = self.workpack_dir(workpack_id).join(name.to_string());
        let outcome = self.write_and_commit(workpack_id, &path, &temp, bytes, now);
        // The committed object is a second link to this file, so removing the name loses
        // nothing. A failure here leaves a file that the next `open` removes.
        let _ = fs::remove_file(&temp);
        Ok(outcome?)
    }

    fn size(&self, workpack_id: WorkpackId, name: ObjectName) -> Result<Option<u64>, StoreError> {
        if self.is_deleted(workpack_id)? {
            return Ok(None);
        }
        match fs::metadata(self.workpack_dir(workpack_id).join(name.to_string())) {
            Ok(metadata) => Ok(Some(metadata.len())),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    fn get(&self, workpack_id: WorkpackId, name: ObjectName) -> Result<Option<Vec<u8>>, StoreError> {
        if self.is_deleted(workpack_id)? {
            return Ok(None);
        }
        match fs::read(self.workpack_dir(workpack_id).join(name.to_string())) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    fn index(&self, workpack_id: WorkpackId, after: Option<u64>, limit: usize) -> Result<Vec<IndexEntry>, StoreError> {
        if self.is_deleted(workpack_id)? {
            return Ok(Vec::new());
        }
        let scanned = match self.scan(workpack_id) {
            Ok(entries) => entries,
            Err(_) if self.is_deleted(workpack_id)? => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        if self.is_deleted(workpack_id)? {
            return Ok(Vec::new());
        }
        Ok(scanned.into_iter().filter(|entry| after.is_none_or(|after| entry.stored_at > after)).take(limit).collect())
    }

    fn set_aside(&self, workpack_id: WorkpackId, name: ObjectName, seen: &[u8]) -> Result<(), StoreError> {
        let path = self.workpack_dir(workpack_id).join(name.to_string());
        let wp_lock = self.workpack_lock(workpack_id);
        let _commits = wp_lock.lock().unwrap_or_else(PoisonError::into_inner);
        match fs::read(&path) {
            Ok(stored) if stored == seen => {}
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error.into()),
            _ => return Ok(()),
        }
        fs::remove_file(&path)?;
        sync_dir(path.parent().ok_or(StoreError(ErrorKind::InvalidInput))?)?;
        Ok(())
    }

    fn delete(&self, workpack_id: WorkpackId) -> Result<(), StoreError> {
        // The marker goes down under this Work Pack's commit lock, so no commit can land after it.
        {
            let wp_lock = self.workpack_lock(workpack_id);
            let mut state = wp_lock.lock().unwrap_or_else(PoisonError::into_inner);
            File::create(self.tombstone(workpack_id))?.sync_all()?;
            sync_dir(&self.root.join(DELETED))?;
            state.newest_stored_at = None;
        }
        // Reads check the marker first, so a crash part-way through leaves nothing readable,
        // and a repeated delete finishes the job.
        remove_dir_if_there(&self.workpack_dir(workpack_id))?;
        sync_dir(&self.root.join(WORKPACKS))?;
        let mut map = self.commit_locks.lock().unwrap_or_else(PoisonError::into_inner);
        map.remove(&workpack_id);
        Ok(())
    }

    fn ready(&self) -> Result<(), StoreError> {
        if self.has_room_for(0)? { Ok(()) } else { Err(StoreError(ErrorKind::StorageFull)) }
    }

    fn free_bytes(&self) -> Option<u64> {
        free_space(&self.root.join(TMP)).ok().flatten()
    }
}

/// What a put of `bytes` finds under `path`, or `None` when nothing is there. It reads in pieces,
/// so a large object is never in memory twice.
fn compare(path: &Path, bytes: &[u8]) -> io::Result<Option<Put>> {
    let mut stored = match File::open(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        file => file?,
    };
    if stored.metadata()?.len() != u64::try_from(bytes.len()).unwrap_or(u64::MAX) {
        return Ok(Some(Put::Conflict));
    }
    let mut piece = vec![0; COMPARE_PIECE];
    for expected in bytes.chunks(COMPARE_PIECE) {
        let piece = &mut piece[..expected.len()];
        stored.read_exact(piece)?;
        if piece != expected {
            return Ok(Some(Put::Conflict));
        }
    }
    Ok(Some(Put::AlreadyStored))
}

fn remove_dir_if_there(dir: &Path) -> io::Result<()> {
    match fs::remove_dir_all(dir) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// The space that this process may still fill. It fails when the folder is gone, or when its
/// filesystem takes no writes.
#[cfg(unix)]
fn free_space(dir: &Path) -> io::Result<Option<u64>> {
    let filesystem = rustix::fs::statvfs(dir)?;
    if filesystem.f_flag.contains(rustix::fs::StatVfsMountFlags::RDONLY) {
        return Err(ErrorKind::ReadOnlyFilesystem.into());
    }
    Ok(Some(filesystem.f_bavail.saturating_mul(filesystem.f_frsize)))
}

/// The service is hosted on Linux. Elsewhere this only checks that the folder is there.
#[cfg(not(unix))]
fn free_space(dir: &Path) -> io::Result<Option<u64>> {
    fs::metadata(dir).map(|_| None)
}

fn millis(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
}

/// Flushes a folder's entries, so a file created or linked in it survives a power cut.
#[cfg(unix)]
fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

/// Windows cannot open a folder as a file. The service is hosted on Linux, so elsewhere this
/// only checks that the folder is there, and the flush is lost.
#[cfg(not(unix))]
fn sync_dir(dir: &Path) -> io::Result<()> {
    fs::metadata(dir).map(drop)
}

/// Creates `dir` and any missing parents, flushing each parent that gained an entry.
fn create_dir_durably(dir: &Path) -> io::Result<()> {
    if dir.try_exists()? {
        return Ok(());
    }
    let parent = dir.parent().ok_or(ErrorKind::InvalidInput)?;
    create_dir_durably(parent)?;
    match fs::create_dir(dir) {
        Err(error) if error.kind() != ErrorKind::AlreadyExists => return Err(error),
        _ => {}
    }
    sync_dir(parent)
}
