//! Where this PC keeps its organisation's Work Packs: a shared folder, or the hosted Work Pack API.
//!
//! The place can change while the app runs, because a new PC starts on a private folder of its own
//! and only later learns where its team keeps the Work Packs. Every use looks the place up again,
//! so a change needs no restart. No Work Pack is copied when it changes: a sync writes back what a
//! place has lost, so the next one fills the new place with every Work Pack this PC takes part in.
//! The loose files beside them (the key ring, alert addresses, the standby PC) have no such repair,
//! so the signed ones the new folder lacks are copied, and nothing else that lies there.

use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};

use kotev_app::ports::{ObjectName, PortResult, Transport};
use kotev_domain::ids::{DeviceId, WorkpackId};
use kotev_sync::FolderTransport;
use serde::Serialize;

use crate::app::App;
use crate::ceremonies::{KEY_RING_FILE, REVOKED_KEYS_FILE};
use crate::decision_trail::decision_trail_file_of;
use crate::error::{CommandError, ErrorCode};
use crate::offers::offers_file_of;
use crate::organisation_names::ORGANISATION_NAMES_FILE;
use crate::reminders::{ALERT_ADDRESS_PREFIX, REMINDER_ATTEMPTS_PREFIX, STANDBY_DELIVERY_FILE, STANDBY_PC_FILE};
use crate::team_files::{HANDOVER_PREFIX, STATUS_SWITCH_FILE};

/// What the window shows about the place. It carries the folder's own name, never its path (C-19).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WorkPackPlaceView {
    /// `private_folder`, `shared_folder` or `hosted_api`.
    pub kind: &'static str,
    /// The name of the shared folder. `None` for the other two.
    pub folder_name: Option<String>,
    /// Whether the folder can be opened now. A hosted place answers for its last sync.
    pub reachable: bool,
}

/// The Work Pack folder, looked up again on every call: a share that is not mounted when the
/// app starts must not stop it, and one that comes back is used again.
#[derive(Debug)]
struct SharedFolder(PathBuf);

impl SharedFolder {
    fn folder(&self) -> PortResult<FolderTransport> {
        FolderTransport::new(self.0.clone())
    }
}

impl Transport for SharedFolder {
    fn put(&self, workpack_id: WorkpackId, name: &ObjectName, bytes: &[u8]) -> PortResult<()> {
        self.folder()?.put(workpack_id, name, bytes)
    }

    fn list(&self, workpack_id: WorkpackId) -> PortResult<Vec<ObjectName>> {
        self.folder()?.list(workpack_id)
    }

    fn get(&self, workpack_id: WorkpackId, name: &ObjectName) -> PortResult<Vec<u8>> {
        self.folder()?.get(workpack_id, name)
    }

    fn set_aside(&self, workpack_id: WorkpackId, name: &ObjectName, seen: &[u8]) -> PortResult<()> {
        self.folder()?.set_aside(workpack_id, name, seen)
    }

    fn destroy(&self, workpack_id: WorkpackId, name: &ObjectName, seen: &[u8]) -> PortResult<()> {
        self.folder()?.destroy(workpack_id, name, seen)
    }
}

#[derive(Clone)]
struct Held {
    dir: PathBuf,
    hosted: bool,
    transport: Arc<dyn Transport>,
}

/// The place in use, behind the one [`Transport`] the sync adapter holds.
pub(crate) struct WorkPackPlace(RwLock<Held>);

impl WorkPackPlace {
    /// `dir` is kept for a hosted place too: the signed key ring and the revoked keys are files there.
    pub(crate) fn new(dir: PathBuf, hosted: Option<Arc<dyn Transport>>) -> Self {
        Self(RwLock::new(match hosted {
            Some(transport) => Held { dir, hosted: true, transport },
            None => Held { transport: Arc::new(SharedFolder(dir.clone())), dir, hosted: false },
        }))
    }

    fn held(&self) -> Held {
        self.0.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub(crate) fn dir(&self) -> PathBuf {
        self.held().dir
    }

    pub(crate) fn is_hosted(&self) -> bool {
        self.held().hosted
    }

    /// Whether the folder still has something where the Work Pack keeps its sealed keys. A hosted place answers no,
    /// because the service keeps nothing that it does not list.
    pub(crate) fn has_key_files(&self, workpack_id: WorkpackId) -> bool {
        let held = self.held();
        !held.hosted && FolderTransport::new(held.dir).is_ok_and(|folder| folder.has_key_files(workpack_id))
    }

    /// [`FolderTransport::destroy_unlisted_keys`], where the place is a folder.
    pub(crate) fn destroy_unlisted_keys(&self, workpack_id: WorkpackId) -> PortResult<()> {
        let held = self.held();
        if held.hosted { Ok(()) } else { FolderTransport::new(held.dir)?.destroy_unlisted_keys(workpack_id) }
    }

    fn use_folder(&self, dir: &Path) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) =
            Held { dir: dir.to_path_buf(), hosted: false, transport: Arc::new(SharedFolder(dir.to_path_buf())) };
    }
}

impl Transport for WorkPackPlace {
    fn put(&self, workpack_id: WorkpackId, name: &ObjectName, bytes: &[u8]) -> PortResult<()> {
        self.held().transport.put(workpack_id, name, bytes)
    }

