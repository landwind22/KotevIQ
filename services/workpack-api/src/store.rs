//! Where a Work Pack's ciphertext is kept, and the names it is kept under.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Mutex, PoisonError};

use kotev_crypto::{ObjectKind, directory, envelope, grant, object, team_objects};
use kotev_domain::ids::{DeviceId, EventId, VersionId, WorkpackId};
use kotev_domain::tender::Sha256Hex;

use crate::canonical;

/// One stored object.
///
/// A name holds parsed identifiers only, so no request text ever becomes part of a storage
/// key or a path. Its text form is exactly the name the desktop client lists and fetches
/// (`kotev_app::ports::ObjectName`); a test pins the two together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ObjectName {
    /// `events/<event hash>.json`: one signed, encrypted event envelope.
    Event(EventId),
    /// `objects/<version hash>.bin`: one sealed section version.
    SectionVersion(VersionId),
    /// `keys/<epoch>-<device uuid>.json`: a content key sealed to one device.
    KeyGrant { epoch: u32, device_id: DeviceId },
    /// `keys/<epoch>-recovery.json`: a content key sealed to the organisation's recovery key.
    RecoveryGrant { epoch: u32 },
    /// `directory/<serial>.json`: one serial of the Authority's signed device directory.
    Directory { serial: u64 },
    /// `offers/<device uuid>-<written_at>.json`: signed, double-sealed offered passages.
    Offers { device_id: DeviceId, written_at: u64 },
    /// `alerts/<device uuid>-<saved_at>.json`: signed, sealed alert address record.
    AlertAddress { device_id: DeviceId, saved_at: u64 },
    /// `standby/pc-<updated_at>.json`: signed standby sender designation.
    StandbyPc { updated_at: u64 },
    /// `standby/delivery-<device uuid>-<updated_at>.json`: signed, sealed standby delivery credentials.
    StandbyDelivery { device_id: DeviceId, updated_at: u64 },
    /// `attempts/<device uuid>-<updated_at>.json`: signed, tender-sealed reminder attempts.
    ReminderAttempts { device_id: DeviceId, updated_at: u64 },
    /// `decisions/<device uuid>-<written_at>.json`: signed, double-sealed Authority decision trail.
    DecisionTrail { device_id: DeviceId, written_at: u64 },
}

impl ObjectName {
    /// Reads the request path after `/v1/workpacks/{workpack_id}/`. Each name has one accepted spelling.
    pub fn from_route(tail: &str) -> Option<Self> {
        match tail.split('/').collect::<Vec<_>>()[..] {
            ["events", id] => Some(Self::Event(canonical(id)?)),
            ["objects", id] => Some(Self::SectionVersion(canonical(id)?)),
            ["keys", epoch, recipient] => Self::grant(epoch, recipient),
            ["directory", serial] => Some(Self::Directory { serial: canonical(serial)? }),
            ["offers", device, written_at] => {
                Some(Self::Offers { device_id: canonical(device)?, written_at: canonical(written_at)? })
            }
            ["alerts", device, saved_at] => {
                Some(Self::AlertAddress { device_id: canonical(device)?, saved_at: canonical(saved_at)? })
            }
            ["standby", "pc", updated_at] => Some(Self::StandbyPc { updated_at: canonical(updated_at)? }),
            ["standby", "delivery", device, updated_at] => {
                Some(Self::StandbyDelivery { device_id: canonical(device)?, updated_at: canonical(updated_at)? })
            }
            ["attempts", device, updated_at] => {
                Some(Self::ReminderAttempts { device_id: canonical(device)?, updated_at: canonical(updated_at)? })
            }
            ["decisions", device, written_at] => {
                Some(Self::DecisionTrail { device_id: canonical(device)?, written_at: canonical(written_at)? })
            }
            _ => None,
        }
    }

