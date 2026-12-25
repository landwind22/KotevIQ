//! Small local files, written whole or not at all. Tender content is never kept in a plain
//! file: section versions and release artifacts live in the encrypted store (ADR-0024).

use std::fs;
use std::io::{self, Write as _};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

pub(crate) fn create_private_dir(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

pub(crate) fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let parent = path.parent().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no parent"))?;
    let name = path.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no name"))?;
    let temp_name = format!("{}.tmp.{pid}.{seq}", name.to_string_lossy());
    #[cfg(unix)]
    {
        write_atomically_unix(parent, name, &temp_name, bytes)
    }
    #[cfg(not(unix))]
    {
        let temp = parent.join(&temp_name);
        let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
        let write_res = (|| {
            file.write_all(bytes)?;
            file.sync_all()
        })();
        drop(file);
        if let Err(err) = write_res {
            let _ = fs::remove_file(&temp);
            return Err(err);
        }
        if let Err(err) = fs::rename(&temp, path) {
            let _ = fs::remove_file(&temp);
            return Err(err);
        }
        Ok(())
    }
}

#[cfg(unix)]
fn write_atomically_unix(parent: &Path, name: &std::ffi::OsStr, temp_name: &str, bytes: &[u8]) -> io::Result<()> {
    use rustix::fs::{Mode, OFlags, open, openat, renameat, unlinkat};
    use std::fs::File;
    let folder = open(parent, OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC, Mode::empty())
        .map(File::from)
        .map_err(io::Error::from)?;
    let fd = openat(
        &folder,
        temp_name,
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::RUSR | Mode::WUSR,
    )
    .map_err(io::Error::from)?;
    let mut file = File::from(fd);
    let write_res = (|| {
        file.write_all(bytes)?;
        file.sync_all()
    })();
    drop(file);
    if let Err(err) = write_res {
        let _ = unlinkat(&folder, temp_name, rustix::fs::AtFlags::empty());
        return Err(err);
    }
    if let Err(err) = renameat(&folder, temp_name, &folder, name) {
        let _ = unlinkat(&folder, temp_name, rustix::fs::AtFlags::empty());
        return Err(io::Error::from(err));
    }
    folder.sync_all()
}