    fn list(&self, workpack_id: WorkpackId) -> PortResult<Vec<ObjectName>> {
        self.held().transport.list(workpack_id)
    }

    fn get(&self, workpack_id: WorkpackId, name: &ObjectName) -> PortResult<Vec<u8>> {
        self.held().transport.get(workpack_id, name)
    }

    fn set_aside(&self, workpack_id: WorkpackId, name: &ObjectName, seen: &[u8]) -> PortResult<()> {
        self.held().transport.set_aside(workpack_id, name, seen)
    }

    fn destroy(&self, workpack_id: WorkpackId, name: &ObjectName, seen: &[u8]) -> PortResult<()> {
        self.held().transport.destroy(workpack_id, name, seen)
    }
}

impl App {
    pub fn work_pack_place_view(&self) -> WorkPackPlaceView {
        let reachable = self.workpack_folder_reachable();
        if self.place.is_hosted() {
            return WorkPackPlaceView { kind: "hosted_api", folder_name: None, reachable };
        }
        let dir = self.place.dir();
        if dir.starts_with(self.data_dir()) {
            return WorkPackPlaceView { kind: "private_folder", folder_name: None, reachable };
        }
        let folder_name = dir.file_name().map(|name| name.to_string_lossy().into_owned());
        WorkPackPlaceView { kind: "shared_folder", folder_name, reachable }
    }

    /// Points this PC at the folder its team shares, from now on and after a restart. Refused for a
    /// folder this PC cannot write to, for one inside its own data folder, which no other PC sees,
    /// and on a PC that uses the hosted API, whose address an administrator set.
    pub fn use_work_pack_folder(&self, dir: &Path) -> Result<WorkPackPlaceView, CommandError> {
        if self.place.is_hosted() {
            return Err(CommandError::new(ErrorCode::NotAllowed));
        }
        if !dir.is_absolute() || dir.starts_with(self.data_dir()) {
            return Err(CommandError::new(ErrorCode::Invalid));
        }
        can_write_to(dir).map_err(|()| CommandError::new(ErrorCode::Denied))?;
        copy_missing_signed_files(&self.place.dir(), dir).map_err(|_| CommandError::new(ErrorCode::Unavailable))?;
        crate::app::save_work_pack_folder(self.data_dir(), dir)?;
        self.place.use_folder(dir);
        self.forget_what_the_last_folder_held()?;
        Ok(self.work_pack_place_view())
    }
}

/// Whether this PC can create and remove a file in `dir`. A share that opens read-only would
/// otherwise be found out only when the first sync fails.
fn can_write_to(dir: &Path) -> Result<(), ()> {
    let probe = dir.join(format!(".koteviq-write-check-{}", std::process::id()));
    std::fs::OpenOptions::new().write(true).create_new(true).open(&probe).map_err(|_| ())?;
    std::fs::remove_file(&probe).map_err(|_| ())
}

/// Whether KotevIQ wrote a file of this name signed, so every reader checks it and a copy is as good
/// as the original. A folder can hold anything else, and none of it is this app's to publish.
fn is_signed_file(name: &str) -> bool {
    let is_of = |prefix: &str| {
        let id = name.strip_prefix(prefix).and_then(|rest| rest.strip_suffix(".json"));
        id.is_some_and(|id| id.parse::<DeviceId>().is_ok_and(|parsed| parsed.to_string() == id))
    };
    [
        KEY_RING_FILE,
        REVOKED_KEYS_FILE,
        STANDBY_PC_FILE,
        STANDBY_DELIVERY_FILE,
        STATUS_SWITCH_FILE,
        ORGANISATION_NAMES_FILE,
    ]
    .contains(&name)
        || is_of(HANDOVER_PREFIX)
        || is_of(ALERT_ADDRESS_PREFIX)
        || is_of(REMINDER_ATTEMPTS_PREFIX)
        || offers_file_of(name).is_some()
        || decision_trail_file_of(name).is_some()
}

/// Copies the signed files directly in `from` that `to` lacks. One already in `to` is the team's and
/// stays.
fn copy_missing_signed_files(from: &Path, to: &Path) -> std::io::Result<()> {
    let entries = match std::fs::read_dir(from) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let entry = entry?;
        let target = to.join(entry.file_name());
        let signed = entry.file_type()?.is_file() && entry.file_name().to_str().is_some_and(is_signed_file);
        if signed && !target.exists() {
            crate::files::write_atomically(&target, &std::fs::read(entry.path())?)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::is_signed_file;
    use crate::decision_trail::decision_trail_file_name;

    #[test]
    fn decision_trail_files_are_copied_when_switching_folders() {
        let device = "01a0c450-6c02-7002-8000-000000000002".parse().unwrap();
        let tender = "0a".repeat(32).parse().unwrap();
        let name = decision_trail_file_name(device, tender);
        assert!(is_signed_file(&name));
        assert!(!is_signed_file(&name.to_uppercase()));
        assert!(!is_signed_file(&format!("{name}.tmp")));
        assert!(!is_signed_file("decision-trail-not-a-device-or-tender.json"));
    }
}