    /// Reads a stored name. Only the exact text that `Display` writes is accepted.
    pub fn parse(name: &str) -> Option<Self> {
        let (folder, file) = name.split_once('/')?;
        let device_and_time = |stem: &str| {
            let (device, time) = stem.rsplit_once('-')?;
            Some((canonical(device)?, canonical(time)?))
        };
        match folder {
            "events" => Some(Self::Event(canonical(file.strip_suffix(".json")?)?)),
            "objects" => Some(Self::SectionVersion(canonical(file.strip_suffix(".bin")?)?)),
            "keys" => {
                let (epoch, recipient) = file.strip_suffix(".json")?.split_once('-')?;
                Self::grant(epoch, recipient)
            }
            "directory" => Some(Self::Directory { serial: canonical(file.strip_suffix(".json")?)? }),
            "offers" => {
                let (device_id, written_at) = device_and_time(file.strip_suffix(".json")?)?;
                Some(Self::Offers { device_id, written_at })
            }
            "alerts" => {
                let (device_id, saved_at) = device_and_time(file.strip_suffix(".json")?)?;
                Some(Self::AlertAddress { device_id, saved_at })
            }
            "standby" => {
                let stem = file.strip_suffix(".json")?;
                if let Some(updated_at) = stem.strip_prefix("pc-") {
                    Some(Self::StandbyPc { updated_at: canonical(updated_at)? })
                } else {
                    let (device_id, updated_at) = device_and_time(stem.strip_prefix("delivery-")?)?;
                    Some(Self::StandbyDelivery { device_id, updated_at })
                }
            }
            "attempts" => {
                let (device_id, updated_at) = device_and_time(file.strip_suffix(".json")?)?;
                Some(Self::ReminderAttempts { device_id, updated_at })
            }
            "decisions" => {
                let (device_id, written_at) = device_and_time(file.strip_suffix(".json")?)?;
                Some(Self::DecisionTrail { device_id, written_at })
            }
            _ => None,
        }
    }

    fn grant(epoch: &str, recipient: &str) -> Option<Self> {
        let epoch = canonical(epoch)?;
        Some(if recipient == "recovery" {
            Self::RecoveryGrant { epoch }
        } else {
            Self::KeyGrant { epoch, device_id: canonical(recipient)? }
        })
    }

    /// The largest body this kind of object may have.
    pub const fn max_bytes(self) -> usize {
        match self {
            Self::Event(_) => envelope::MAX_ENVELOPE_BYTES,
            Self::SectionVersion(_) => object::MAX_OBJECT_BYTES,
            Self::KeyGrant { .. } | Self::RecoveryGrant { .. } => grant::MAX_GRANT_BYTES,
            Self::Directory { .. } => directory::MAX_DIRECTORY_BYTES,
            Self::Offers { .. } => team_objects::MAX_OFFERS_BYTES,
            Self::AlertAddress { .. } => team_objects::MAX_ALERT_ADDRESS_BYTES,
            Self::StandbyPc { .. } => team_objects::MAX_STANDBY_PC_BYTES,
            Self::StandbyDelivery { .. } => team_objects::MAX_STANDBY_DELIVERY_BYTES,
            Self::ReminderAttempts { .. } => team_objects::MAX_REMINDER_ATTEMPTS_BYTES,
            Self::DecisionTrail { .. } => team_objects::MAX_DECISION_TRAIL_BYTES,
        }
    }

    /// The same object as the desktop client names it, for the checks both sides share.
    pub fn as_client_name(self) -> kotev_crypto::ObjectName {
        kotev_crypto::ObjectName::of(match self {
            Self::Event(event_id) => ObjectKind::Event(event_id),
            Self::SectionVersion(version_id) => ObjectKind::SectionVersion(version_id),
            Self::KeyGrant { epoch, device_id } => ObjectKind::KeyGrant { epoch, device_id },
            Self::RecoveryGrant { epoch } => ObjectKind::RecoveryGrant { epoch },
            Self::Directory { serial } => ObjectKind::Directory { serial },
            Self::Offers { device_id, written_at } => ObjectKind::Offers { device_id, written_at },
            Self::AlertAddress { device_id, saved_at } => ObjectKind::AlertAddress { device_id, saved_at },
            Self::StandbyPc { updated_at } => ObjectKind::StandbyPc { updated_at },
            Self::StandbyDelivery { device_id, updated_at } => ObjectKind::StandbyDelivery { device_id, updated_at },
            Self::ReminderAttempts { device_id, updated_at } => ObjectKind::ReminderAttempts { device_id, updated_at },
            Self::DecisionTrail { device_id, written_at } => ObjectKind::DecisionTrail { device_id, written_at },
        })
    }
}

