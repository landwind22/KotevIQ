//! Which devices belong to which Work Pack. This is all the server knows about a client.
//!
//! The registry is a JSON file hot-reloaded on change via [`RegistrySource`]. It holds device IDs
//! and public keys, never a name or an e-mail address:
//!
//! ```json
//! {
//!   "devices": [
//!     { "device_id": "<uuid>", "ed25519_public": "<base64>", "x25519_public": "<base64>" }
//!   ],
//!   "workpacks": [
//!     { "workpack_id": "<64 hex digits>", "authority_device_id": "<uuid>", "team_device_ids": ["<uuid>"],
//!       "former_device_ids": ["<uuid>"] }
//!   ]
//! }
//! ```
//!
//! `former_device_ids` may be left out. It names the PCs that left the team. They may send nothing,
//! and after a restore the others may put back the events that those PCs wrote.
//!
//! A device entry is the `DevicePublic` each PC registers. The server checks request and
//! envelope signatures with its Ed25519 key and never uses the X25519 key.
// shortcut: add registry management over the API (with key rotation and an audit log of each
// change) when organisations enrol themselves.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{Duration, SystemTime};

use kotev_crypto::{DeviceDirectory, DevicePublic, PortResult, digest};
use kotev_domain::ids::{DeviceId, WorkpackId};
use serde::Deserialize;

/// What a device may do in one Work Pack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Reads and writes objects.
    Team,
    /// Reads and writes objects, and may delete the Work Pack (FR-88).
    Authority,
}

/// The registry file was refused. Nothing was loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RegistryError {
    #[error("registry is not valid JSON of the expected shape")]
    Malformed,
    #[error("registry lists a device twice")]
    DuplicateDevice,
    #[error("registry lists a work pack twice")]
    DuplicateWorkpack,
    #[error("registry names a device it does not list")]
    UnknownDevice,
    #[error("registry names a device as a member and as a former member of one work pack")]
    MemberAndFormer,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RegistryFile {
    devices: Vec<DevicePublic>,
    workpacks: Vec<WorkpackFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkpackFile {
    workpack_id: WorkpackId,
    authority_device_id: DeviceId,
    team_device_ids: Vec<DeviceId>,
    #[serde(default)]
    former_device_ids: Vec<DeviceId>,
}

#[derive(Debug)]
struct Members {
    authority: DeviceId,
    team: HashSet<DeviceId>,
    former: HashSet<DeviceId>,
}

/// The registered devices and their Work Packs.
#[derive(Debug)]
pub struct Registry {
    devices: HashMap<DeviceId, DevicePublic>,
    workpacks: HashMap<WorkpackId, Members>,
}

impl Registry {
    /// Parses a registry file. Any doubt refuses the whole file.
    pub fn from_json(bytes: &[u8]) -> Result<Self, RegistryError> {
        let file: RegistryFile = serde_json::from_slice(bytes).map_err(|_| RegistryError::Malformed)?;
        let mut devices = HashMap::new();
        for device in file.devices {
            if devices.insert(device.device_id, device).is_some() {
                return Err(RegistryError::DuplicateDevice);
            }
        }
        let mut workpacks = HashMap::new();
        for workpack in file.workpacks {
            let members = || std::iter::once(&workpack.authority_device_id).chain(&workpack.team_device_ids);
            if !members().chain(&workpack.former_device_ids).all(|device_id| devices.contains_key(device_id)) {
                return Err(RegistryError::UnknownDevice);
            }
            if members().any(|device_id| workpack.former_device_ids.contains(device_id)) {
                return Err(RegistryError::MemberAndFormer);
            }
            let members = Members {
                authority: workpack.authority_device_id,
                team: workpack.team_device_ids.into_iter().collect(),
                former: workpack.former_device_ids.into_iter().collect(),
            };
            if workpacks.insert(workpack.workpack_id, members).is_some() {
                return Err(RegistryError::DuplicateWorkpack);
            }
        }
        Ok(Self { devices, workpacks })
    }

    /// The public keys of a registered device.
    pub fn device(&self, device_id: DeviceId) -> Option<&DevicePublic> {
        self.devices.get(&device_id)
    }

    /// The public keys of the Work Pack's Authority device, or `None` for an unknown Work Pack.
    pub fn authority(&self, workpack_id: WorkpackId) -> Option<&DevicePublic> {
        self.workpacks.get(&workpack_id).and_then(|members| self.devices.get(&members.authority))
    }

    /// The device's role in the Work Pack, or `None` when it is not a member. The answer is
    /// the same whether the Work Pack is unknown or the device is simply not in it.
    pub fn role(&self, workpack_id: WorkpackId, device_id: DeviceId) -> Option<Role> {
        let members = self.workpacks.get(&workpack_id)?;
        if members.authority == device_id {
            Some(Role::Authority)
        } else {
            members.team.contains(&device_id).then_some(Role::Team)
        }
    }

    /// Whether `device_id` is an active team member on any Work Pack owned by `authority`.
    pub fn is_team_member_of_authority(&self, authority: DeviceId, device_id: DeviceId) -> bool {
        device_id != authority
            && self
                .workpacks
                .values()
                .any(|members| members.authority == authority && members.team.contains(&device_id))
    }
}

/// The registered devices of one Work Pack, for checking who signed an object stored in it.
#[derive(Debug, Clone, Copy)]
pub struct WorkpackDevices<'a> {
    registry: &'a Registry,
    workpack_id: WorkpackId,
    with_former: bool,
}

