//! The Phase 2 Work Pack: a folder the organisation chooses, such as a Syncthing share, a NAS
//! or a `OneDrive` folder.
//!
//! Each Work Pack is a subfolder named by its ID, holding `events/`, `objects/`, `keys/` and
//! `directory/`.
//! Files are immutable. A new file is written under a temporary name and linked into place,
//! which fails if the name exists, so no writer and no sync tool's merge can replace a version.
//! Bytes that no device stored under a name are set aside, renamed out of the listing, and the
//! PCs that hold the right bytes put them back. An entry of the wrong kind where a put goes, such
//! as a folder where a file belongs or a file or a link where a folder belongs, is set aside the
//! same way first, and a listing passes over a folder that something else replaced.
//! A path is built only from the Work Pack ID and an [`ObjectName`], never from a listed name.

use std::fs::{self, File, FileType, OpenOptions};
use std::io::{self, ErrorKind, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use kotev_app::ports::{Digest as _, ObjectName, PortError, PortErrorKind, PortResult, Transport};
use kotev_crypto::Sha256Digest;
use kotev_domain::ids::WorkpackId;

use crate::max_bytes as limit;

/// The folder, or a file in it, cannot be read or written now. A network share may be offline.
pub const FOLDER_UNAVAILABLE: PortError = PortError::new(PortErrorKind::Unavailable, "work pack folder unavailable");
/// The name is already stored with other content. Stored files are never replaced.
pub const OBJECT_EXISTS: PortError = PortError::new(PortErrorKind::Conflict, "object stored with other content");
/// The file is larger than any object of its kind.
pub const OBJECT_TOO_LARGE: PortError = PortError::new(PortErrorKind::Invalid, "object too large");
/// No file has this name.
pub const OBJECT_MISSING: PortError = PortError::new(PortErrorKind::NotFound, "object not in the folder");
/// Something other than a plain file or folder sits where the Work Pack keeps its files: a
/// link that could point outside the folder, or a folder where a file belongs. A put sets such an
/// entry aside first, and fails with this only when the operating system refuses to move it.
pub const NOT_PLAIN: PortError =
    PortError::new(PortErrorKind::Corrupt, "work pack entry is not a plain file or folder");
/// The operating system refuses this PC a folder inside a Work Pack: it may not enter, list or
/// write it. The shared folder itself answers, so this is not an outage.
pub const NO_ACCESS: PortError = PortError::new(PortErrorKind::Denied, "work pack folder refuses this pc");

/// The three subfolders of a Work Pack, one per kind of object.
const KIND_DIRS: [&str; 4] = ["directory", "events", "keys", "objects"];

/// A Work Pack stored in a shared folder.
#[derive(Debug, Clone)]
pub struct FolderTransport {
    root: PathBuf,
}

impl FolderTransport {
    /// `root` is the shared folder. It must already exist: if it is missing, the share is
    /// probably not mounted, and writing there would put the Work Pack on the local disk.
    pub fn new(root: PathBuf) -> PortResult<Self> {
        check_root(&root)?;
        Ok(Self { root })
    }

    /// The folder that holds `name` and the file's path. With `create`, missing Work Pack
    /// folders are made, but never the shared folder itself.
    fn locate(&self, workpack_id: WorkpackId, name: &ObjectName, create: bool) -> PortResult<(PathBuf, PathBuf)> {
        let (kind_dir, file) = name.as_str().split_once('/').ok_or(NOT_PLAIN)?;
        check_root(&self.root)?;
        let pack = self.root.join(workpack_id.to_string());
        let dir = pack.join(kind_dir);
        for level in [&pack, &dir] {
            if create {
                set_aside_unless(level, FileType::is_dir)?;
                if let Err(e) = fs::create_dir(level)
                    && e.kind() != ErrorKind::AlreadyExists
                {
                    // The Work Pack's own folder is made in the shared folder itself.
                    return Err(if level == &pack { FOLDER_UNAVAILABLE } else { inside(&e) });
                }
            }
            check_dir(level, OBJECT_MISSING)?;
        }
        let path = dir.join(file);
        Ok((dir, path))
    }
}

impl Transport for FolderTransport {
    fn put(&self, workpack_id: WorkpackId, name: &ObjectName, bytes: &[u8]) -> PortResult<()> {
        if bytes.len() > limit(name) {
            return Err(OBJECT_TOO_LARGE);
        }
        let (dir, path) = self.locate(workpack_id, name, true)?;
        set_aside_unless(&path, FileType::is_file)?;
        let temp = dir.join(temp_name());
        let linked = write_new(&temp, bytes).and_then(|()| match fs::hard_link(&temp, &path) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => Ok(false),
            // shortcut: a filesystem without hard links (FAT, exFAT) cannot hold a Work Pack;
            // add a create-new fallback if an organisation needs one.
            Err(_) => Err(FOLDER_UNAVAILABLE),
        });
        // The temporary name never parses as an object, so a leftover after a crash is ignored.
        let _ = fs::remove_file(&temp);
        if linked? || read_bounded(&path, limit(name))? == bytes { Ok(()) } else { Err(OBJECT_EXISTS) }
    }

    fn list(&self, workpack_id: WorkpackId) -> PortResult<Vec<ObjectName>> {
        check_root(&self.root)?;
        let pack = self.root.join(workpack_id.to_string());
        let mut names = Vec::new();
        for kind_dir in KIND_DIRS {
            let dir = pack.join(kind_dir);
            match check_dir(&pack, OBJECT_MISSING).and_then(|()| check_dir(&dir, OBJECT_MISSING)) {
                // Something other than a folder holds no objects. The next put there sets it aside.
                Err(e) if e == OBJECT_MISSING || e == NOT_PLAIN => continue,
                checked => checked?,
            }
            let entries = match fs::read_dir(&dir) {
                // Gone since the check, so it holds no objects, as a missing folder holds none.
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                entries => entries.map_err(|e| inside(&e))?,
            };
            for entry in entries {
                let entry = entry.map_err(|e| inside(&e))?;
                // `file_type` does not follow links, so a link with a valid name is skipped.
                let is_file = entry.file_type().is_ok_and(|t| t.is_file());
                let file = entry.file_name();
                let parsed = file.to_str().and_then(|file| ObjectName::parse(&format!("{kind_dir}/{file}")));
                if let Some(name) = parsed.filter(|_| is_file) {
                    names.push(name);
                }
            }
        }
        names.sort();
        Ok(names)
    }

    fn get(&self, workpack_id: WorkpackId, name: &ObjectName) -> PortResult<Vec<u8>> {
        let (_, path) = self.locate(workpack_id, name, false)?;
        read_bounded(&path, limit(name))
    }

    /// Renames the file to a name that never parses as an object, in the same folder, so whoever
    /// looks after the Work Pack can still see what was left there.
    fn set_aside(&self, workpack_id: WorkpackId, name: &ObjectName, seen: &[u8]) -> PortResult<()> {
        let (dir, path) = self.locate(workpack_id, name, false)?;
        match read_bounded(&path, limit(name)) {
            Err(e) if e == OBJECT_MISSING => return Ok(()),
            Ok(stored) if stored != seen => return Ok(()),
            read => read.map(|_| ())?,
        }
        // Named by the bytes, so the same bytes set aside twice, by this PC or another, leave one file.
        let target = dir.join(format!(".set-aside.{}", Sha256Digest.sha256(seen).as_str()));
        let moved = if target.exists() { fs::remove_file(&path) } else { fs::rename(&path, &target) };
        match moved {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            moved => moved.map_err(|_| FOLDER_UNAVAILABLE),
        }
    }
}

