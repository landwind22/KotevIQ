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

#[cfg(not(unix))]
use std::fs::OpenOptions;
use std::fs::{self, File, FileType};
use std::io::{self, ErrorKind, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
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

/// How the name of a file starts while a put writes it.
const TEMP_PREFIX: &str = ".kotev-";
/// The subfolders of a Work Pack, one per kind of object.
const KIND_DIRS: [&str; 4] = ["directory", "events", KEYS_DIR, "objects"];
const KEYS_DIR: &str = "keys";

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

    /// Whether anything at all lies where the Work Pack keeps its sealed keys.
    pub fn has_key_files(&self, workpack_id: WorkpackId) -> bool {
        fs::read_dir(self.root.join(workpack_id.to_string()).join(KEYS_DIR))
            .is_ok_and(|mut files| files.next().is_some())
    }

    /// Deletes everything among the sealed keys that no listing shows: what was set aside, what a put left under a
    /// temporary name when it was cut short, and the copies that a sync client made under names of its own. A file that
    /// another program holds open keeps none of the others here.
    pub fn destroy_unlisted_keys(&self, workpack_id: WorkpackId) -> PortResult<()> {
        check_root(&self.root)?;
        let unlisted = |file: Option<&str>| !is_listed_key(file);
        match delete_files(&self.root.join(workpack_id.to_string()), KEYS_DIR, unlisted) {
            Err(e) if e == OBJECT_MISSING || e == NOT_PLAIN => Ok(()),
            outcome => outcome,
        }
    }

    /// The last name of `name`, which is the file inside its kind folder.
    fn file_name(name: &ObjectName) -> PortResult<&str> {
        name.as_str().split_once('/').map(|(_, file)| file).ok_or(NOT_PLAIN)
    }
}

impl Transport for FolderTransport {
    fn put(&self, workpack_id: WorkpackId, name: &ObjectName, bytes: &[u8]) -> PortResult<()> {
        if bytes.len() > limit(name) {
            return Err(OBJECT_TOO_LARGE);
        }
        let (dir, path) = self.locate(workpack_id, name, true)?;
        set_aside_unless(&path, FileType::is_file)?;
        let file = Self::file_name(name)?;
        let temp = temp_name();
        let turn = lock_replacing();
        let linked = write_new_in(&dir, &temp, bytes).and_then(|()| match link_in(&dir, &temp, file) {
            Ok(()) => Ok(true),
            Err(e) if e == OBJECT_EXISTS => Ok(false),
            Err(e) => Err(e),
        });
        // The temporary name never parses as an object, so a leftover after a crash is ignored.
        let _ = remove_in(&dir, &temp);
        drop(turn);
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
        let _turn = lock_replacing();
        match read_bounded(&path, limit(name)) {
            Err(e) if e == OBJECT_MISSING => return Ok(()),
            Ok(stored) if stored != seen => return Ok(()),
            read => read.map(|_| ())?,
        }
        // Named by the bytes, so the same bytes set aside twice, by this PC or another, leave one file.
        let target = dir.join(format!("{}{}", set_aside_prefix(name)?, Sha256Digest.sha256(seen).as_str()));
        let moved = if target.exists() { fs::remove_file(&path) } else { fs::rename(&path, &target) };
        match moved {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            moved => moved.map_err(|_| FOLDER_UNAVAILABLE),
        }
    }

    /// Deletes the file under its own name, since a crash would leave a renamed one for good. Every copy goes first, so a
    /// try that is cut short leaves the object listed and the next one ends it: whatever was set aside from this name, and
    /// whatever a put left in the folder under a temporary name when it stopped. Each may be the same key in other bytes,
    /// because each sealing gives new ones and a damaged grant can still open. What was set aside from another name stays:
    /// it may be the only copy of another key. If another PC is just writing there, its put fails and its next sync
    /// repeats it.
    fn destroy(&self, workpack_id: WorkpackId, name: &ObjectName, seen: &[u8]) -> PortResult<()> {
        let (_, path) = self.locate(workpack_id, name, false)?;
        let _turn = lock_replacing();
        let copies = set_aside_prefix(name)?;
        let (kind, _) = name.as_str().split_once('/').ok_or(NOT_PLAIN)?;
        let is_copy =
            |file: Option<&str>| file.is_some_and(|file| file.starts_with(&copies) || file.starts_with(TEMP_PREFIX));
        let pack = self.root.join(workpack_id.to_string());
        delete_files(&pack, kind, is_copy)?;
        match read_bounded(&path, limit(name)) {
            Err(e) if e == OBJECT_MISSING => Ok(()),
            Ok(stored) if stored != seen => Ok(()),
            read => read.and_then(|_| {
                let own = Self::file_name(name)?;
                delete_files(&pack, kind, |file| file == Some(own))
            }),
        }
    }
}