impl Registry {
    /// The devices of one Work Pack. A device registered only for another Work Pack is not among them.
    pub fn members(&self, workpack_id: WorkpackId) -> WorkpackDevices<'_> {
        WorkpackDevices { registry: self, workpack_id, with_former: false }
    }

    /// The devices whose events the Work Pack takes: its members, and those that left it.
    pub fn authors(&self, workpack_id: WorkpackId) -> WorkpackDevices<'_> {
        WorkpackDevices { with_former: true, ..self.members(workpack_id) }
    }

    fn was_member(&self, workpack_id: WorkpackId, device_id: DeviceId) -> bool {
        self.workpacks.get(&workpack_id).is_some_and(|members| members.former.contains(&device_id))
    }
}

impl DeviceDirectory for WorkpackDevices<'_> {
    fn device(&self, device_id: DeviceId) -> PortResult<Option<DevicePublic>> {
        let listed = self.registry.role(self.workpack_id, device_id).is_some()
            || (self.with_former && self.registry.was_member(self.workpack_id, device_id));
        Ok(self.registry.device(device_id).filter(|_| listed).copied())
    }
}

/// Source of the active [`Registry`]: either an immutable in-memory snapshot (for tests) or a
/// JSON file on disk that reloads automatically whenever its metadata or content digest changes.
#[derive(Debug, Clone)]
pub struct RegistrySource {
    inner: Arc<RegistryBacking>,
}

#[derive(Debug)]
enum RegistryBacking {
    Static(Arc<Registry>),
    File { path: PathBuf, cached: RwLock<CachedFile>, reload_gate: Mutex<()>, reload_errors: AtomicU64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    modified: Option<SystemTime>,
    len: u64,
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
    #[cfg(unix)]
    ctime: i64,
    #[cfg(unix)]
    ctime_nsec: i64,
}

impl FileStamp {
    fn of(meta: &fs::Metadata) -> Self {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            Self {
                modified: meta.modified().ok(),
                len: meta.len(),
                dev: meta.dev(),
                ino: meta.ino(),
                ctime: meta.ctime(),
                ctime_nsec: meta.ctime_nsec(),
            }
        }
        #[cfg(not(unix))]
        {
            Self { modified: meta.modified().ok(), len: meta.len() }
        }
    }
}