/// The largest file of each kind this build reads. Key grants are small JSON, bounded like envelopes.
fn check_dir(path: &Path, missing: PortError) -> PortResult<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_dir() => Ok(()),
        Ok(_) => Err(NOT_PLAIN),
        Err(e) if e.kind() == ErrorKind::NotFound => Err(missing),
        Err(e) => Err(inside(&e)),
    }
}

/// The shared folder itself. Whatever keeps this PC from it is an outage.
fn check_root(root: &Path) -> PortResult<()> {
    check_dir(root, FOLDER_UNAVAILABLE).map_err(|e| if e == NO_ACCESS { FOLDER_UNAVAILABLE } else { e })
}

/// A failure at a folder inside a Work Pack. A refusal by the operating system is [`NO_ACCESS`],
/// so one folder that a folder writer closed does not count as the whole shared folder out of reach.
fn inside(error: &io::Error) -> PortError {
    if error.kind() == ErrorKind::PermissionDenied { NO_ACCESS } else { FOLDER_UNAVAILABLE }
}

fn read_bounded(path: &Path, limit: usize) -> PortResult<Vec<u8>> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == ErrorKind::NotFound => return Err(OBJECT_MISSING),
        Err(_) => return Err(FOLDER_UNAVAILABLE),
    };
    if !meta.file_type().is_file() {
        return Err(NOT_PLAIN);
    }
    let limit_u64 = u64::try_from(limit).unwrap_or(u64::MAX);
    if meta.len() > limit_u64 {
        return Err(OBJECT_TOO_LARGE);
    }
    let file = File::open(path).map_err(|_| FOLDER_UNAVAILABLE)?;
    let mut bytes = Vec::new();
    // The file can grow between the size check and the read.
    file.take(limit_u64.saturating_add(1)).read_to_end(&mut bytes).map_err(|_| FOLDER_UNAVAILABLE)?;
    if bytes.len() > limit { Err(OBJECT_TOO_LARGE) } else { Ok(bytes) }
}

/// Renames what sits at `path` out of the listing, in the same folder, when `belongs` refuses its
/// kind: a file or a link where a folder belongs, or a folder or a link where an object's file
/// belongs. Only a plain file is an object and only a folder holds one, so nothing stored is moved,
/// and a rename moves a link, never what it points to. Fails with [`NOT_PLAIN`] when the operating
/// system refuses the rename. An entry that is gone by then was moved by another PC, and the name
/// is clear.
fn set_aside_unless(path: &Path, belongs: fn(&FileType) -> bool) -> PortResult<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if !belongs(&meta.file_type()) => match fs::rename(path, path.with_file_name(aside_name())) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(NOT_PLAIN),
            _ => Ok(()),
        },
        _ => Ok(()),
    }
}

/// An entry of the wrong kind has no bytes to be named by, so its name is new each time and never
/// takes the place of one set aside before.
fn aside_name() -> String {
    format!(".set-aside{}", temp_name())
}

fn write_new(path: &Path, bytes: &[u8]) -> PortResult<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path).map_err(|e| inside(&e))?;
    file.write_all(bytes).and_then(|()| file.sync_all()).map_err(|_| FOLDER_UNAVAILABLE)
}

/// A name no other writer on this PC uses at the same time, and that never parses as an object.
/// It carries the time to the nanosecond, so whoever reads one such name in the folder cannot
/// plant an entry at the next.
fn temp_name() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_nanos());
    format!(".kotev-{}-{}-{nanos}.tmp", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed))
}