/// Held while an object is compared and taken out, and while a put writes its file and gives it a name. A folder has
/// no single step for the first, and two syncs of this PC can overlap: one would take out what the other had just put
/// there.
static REPLACING: Mutex<()> = Mutex::new(());

fn lock_replacing() -> MutexGuard<'static, ()> {
    REPLACING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How the names begin under which the bytes that were set aside from `name` lie.
fn set_aside_prefix(name: &ObjectName) -> PortResult<String> {
    Ok(format!(".set-aside.{}.", FolderTransport::file_name(name)?))
}

/// Whether a listing shows a file of this name among the sealed keys.
fn is_listed_key(file: Option<&str>) -> bool {
    file.is_some_and(|file| ObjectName::parse(&format!("{KEYS_DIR}/{file}")).is_some())
}

/// Deletes each file whose name `goes`, in the folder of one kind. It lists and deletes in one folder that stays open,
/// reached without following a link: a folder that somebody swaps for a link after a check would cost this PC the files
/// that the link points to. Nothing here makes a folder under such a name, and one that somebody planted must not stop a
/// change of kit, so it is passed over.
#[cfg(unix)]
fn delete_files(pack: &Path, kind: &str, goes: impl Fn(Option<&str>) -> bool) -> PortResult<()> {
    use rustix::fs::{Dir, FileType, Mode, openat};
    let refused = |error| map_open(error, NO_ACCESS);
    let folder = openat(open_dir_nofollow(pack)?, kind, FOLDER, Mode::empty()).map_err(refused)?;
    let mut outcome = Ok(());
    for entry in Dir::read_from(&folder).map_err(refused)? {
        let entry = entry.map_err(refused)?;
        if entry.file_type() != FileType::Directory && goes(entry.file_name().to_str().ok()) {
            outcome = outcome.and(unlink_in(&folder, entry.file_name()));
        }
    }
    outcome
}

/// The same on Windows, where a folder that is held open without `FILE_SHARE_DELETE` cannot be renamed or deleted, so
/// nothing takes its place before the last deletion.
#[cfg(not(unix))]
fn delete_files(pack: &Path, kind: &str, goes: impl Fn(Option<&str>) -> bool) -> PortResult<()> {
    let dir = pack.join(kind);
    let _held = (hold_dir(pack)?, hold_dir(&dir)?);
    let mut outcome = Ok(());
    for entry in fs::read_dir(&dir).map_err(|e| inside(&e))? {
        let entry = entry.map_err(|e| inside(&e))?;
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) && goes(entry.file_name().to_str()) {
            outcome = outcome.and(match fs::remove_file(entry.path()) {
                Err(e) if e.kind() != ErrorKind::NotFound => Err(inside(&e)),
                _ => Ok(()),
            });
        }
    }
    outcome
}

/// Opens a folder itself and never what a link or a junction in its place points to.
#[cfg(not(unix))]
fn hold_dir(dir: &Path) -> PortResult<File> {
    use std::os::windows::fs::OpenOptionsExt as _;
    const FILE_SHARE_READ_WRITE: u32 = 0x1 | 0x2;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    let held = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ_WRITE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(dir)
        .map_err(|e| if e.kind() == ErrorKind::NotFound { OBJECT_MISSING } else { inside(&e) })?;
    if held.metadata().map_err(|e| inside(&e))?.is_dir() { Ok(held) } else { Err(NOT_PLAIN) }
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
    let file = open_nofollow(path)?;
    let opened = file.metadata().map_err(|_| FOLDER_UNAVAILABLE)?;
    if !opened.file_type().is_file() {
        return Err(NOT_PLAIN);
    }
    let limit_u64 = u64::try_from(limit).unwrap_or(u64::MAX);
    if opened.len() > limit_u64 {
        return Err(OBJECT_TOO_LARGE);
    }
    let mut bytes = Vec::new();
    // The file can grow between the size check and the read.
    file.take(limit_u64.saturating_add(1)).read_to_end(&mut bytes).map_err(|_| FOLDER_UNAVAILABLE)?;
    if bytes.len() > limit { Err(OBJECT_TOO_LARGE) } else { Ok(bytes) }
}