#[derive(Debug)]
struct CachedFile {
    stamp: FileStamp,
    content_sha256: [u8; 32],
    last_loaded_at: SystemTime,
    registry: Arc<Registry>,
}

impl RegistrySource {
    /// Wraps a fixed in-memory registry.
    pub fn from_static(registry: Registry) -> Self {
        Self { inner: Arc::new(RegistryBacking::Static(Arc::new(registry))) }
    }

    /// Loads `path` immediately and reloads it whenever the file changes on disk.
    pub fn from_file(path: PathBuf) -> Result<Self, std::io::Error> {
        let loaded = load_from_path(&path)?;
        Ok(Self {
            inner: Arc::new(RegistryBacking::File {
                path,
                cached: RwLock::new(loaded),
                reload_gate: Mutex::new(()),
                reload_errors: AtomicU64::new(0),
            }),
        })
    }

    /// Count of failed hot-reload attempts since startup (exposed on `/metrics`).
    pub fn reload_errors(&self) -> u64 {
        match self.inner.as_ref() {
            RegistryBacking::Static(_) => 0,
            RegistryBacking::File { reload_errors, .. } => reload_errors.load(Ordering::Relaxed),
        }
    }

    /// Unix epoch seconds of the most recent successful registry load (0 for static registries).
    pub fn last_reload_timestamp_seconds(&self) -> u64 {
        match self.inner.as_ref() {
            RegistryBacking::Static(_) => 0,
            RegistryBacking::File { cached, .. } => cached
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .last_loaded_at
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
        }
    }

    /// Returns the current registry snapshot, refreshing synchronously when backed by a file.
    pub fn current(&self) -> Arc<Registry> {
        refresh_backing(self.inner.as_ref())
    }

    /// Async-safe accessor for Tokio request handlers: serves static registries with zero overhead
    /// and offloads file stat/read checks to Tokio's blocking thread pool so worker threads never
    /// stall on filesystem I/O.
    pub async fn current_async(&self) -> Arc<Registry> {
        match self.inner.as_ref() {
            RegistryBacking::Static(reg) => Arc::clone(reg),
            RegistryBacking::File { .. } => {
                let backing = Arc::clone(&self.inner);
                tokio::task::spawn_blocking(move || refresh_backing(backing.as_ref())).await.unwrap_or_else(|_| {
                    match self.inner.as_ref() {
                        RegistryBacking::Static(reg) => Arc::clone(reg),
                        RegistryBacking::File { cached, .. } => {
                            Arc::clone(&cached.read().unwrap_or_else(PoisonError::into_inner).registry)
                        }
                    }
                })
            }
        }
    }
}

const COARSE_MTIME_WINDOW: Duration = Duration::from_secs(2);

fn refresh_backing(backing: &RegistryBacking) -> Arc<Registry> {
    match backing {
        RegistryBacking::Static(reg) => Arc::clone(reg),
        RegistryBacking::File { path, cached, reload_gate, reload_errors } => {
            let (old_stamp, old_hash, within_mtime_window, snapshot) = {
                let guard = cached.read().unwrap_or_else(PoisonError::into_inner);
                let recent = SystemTime::now()
                    .duration_since(guard.last_loaded_at)
                    .is_ok_and(|elapsed| elapsed < COARSE_MTIME_WINDOW);
                (guard.stamp, guard.content_sha256, recent, Arc::clone(&guard.registry))
            };
            let meta = match fs::metadata(path) {
                Ok(meta) => meta,
                Err(error) => {
                    reload_errors.fetch_add(1, Ordering::Relaxed);
                    tracing::error!(kind = ?error.kind(), "registry stat failed; keeping last valid snapshot");
                    return snapshot;
                }
            };
            let current_stamp = FileStamp::of(&meta);
            if current_stamp == old_stamp && !within_mtime_window {
                return snapshot;
            }
            let _gate = reload_gate.lock().unwrap_or_else(PoisonError::into_inner);
            match load_from_path(path) {
                Ok(loaded) => {
                    if loaded.stamp == old_stamp && loaded.content_sha256 == old_hash {
                        return snapshot;
                    }
                    let next = Arc::clone(&loaded.registry);
                    *cached.write().unwrap_or_else(PoisonError::into_inner) = loaded;
                    next
                }
                Err(error) => {
                    reload_errors.fetch_add(1, Ordering::Relaxed);
                    tracing::error!(kind = ?error.kind(), "registry hot-reload failed; keeping last valid snapshot");
                    snapshot
                }
            }
        }
    }
}