impl fmt::Display for ObjectName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Event(event_id) => write!(f, "events/{event_id}.json"),
            Self::SectionVersion(version_id) => write!(f, "objects/{version_id}.bin"),
            Self::KeyGrant { epoch, device_id } => write!(f, "keys/{epoch}-{device_id}.json"),
            Self::RecoveryGrant { epoch } => write!(f, "keys/{epoch}-recovery.json"),
            Self::Directory { serial } => write!(f, "directory/{serial}.json"),
            Self::Offers { device_id, written_at } => write!(f, "offers/{device_id}-{written_at}.json"),
            Self::AlertAddress { device_id, saved_at } => write!(f, "alerts/{device_id}-{saved_at}.json"),
            Self::StandbyPc { updated_at } => write!(f, "standby/pc-{updated_at}.json"),
            Self::StandbyDelivery { device_id, updated_at } => {
                write!(f, "standby/delivery-{device_id}-{updated_at}.json")
            }
            Self::ReminderAttempts { device_id, updated_at } => write!(f, "attempts/{device_id}-{updated_at}.json"),
            Self::DecisionTrail { device_id, written_at } => write!(f, "decisions/{device_id}-{written_at}.json"),
        }
    }
}

/// One line of a Work Pack's index: everything the server knows about an object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexEntry {
    /// What the object is.
    pub name: ObjectName,
    /// Its length in bytes.
    pub size: u64,
    /// UTC milliseconds. Strictly increasing within a Work Pack in the order objects became
    /// readable, so a client paging by it never skips an object stored meanwhile.
    pub stored_at: u64,
}

/// What a [`Store::put`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Put {
    /// The bytes are now stored under the name.
    Created,
    /// The same bytes were already stored under this name. Nothing changed.
    AlreadyStored,
    /// Other bytes are stored under this name. Nothing changed.
    Conflict,
    /// The Work Pack was deleted. It takes no new objects.
    WorkpackDeleted,
}

/// Storage failed. It carries the I/O error kind only, never a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("storage failed: {0}")]
pub struct StoreError(pub std::io::ErrorKind);

impl From<std::io::Error> for StoreError {
    fn from(error: std::io::Error) -> Self {
        Self(error.kind())
    }
}

/// Optional backend storage telemetry exposed on `/metrics`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StoreMetricsSnapshot {
    /// None when the index did not answer. Whoever reads 0 takes the last sealed key of a deleted tender for gone.
    pub pending_unpins: Option<u64>,
    pub gc_drained_total: u64,
    pub tamper_detected_total: u64,
}

/// Immutable object storage, one namespace per Work Pack.
///
/// This is the seam for production storage: S3-compatible objects (`SeaweedFS` or Garage) for
/// the bytes and PostgreSQL for the index. Calls block; the API runs them off the async threads.
pub trait Store: Send + Sync {
    /// Stores `bytes` under `name` unless something is already there. `now` is the server
    /// clock; the entry's `stored_at` is `now`, or one past the Work Pack's newest entry.
    fn put(&self, workpack_id: WorkpackId, name: ObjectName, bytes: &[u8], now: u64) -> Result<Put, StoreError>;
    /// Same as [`Self::put`] when the caller already hashed `bytes`.
    fn put_with_sha256(
        &self,
        workpack_id: WorkpackId,
        name: ObjectName,
        bytes: &[u8],
        _content_sha256: &Sha256Hex,
        now: u64,
    ) -> Result<Put, StoreError> {
        self.put(workpack_id, name, bytes, now)
    }
    /// The length of the stored bytes, or `None` when nothing is stored under `name`.
    fn size(&self, workpack_id: WorkpackId, name: ObjectName) -> Result<Option<u64>, StoreError>;
    /// The stored bytes, or `None` when nothing is stored under `name`.
    fn get(&self, workpack_id: WorkpackId, name: ObjectName) -> Result<Option<Vec<u8>>, StoreError>;
    /// Up to `limit` entries with `stored_at` greater than `after`, oldest first.
    fn index(&self, workpack_id: WorkpackId, after: Option<u64>, limit: usize) -> Result<Vec<IndexEntry>, StoreError>;
    /// Takes `name` out of the Work Pack while it holds exactly `seen`, so the name takes bytes
    /// again. Other bytes under the name, or none, stay as they are.
    fn set_aside(&self, workpack_id: WorkpackId, name: ObjectName, seen: &[u8]) -> Result<(), StoreError>;
    /// Removes every object of the Work Pack and refuses new ones from then on.
    fn delete(&self, workpack_id: WorkpackId) -> Result<(), StoreError>;
    /// Fails while the store is known not to take an upload.
    fn ready(&self) -> Result<(), StoreError> {
        Ok(())
    }
    /// The free space of the storage, where that is known.
    fn free_bytes(&self) -> Option<u64> {
        None
    }
    /// Optional backend-specific metrics (e.g. Sia GC queue depth and tamper counter).
    fn metrics_snapshot(&self) -> Option<StoreMetricsSnapshot> {
        None
    }
}