/// Opens the last component without following a swapped parent or a swapped file (ADR-0054).
fn open_nofollow(path: &Path) -> PortResult<File> {
    #[cfg(unix)]
    {
        open_nofollow_unix(path)
    }
    #[cfg(not(unix))]
    {
        OpenOptions::new().read(true).open(path).map_err(|error| match error.kind() {
            ErrorKind::NotFound => OBJECT_MISSING,
            // Another program holds it open for itself, such as a virus scanner or the folder's own client.
            _ if fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file()) => FOLDER_UNAVAILABLE,
            _ => NOT_PLAIN,
        })
    }
}

#[cfg(unix)]
fn open_nofollow_unix(path: &Path) -> PortResult<File> {
    use rustix::fs::{Mode, OFlags, open, openat};
    let parent = path.parent().ok_or(NOT_PLAIN)?;
    let name = path.file_name().ok_or(NOT_PLAIN)?;
    let dir = open(parent, OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC, Mode::empty())
        .map_err(|error| map_open(error, NO_ACCESS))?;
    // Without NONBLOCK, a pipe under the name of an object would hold this up until somebody writes to it.
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
    let fd = openat(&dir, name, flags, Mode::empty()).map_err(|error| map_open(error, FOLDER_UNAVAILABLE))?;
    Ok(File::from(fd))
}

#[cfg(unix)]
fn map_open(error: rustix::io::Errno, refused: PortError) -> PortError {
    if error == rustix::io::Errno::NOENT {
        OBJECT_MISSING
    } else if error == rustix::io::Errno::LOOP || error == rustix::io::Errno::NOTDIR {
        NOT_PLAIN
    } else if error == rustix::io::Errno::ACCESS || error == rustix::io::Errno::PERM {
        refused
    } else {
        FOLDER_UNAVAILABLE
    }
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

/// Writes `bytes` under `name` in `dir`. On Unix the parent is opened with `O_NOFOLLOW`, so a
/// folder swapped for a link after the check does not receive the bytes (ADR-0054).
fn write_new_in(dir: &Path, name: &str, bytes: &[u8]) -> PortResult<()> {
    #[cfg(unix)]
    {
        write_new_in_unix(dir, name, bytes)
    }
    #[cfg(not(unix))]
    {
        let path = dir.join(name);
        let mut file = OpenOptions::new().write(true).create_new(true).open(&path).map_err(|e| inside(&e))?;
        file.write_all(bytes).and_then(|()| file.sync_all()).map_err(|_| FOLDER_UNAVAILABLE)
    }
}

/// Opens a folder, and fails on a link in its place.
#[cfg(unix)]
const FOLDER: rustix::fs::OFlags = {
    use rustix::fs::OFlags;
    OFlags::RDONLY.union(OFlags::DIRECTORY).union(OFlags::NOFOLLOW).union(OFlags::CLOEXEC)
};

#[cfg(unix)]
fn open_dir_nofollow(dir: &Path) -> PortResult<File> {
    use rustix::fs::{Mode, open};
    open(dir, FOLDER, Mode::empty()).map(File::from).map_err(|error| map_open(error, NO_ACCESS))
}

#[cfg(unix)]
fn write_new_in_unix(dir: &Path, name: &str, bytes: &[u8]) -> PortResult<()> {
    use rustix::fs::{Mode, OFlags, openat};
    let folder = open_dir_nofollow(dir)?;
    let fd = openat(
        &folder,
        name,
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::RUSR | Mode::WUSR,
    )
    .map_err(|error| map_open(error, NO_ACCESS))?;
    let mut file = File::from(fd);
    file.write_all(bytes).and_then(|()| file.sync_all()).map_err(|_| FOLDER_UNAVAILABLE)
}

fn link_in(dir: &Path, from: &str, to: &str) -> PortResult<()> {
    #[cfg(unix)]
    {
        use rustix::fs::{AtFlags, linkat};
        let folder = open_dir_nofollow(dir)?;
        match linkat(&folder, from, &folder, to, AtFlags::empty()) {
            Ok(()) => Ok(()),
            Err(rustix::io::Errno::EXIST) => Err(OBJECT_EXISTS),
            // shortcut: a filesystem without hard links (FAT, exFAT) cannot hold a Work Pack;
            // add a create-new fallback if an organisation needs one.
            Err(_) => Err(FOLDER_UNAVAILABLE),
        }
    }
    #[cfg(not(unix))]
    {
        match fs::hard_link(dir.join(from), dir.join(to)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => Err(OBJECT_EXISTS),
            Err(_) => Err(FOLDER_UNAVAILABLE),
        }
    }
}

fn remove_in(dir: &Path, name: &str) -> PortResult<()> {
    #[cfg(unix)]
    {
        unlink_in(open_dir_nofollow(dir)?, name)
    }
    #[cfg(not(unix))]
    {
        match fs::remove_file(dir.join(name)) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(inside(&e)),
            _ => Ok(()),
        }
    }
}

