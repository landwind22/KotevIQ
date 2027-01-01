//! Small local files, written whole or not at all. Tender content is never kept in a plain
//! file: section versions and release artifacts live in the encrypted store (ADR-0024).

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[cfg(unix)]
fn open_private_dir(path: &Path) -> io::Result<fs::File> {
    use rustix::fs::{Mode, OFlags, fchmod, open};
    let folder = open(path, OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC, Mode::empty())
        .map(fs::File::from)
        .map_err(io::Error::from)?;
    fchmod(&folder, Mode::RUSR | Mode::WUSR | Mode::XUSR).map_err(io::Error::from)?;
    Ok(folder)
}

pub(crate) fn create_private_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        fs::DirBuilder::new().recursive(true).mode(0o700).create(path)?;
        drop(open_private_dir(path)?);
    }
    #[cfg(not(unix))]
    {
        fs::create_dir_all(path)?;
    }
    Ok(())
}

pub(crate) struct StagedTempFile {
    path: PathBuf,
}

impl StagedTempFile {
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for StagedTempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
        if let Some(parent) = self.path.parent() {
            let _ = fs::remove_dir(parent);
        }
    }
}

/// Writes `bytes` into an exclusive temp file; on Unix enforces a `0o700` dir, `0o600` file, and `O_NOFOLLOW`.
pub(crate) fn stage_private_file(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<StagedTempFile> {
    if let Some(parent) = dir.parent().filter(|p| !p.as_os_str().is_empty()) {
        create_private_dir(parent)?;
    }
    let path = dir.join(name);
    #[cfg(unix)]
    {
        use rustix::fs::{Mode, OFlags, openat, unlinkat};
        use std::fs::File;
        use std::os::unix::fs::DirBuilderExt as _;
        let folder = match (|| {
            fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
            open_private_dir(dir)
        })() {
            Ok(folder) => folder,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
                open_private_dir(dir)?
            }
            Err(err) => return Err(err),
        };
        let fd = openat(
            &folder,
            name,
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::RUSR | Mode::WUSR,
        )
        .map_err(io::Error::from)?;
        let mut file = File::from(fd);
        let write_res = (|| {
            file.write_all(bytes)?;
            file.flush()
        })();
        drop(file);
        if let Err(err) = write_res {
            let _ = unlinkat(&folder, name, rustix::fs::AtFlags::empty());
            return Err(err);
        }
    }
    #[cfg(not(unix))]
    {
        create_private_dir(dir)?;
        let mut file = match fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => file,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                create_private_dir(dir)?;
                fs::OpenOptions::new().write(true).create_new(true).open(&path)?
            }
            Err(err) => return Err(err),
        };
        let write_res = (|| {
            file.write_all(bytes)?;
            file.flush()
        })();
        drop(file);
        if let Err(err) = write_res {
            let _ = fs::remove_file(&path);
            return Err(err);
        }
    }
    Ok(StagedTempFile { path })
}

pub(crate) fn purge_private_dir(dir: &Path) {
    let _ = fs::remove_dir_all(dir);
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