/// The `stored_at` for a new entry: the clock, unless that would not sort after the newest entry.
pub(crate) fn next_stored_at(now: u64, newest: Option<u64>) -> u64 {
    newest.map_or(now, |newest| now.max(newest.saturating_add(1)))
}

/// A store in memory, for tests.
#[derive(Debug, Default)]
pub struct MemoryStore {
    workpacks: Mutex<HashMap<WorkpackId, Shelf>>,
}

#[derive(Debug, Default)]
struct Shelf {
    deleted: bool,
    /// In `stored_at` order.
    entries: Vec<(IndexEntry, Vec<u8>)>,
}

impl MemoryStore {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    fn with_shelf<T>(&self, workpack_id: WorkpackId, f: impl FnOnce(&mut Shelf) -> T) -> T {
        let mut workpacks = self.workpacks.lock().unwrap_or_else(PoisonError::into_inner);
        f(workpacks.entry(workpack_id).or_default())
    }
}

impl Store for MemoryStore {
    fn put(&self, workpack_id: WorkpackId, name: ObjectName, bytes: &[u8], now: u64) -> Result<Put, StoreError> {
        Ok(self.with_shelf(workpack_id, |shelf| {
            if shelf.deleted {
                return Put::WorkpackDeleted;
            }
            if let Some((_, stored)) = shelf.entries.iter().find(|(entry, _)| entry.name == name) {
                return if stored == bytes { Put::AlreadyStored } else { Put::Conflict };
            }
            let stored_at = next_stored_at(now, shelf.entries.last().map(|(entry, _)| entry.stored_at));
            let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
            shelf.entries.push((IndexEntry { name, size, stored_at }, bytes.to_vec()));
            Put::Created
        }))
    }

    fn size(&self, workpack_id: WorkpackId, name: ObjectName) -> Result<Option<u64>, StoreError> {
        Ok(self.with_shelf(workpack_id, |shelf| {
            shelf.entries.iter().find(|(entry, _)| entry.name == name).map(|(entry, _)| entry.size)
        }))
    }

    fn get(&self, workpack_id: WorkpackId, name: ObjectName) -> Result<Option<Vec<u8>>, StoreError> {
        Ok(self.with_shelf(workpack_id, |shelf| {
            shelf.entries.iter().find(|(entry, _)| entry.name == name).map(|(_, bytes)| bytes.clone())
        }))
    }

    fn index(&self, workpack_id: WorkpackId, after: Option<u64>, limit: usize) -> Result<Vec<IndexEntry>, StoreError> {
        Ok(self.with_shelf(workpack_id, |shelf| {
            let entries = shelf.entries.iter().map(|(entry, _)| *entry);
            entries.filter(|entry| after.is_none_or(|after| entry.stored_at > after)).take(limit).collect()
        }))
    }

    fn set_aside(&self, workpack_id: WorkpackId, name: ObjectName, seen: &[u8]) -> Result<(), StoreError> {
        self.with_shelf(workpack_id, |shelf| {
            shelf.entries.retain(|(entry, bytes)| entry.name != name || bytes != seen);
        });
        Ok(())
    }