/// Deletes a file or a link in an open folder. A folder of that name stays.
#[cfg(unix)]
fn unlink_in(folder: impl std::os::fd::AsFd, name: impl rustix::path::Arg) -> PortResult<()> {
    use rustix::io::Errno;
    match rustix::fs::unlinkat(folder, name, rustix::fs::AtFlags::empty()) {
        Ok(()) | Err(Errno::NOENT | Errno::ISDIR) => Ok(()),
        Err(error) => Err(map_open(error, NO_ACCESS)),
    }
}

/// A name no other writer on this PC uses at the same time, and that never parses as an object.
/// It carries the time to the nanosecond, so whoever reads one such name in the folder cannot
/// plant an entry at the next.
fn temp_name() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_nanos());
    format!("{TEMP_PREFIX}{}-{}-{nanos}.tmp", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed))
}

#[cfg(test)]
mod turn_tests {
    use std::thread;
    use std::time::Duration;

    use kotev_app::ports::{ObjectName, PortResult, Transport as _};
    use kotev_domain::ids::WorkpackId;

    use super::{FolderTransport, lock_replacing};

    type Act<'a> = &'a (dyn Fn() -> PortResult<()> + Sync);

    /// Two syncs of one PC overlap, and one has read the grant for the old kit and is about to delete it. The other must
    /// neither take that grant out nor put the new one there in between, or the first would delete the new one.
    #[test]
    fn adr_0085_nothing_is_put_or_taken_out_between_the_look_at_an_object_and_its_deletion() {
        let dir = tempfile::tempdir().unwrap();
        let folder = FolderTransport::new(dir.path().to_path_buf()).unwrap();
        let (pack, name) = (WorkpackId::from_bytes([7; 32]), ObjectName::recovery_grant(1));
        let other = ObjectName::recovery_grant(2);
        folder.put(pack, &name, b"to the old kit").unwrap();
        let put = || folder.put(pack, &other, b"to the new kit");
        let set_aside = || folder.set_aside(pack, &name, b"to the old kit");
        let destroy = || folder.destroy(pack, &other, b"to the new kit");
        let waits: [(&str, Act<'_>, Vec<ObjectName>); 3] = [
            ("put", &put, vec![name.clone(), other.clone()]),
            ("set aside", &set_aside, vec![other.clone()]),
            ("destroy", &destroy, vec![]),
        ];
        for (what, act, after) in waits {
            let before = folder.list(pack).unwrap();
            let looking = lock_replacing();
            thread::scope(|scope| {
                let acting = scope.spawn(act);
                thread::sleep(Duration::from_millis(200));
                let (early, during) = (acting.is_finished(), folder.list(pack).unwrap());
                drop(looking);
                assert_eq!(acting.join().unwrap(), Ok(()), "{what}");
                assert_eq!((early, during), (false, before), "{what} did not wait");
            });
            assert_eq!(folder.list(pack).unwrap(), after, "{what} went on afterwards");
        }
    }
}

#[cfg(all(test, unix))]
mod write_tests {
    use super::write_new_in;

    #[test]
    fn a_parent_folder_swapped_for_a_symlink_does_not_receive_the_put_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside");
        std::fs::create_dir(&outside).unwrap();
        let linked = dir.path().join("events");
        std::os::unix::fs::symlink(&outside, &linked).unwrap();
        assert!(write_new_in(&linked, "planted", b"outside-bytes").is_err());
        assert!(!outside.join("planted").exists());
    }
}
