//! This PC's copies of section versions, kept in the app-data folder only: the sealed bytes as
//! they travel through the Work Pack, and the draft they decrypt to.

use std::fs::{self, File};
use std::io::{self, ErrorKind, Write as _};
use std::path::{Path, PathBuf};

use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use kotev_crypto::object::MAX_OBJECT_BYTES;
use kotev_domain::ids::VersionId;
use kotev_sync::SectionFiles;

/// The section files folder cannot be read or written.
pub const SECTION_FILES_UNAVAILABLE: PortError =
    PortError::new(PortErrorKind::Unavailable, "section files folder unavailable");
/// A stored copy is larger than any section version.
pub const SECTION_FILE_TOO_LARGE: PortError = PortError::new(PortErrorKind::Corrupt, "section file too large");

/// Section versions on disk, one sealed file and one draft per version, named by version ID.
#[derive(Debug, Clone)]
pub struct DiskSectionFiles {
    dir: PathBuf,
}

impl DiskSectionFiles {
    /// Uses, and creates if needed, the `sections` folder inside `data_dir`.
    pub fn new(data_dir: &Path) -> PortResult<Self> {
        let dir = data_dir.join("sections");
        fs::create_dir_all(&dir).map_err(|_| SECTION_FILES_UNAVAILABLE)?;
        Ok(Self { dir })
    }

    fn sealed_path(&self, version_id: VersionId) -> PathBuf {
        self.dir.join(format!("{version_id}.sealed"))
    }

    fn draft_path(&self, version_id: VersionId) -> PathBuf {
        self.dir.join(format!("{version_id}.draft"))
    }

    /// The decrypted draft of a version this PC holds.
    pub fn draft(&self, version_id: VersionId) -> PortResult<Option<Vec<u8>>> {
        read_bounded(&self.draft_path(version_id))
    }

    /// Deletes both copies of a version. Deleting a version that is not here succeeds.
    pub fn forget(&self, version_id: VersionId) -> PortResult<()> {
        for path in [self.draft_path(version_id), self.sealed_path(version_id)] {
            match fs::remove_file(path) {
                Err(e) if e.kind() != ErrorKind::NotFound => return Err(SECTION_FILES_UNAVAILABLE),
                _ => {}
            }
        }
        Ok(())
    }
}

impl SectionFiles for DiskSectionFiles {
    fn sealed(&self, version_id: VersionId) -> PortResult<Option<Vec<u8>>> {
        read_bounded(&self.sealed_path(version_id))
    }

    /// The draft is written last, so a version counts as held only once both copies are complete.
    fn holds(&self, version_id: VersionId) -> PortResult<bool> {
        match fs::metadata(self.draft_path(version_id)) {
            Ok(meta) => Ok(meta.is_file()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
            Err(_) => Err(SECTION_FILES_UNAVAILABLE),
        }
    }

    fn keep(&self, version_id: VersionId, sealed: &[u8], draft: &[u8]) -> PortResult<()> {
        write_atomically(&self.sealed_path(version_id), sealed).map_err(|_| SECTION_FILES_UNAVAILABLE)?;
        write_atomically(&self.draft_path(version_id), draft).map_err(|_| SECTION_FILES_UNAVAILABLE)
    }
}

fn read_bounded(path: &Path) -> PortResult<Option<Vec<u8>>> {
    match fs::metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(_) => Err(SECTION_FILES_UNAVAILABLE),
        Ok(meta) if !meta.is_file() => Err(SECTION_FILES_UNAVAILABLE),
        Ok(meta) if meta.len() > MAX_OBJECT_BYTES as u64 => Err(SECTION_FILE_TOO_LARGE),
        Ok(_) => fs::read(path).map(Some).map_err(|_| SECTION_FILES_UNAVAILABLE),
    }
}

/// Writes the whole file under a temporary name, then renames it into place, so a crash
/// leaves either the old file or the new one and never half of either.
pub(crate) fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    let mut file = File::create(&temp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temp, path)
}
