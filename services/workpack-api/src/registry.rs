//! Which devices belong to which Work Pack. This is all the server knows about a client.
//!
//! The registry is a JSON file read at start. It holds device IDs and public keys, never a
//! name or an e-mail address:
//!
//! ```json
//! {
//!   "devices": [
//!     { "device_id": "<uuid>", "ed25519_public": "<base64>", "x25519_public": "<base64>" }
//!   ],
//!   "workpacks": [
//!     { "workpack_id": "<uuid>", "authority_device_id": "<uuid>", "team_device_ids": ["<uuid>"] }
//!   ]
//! }
//! ```
//!
//! A device entry is the `DevicePublic` each PC registers. The server checks request and
//! envelope signatures with its Ed25519 key and never uses the X25519 key.
// shortcut: the registry is a file read once at start, add registry management over the API
// (with key rotation and an audit log of each change) when organisations enrol themselves.

use std::collections::{HashMap, HashSet};

use kotev_crypto::{DeviceDirectory, DevicePublic, PortResult};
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
}

#[derive(Debug)]
struct Members {
    authority: DeviceId,
    team: HashSet<DeviceId>,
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
            let named = std::iter::once(&workpack.authority_device_id).chain(&workpack.team_device_ids);
            if !named.into_iter().all(|device_id| devices.contains_key(device_id)) {
                return Err(RegistryError::UnknownDevice);
            }
            let members = Members {
                authority: workpack.authority_device_id,
                team: workpack.team_device_ids.into_iter().collect(),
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
}

/// The registered devices of one Work Pack, for checking who signed an object stored in it.
#[derive(Debug, Clone, Copy)]
pub struct WorkpackDevices<'a> {
    registry: &'a Registry,
    workpack_id: WorkpackId,
}

impl Registry {
    /// The devices of one Work Pack. A device registered only for another Work Pack is not among them.
    pub fn members(&self, workpack_id: WorkpackId) -> WorkpackDevices<'_> {
        WorkpackDevices { registry: self, workpack_id }
    }
}

impl DeviceDirectory for WorkpackDevices<'_> {
    fn device(&self, device_id: DeviceId) -> PortResult<Option<DevicePublic>> {
        let member = self.registry.role(self.workpack_id, device_id).is_some();
        Ok(self.registry.device(device_id).filter(|_| member).copied())
    }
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