    fn delete(&self, workpack_id: WorkpackId) -> Result<(), StoreError> {
        self.with_shelf(workpack_id, |shelf| *shelf = Shelf { deleted: true, entries: Vec::new() });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use kotev_app::ports::{ObjectKind, ObjectName as ClientName};
    use kotev_testkit::fixtures::{event, id, version};

    use super::*;

    #[test]
    fn each_name_is_spelled_exactly_as_the_client_spells_it() {
        let device_id: DeviceId = id(103);
        let pairs = [
            (ObjectName::Event(event(1)), ClientName::of(ObjectKind::Event(event(1)))),
            (ObjectName::SectionVersion(version(2)), ClientName::of(ObjectKind::SectionVersion(version(2)))),
            (
                ObjectName::KeyGrant { epoch: 0, device_id },
                ClientName::of(ObjectKind::KeyGrant { epoch: 0, device_id }),
            ),
            (ObjectName::RecoveryGrant { epoch: 4_000_000_000 }, ClientName::recovery_grant(4_000_000_000)),
            (ObjectName::Offers { device_id, written_at: 42 }, ClientName::offers(device_id, 42)),
            (ObjectName::AlertAddress { device_id, saved_at: 43 }, ClientName::alert_address(device_id, 43)),
            (ObjectName::StandbyPc { updated_at: 44 }, ClientName::standby_pc(44)),
            (ObjectName::StandbyDelivery { device_id, updated_at: 45 }, ClientName::standby_delivery(device_id, 45)),
            (ObjectName::ReminderAttempts { device_id, updated_at: 46 }, ClientName::reminder_attempts(device_id, 46)),
            (ObjectName::DecisionTrail { device_id, written_at: 47 }, ClientName::decision_trail(device_id, 47)),
        ];
        for (ours, theirs) in pairs {
            assert_eq!(ours.to_string(), theirs.as_str());
            assert_eq!(ObjectName::parse(theirs.as_str()), Some(ours));
        }
        // Restated from the specification, so a change on both sides at once still shows.
        let event = "events/975b0725ec64839e11537b60211ba57958d3fb6257961a2354c828a3888ae08c.json";
        assert_eq!(ObjectName::parse(event).map(|name| name.to_string()).as_deref(), Some(event));
        assert_eq!(ObjectName::KeyGrant { epoch: 3, device_id }.to_string(), format!("keys/3-{device_id}.json"));
        assert_eq!(ObjectName::RecoveryGrant { epoch: 3 }.to_string(), "keys/3-recovery.json");
        assert_eq!(ObjectName::Directory { serial: 7 }.to_string(), "directory/7.json");
    }

    #[test]
    fn a_stored_name_of_any_other_shape_is_not_ours() {
        let uuid = "0193c5e2-7b1a-7c3e-9a1f-4b2d6e8f0a11";
        let hash = "975b0725ec64839e11537b60211ba57958d3fb6257961a2354c828a3888ae08c";
        for hostile in [
            "events/../../secrets.json".to_owned(),
            format!("events/{hash}.json.tmp"),
            format!("events/{}.json", hash.to_uppercase()),
            format!("events/{uuid}.json"),
            format!("objects/{uuid}.bin"),
            format!("objects/{hash}.json"),
            format!("keys/03-{uuid}.json"),
            "keys/3-Recovery.json".to_owned(),
            "keys/3.json".to_owned(),
            "directory/07.json".to_owned(),
            "directory/-7.json".to_owned(),
            "directory/18446744073709551616.json".to_owned(),
            "directory/7.bin".to_owned(),
            format!("offers/{uuid}-042.json"),
            format!("alerts/{uuid}-01.json"),
            "standby/pc-01.json".to_owned(),
            format!("standby/delivery-{uuid}-01.json"),
            format!("attempts/{uuid}-01.json"),
            format!("decisions/{uuid}-01.json"),
            format!("decisions/{}-47.json", uuid.to_uppercase()),
            "decisions/123.json".to_owned(),
            "desktop.ini".to_owned(),
            String::new(),
        ] {
            assert_eq!(ObjectName::parse(&hostile), None, "{hostile}");
            assert_eq!(ClientName::parse(&hostile), None, "the client agrees: {hostile}");
        }
    }

    #[test]
    fn a_route_names_an_object_in_one_spelling_only() {
        let uuid = "0193c5e2-7b1a-7c3e-9a1f-4b2d6e8f0a11";
        let hash = "975b0725ec64839e11537b60211ba57958d3fb6257961a2354c828a3888ae08c";
        let device_id: DeviceId = uuid.parse().unwrap();
        assert_eq!(ObjectName::from_route(&format!("events/{hash}")), Some(ObjectName::Event(hash.parse().unwrap())));
        assert_eq!(ObjectName::from_route(&format!("events/{uuid}")), None, "an event is named by a hash");
        assert_eq!(
            ObjectName::from_route(&format!("keys/12/{uuid}")),
            Some(ObjectName::KeyGrant { epoch: 12, device_id })
        );
        assert_eq!(ObjectName::from_route("keys/0/recovery"), Some(ObjectName::RecoveryGrant { epoch: 0 }));
        assert_eq!(ObjectName::from_route("directory/7"), Some(ObjectName::Directory { serial: 7 }));
        assert_eq!(
            ObjectName::from_route(&format!("offers/{uuid}/42")),
            Some(ObjectName::Offers { device_id, written_at: 42 })
        );
        assert_eq!(
            ObjectName::from_route(&format!("alerts/{uuid}/43")),
            Some(ObjectName::AlertAddress { device_id, saved_at: 43 })
        );
        assert_eq!(ObjectName::from_route("standby/pc/44"), Some(ObjectName::StandbyPc { updated_at: 44 }));
        assert_eq!(
            ObjectName::from_route(&format!("standby/delivery/{uuid}/45")),
            Some(ObjectName::StandbyDelivery { device_id, updated_at: 45 })
        );
        assert_eq!(
            ObjectName::from_route(&format!("attempts/{uuid}/46")),
            Some(ObjectName::ReminderAttempts { device_id, updated_at: 46 })
        );
        assert_eq!(
            ObjectName::from_route(&format!("decisions/{uuid}/47")),
            Some(ObjectName::DecisionTrail { device_id, written_at: 47 })
        );
        let hostile_directories = ["directory/07", "directory/+7", "directory/7.json", "directory/", "directory/7/8"];
        for hostile in hostile_directories {
            assert_eq!(ObjectName::from_route(hostile), None, "{hostile}");
        }
        for hostile in ["keys/+1/recovery", "keys/1/", "events/", "events", "", "/events/x"] {
            assert_eq!(ObjectName::from_route(hostile), None, "{hostile}");
        }
    }

    #[test]
    fn each_kind_has_its_size_limit() {
        assert_eq!(ObjectName::Event(event(1)).max_bytes(), 8 * 1024 * 1024);
        assert_eq!(ObjectName::SectionVersion(version(1)).max_bytes(), 128 * 1024 * 1024);
        assert_eq!(ObjectName::RecoveryGrant { epoch: 1 }.max_bytes(), 8192);
        assert_eq!(ObjectName::KeyGrant { epoch: 1, device_id: id(1) }.max_bytes(), 8192);
        assert_eq!(ObjectName::Directory { serial: 1 }.max_bytes(), 64 * 1024);
        assert_eq!(ObjectName::Offers { device_id: id(1), written_at: 1 }.max_bytes(), 4 * 1024 * 1024);
        assert_eq!(ObjectName::AlertAddress { device_id: id(1), saved_at: 1 }.max_bytes(), 64 * 1024);
        assert_eq!(ObjectName::StandbyPc { updated_at: 1 }.max_bytes(), 64 * 1024);
        assert_eq!(ObjectName::StandbyDelivery { device_id: id(1), updated_at: 1 }.max_bytes(), 256 * 1024);
        assert_eq!(ObjectName::ReminderAttempts { device_id: id(1), updated_at: 1 }.max_bytes(), 256 * 1024);
        assert_eq!(ObjectName::DecisionTrail { device_id: id(1), written_at: 1 }.max_bytes(), 16 * 1024 * 1024);
    }
}