fn load_from_path(path: &Path) -> Result<CachedFile, std::io::Error> {
    let mut file = File::open(path)?;
    let meta = file.metadata()?;
    let mut bytes = Vec::with_capacity(usize::try_from(meta.len()).unwrap_or(0));
    file.read_to_end(&mut bytes)?;
    let content_sha256 = digest::sha256(&bytes);
    let registry =
        Registry::from_json(&bytes).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;
    Ok(CachedFile {
        stamp: FileStamp::of(&meta),
        content_sha256,
        last_loaded_at: SystemTime::now(),
        registry: Arc::new(registry),
    })
}

#[cfg(test)]
mod tests {
    use kotev_crypto::DeviceIdentity;
    use kotev_crypto::entropy::SeededEntropy;
    use kotev_testkit::fixtures::{id, workpack};
    use serde_json::{Value, json};

    use super::*;

    fn device(n: u64) -> Value {
        serde_json::to_value(DeviceIdentity::generate(id(n), &SeededEntropy::new(n)).unwrap().public().unwrap())
            .unwrap()
    }

    fn file() -> Value {
        json!({
            "devices": [device(101), device(102), device(201)],
            "workpacks": [{ "workpack_id": workpack(50), "authority_device_id": id::<DeviceId>(101), "team_device_ids": [id::<DeviceId>(102)] }],
        })
    }

    fn load(file: &Value) -> Result<Registry, RegistryError> {
        Registry::from_json(&serde_json::to_vec(file).unwrap())
    }

    #[test]
    fn a_device_has_a_role_only_in_the_workpacks_that_list_it() {
        let registry = load(&file()).unwrap();
        assert_eq!(registry.role(workpack(50), id(101)), Some(Role::Authority));
        assert_eq!(registry.role(workpack(50), id(102)), Some(Role::Team));
        assert_eq!(registry.role(workpack(50), id(201)), None, "registered, but not in this Work Pack");
        assert_eq!(registry.role(workpack(52), id(101)), None, "an unknown Work Pack");
        assert!(registry.device(id(201)).is_some());
        assert!(registry.device(id(999)).is_none());
    }

    #[test]
    fn a_registry_with_any_doubt_is_refused_whole() {
        let mut unknown = file();
        unknown["workpacks"][0]["team_device_ids"] = json!([id::<DeviceId>(102), id::<DeviceId>(103)]);
        let mut duplicate_device = file();
        duplicate_device["devices"] = json!([device(101), device(102), device(102)]);
        let mut duplicate_workpack = file();
        duplicate_workpack["workpacks"] = json!([file()["workpacks"][0], file()["workpacks"][0]]);
        let mut named = file();
        named["workpacks"][0]["name"] = json!("Gas Pipeline EPC");
        let mut bad_key = file();
        bad_key["devices"][0]["ed25519_public"] = json!("AAAA");

        assert_eq!(load(&unknown).err(), Some(RegistryError::UnknownDevice));
        assert_eq!(load(&duplicate_device).err(), Some(RegistryError::DuplicateDevice));
        assert_eq!(load(&duplicate_workpack).err(), Some(RegistryError::DuplicateWorkpack));
        assert_eq!(load(&named).err(), Some(RegistryError::Malformed), "no field beyond IDs and keys");
        assert_eq!(load(&bad_key).err(), Some(RegistryError::Malformed));
    }
}
