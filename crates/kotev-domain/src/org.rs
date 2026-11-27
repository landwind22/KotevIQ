//! The organisation: roles, departments, licence packages and the key ring.
//! Rules C-01 and C-02 live here.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::DomainError;
use crate::ids::{DeviceId, KeyId};
use crate::time::UtcMillis;

/// What a key lets its holder do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Key 1. The final bid authority.
    Authority,
    /// Key 2. Runs sectionalising and chases the missing list.
    BidManager,
    /// Keys 3 and up. Owns one department's section.
    DepartmentLead,
}

/// The five teams a requirement can be routed to (plan 2.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Department {
    QaQc,
    Hse,
    Finance,
    CoreTechnical,
    LegalHrNationalContent,
}

impl Department {
    pub const ALL: [Self; 5] =
        [Self::QaQc, Self::Hse, Self::Finance, Self::CoreTechnical, Self::LegalHrNationalContent];
}

/// The key holder who issued a command or wrote an event, and the one PC they act from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Actor {
    pub key_id: KeyId,
    pub device_id: DeviceId,
    pub role: Role,
}

impl Actor {
    pub fn is_authority(&self) -> bool {
        self.role == Role::Authority
    }

    /// The Bid Manager and the Authority both run the tender set-up (FR-03).
    pub fn runs_the_bid(&self) -> bool {
        matches!(self.role, Role::Authority | Role::BidManager)
    }
}

/// Licences are sold per organisation in packages, not per seat (FR-104).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Package {
    Core,
    Extended,
}

impl Package {
    /// The most keys that may be live at once (C-01).
    pub const fn key_limit(self) -> usize {
        match self {
            Self::Core => 5,
            Self::Extended => 7,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyStatus {
    /// Assigned to a person, not yet activated on a PC.
    Issued,
    Active,
    Suspended,
    /// Final. A revoked key never comes back, and it frees its package slot.
    Revoked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyHolder {
    pub key_id: KeyId,
    /// The organisation's own reference for the person. It stays with the organisation.
    pub person: String,
    pub role: Role,
    pub department: Option<Department>,
    pub status: KeyStatus,
    pub device_id: Option<DeviceId>,
    pub activated_at: Option<UtcMillis>,
    pub revoked_at: Option<UtcMillis>,
}

/// Returned when a change removes a device's right to read new versions.
/// The caller must rotate the tender keys (handler E-07).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use = "revoking or reassigning a key requires a tender-key rotation (E-07)"]
pub struct RotationRequired {
    pub key_id: KeyId,
    pub removed_device: Option<DeviceId>,
}

/// Every key an organisation has issued, with the rules that cap and bind them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyRing {
    package: Package,
    holders: BTreeMap<KeyId, KeyHolder>,
    /// Every PC a key was bound to before a revocation or a hand-over, with that key.
    retired: BTreeMap<DeviceId, KeyId>,
}

impl KeyRing {
    pub fn new(package: Package) -> Self {
        Self { package, holders: BTreeMap::new(), retired: BTreeMap::new() }
    }

    pub fn package(&self) -> Package {
        self.package
    }

    pub fn holders(&self) -> impl Iterator<Item = &KeyHolder> {
        self.holders.values()
    }

    fn live(&self) -> impl Iterator<Item = &KeyHolder> {
        self.holders.values().filter(|h| h.status != KeyStatus::Revoked)
    }

    fn holder_mut(&mut self, key_id: KeyId) -> Result<&mut KeyHolder, DomainError> {
        self.holders.get_mut(&key_id).ok_or(DomainError::UnknownReference)
    }

    /// Assigns a new key to a named person.
    pub fn issue(
        &mut self,
        key_id: KeyId,
        person: &str,
        role: Role,
        department: Option<Department>,
    ) -> Result<(), DomainError> {
        let person = person.trim();
        if person.is_empty() {
            return Err(DomainError::EmptyText);
        }
        if self.holders.contains_key(&key_id) {
            return Err(DomainError::DuplicateId);
        }
        if self.live().count() >= self.package.key_limit() {
            return Err(DomainError::KeyLimitReached);
        }
        if self.live().any(|h| h.person == person) {
            return Err(DomainError::PersonAlreadyHoldsKey);
        }
        if role == Role::Authority && self.live().any(|h| h.role == Role::Authority) {
            return Err(DomainError::AuthorityKeyRule);
        }
        self.holders.insert(
            key_id,
            KeyHolder {
                key_id,
                person: person.to_owned(),
                role,
                department,
                status: KeyStatus::Issued,
                device_id: None,
                activated_at: None,
                revoked_at: None,
            },
        );
        Ok(())
    }

    /// Binds an issued key to the one PC it will run on. A PC is registered once: a device ID
    /// that any key ever used is refused, so an event's device always names one key.
    pub fn activate(&mut self, key_id: KeyId, device_id: DeviceId, at: UtcMillis) -> Result<(), DomainError> {
        if self.retired.contains_key(&device_id) || self.holders.values().any(|h| h.device_id == Some(device_id)) {
            return Err(DomainError::DeviceAlreadyBound);
        }
        let holder = self.holder_mut(key_id)?;
        if holder.status != KeyStatus::Issued {
            return Err(DomainError::WrongKeyState);
        }
        holder.status = KeyStatus::Active;
        holder.device_id = Some(device_id);
        holder.activated_at = Some(at);
        Ok(())
    }

    pub fn suspend(&mut self, key_id: KeyId) -> Result<(), DomainError> {
        let holder = self.holder_mut(key_id)?;
        if holder.status != KeyStatus::Active {
            return Err(DomainError::WrongKeyState);
        }
        holder.status = KeyStatus::Suspended;
        Ok(())
    }

    pub fn resume(&mut self, key_id: KeyId) -> Result<(), DomainError> {
        let holder = self.holder_mut(key_id)?;
        if holder.status != KeyStatus::Suspended {
            return Err(DomainError::WrongKeyState);
        }
        holder.status = KeyStatus::Active;
        Ok(())
    }

    /// Ends a key for good. The Authority key cannot be revoked: the organisation
    /// recovers it with the recovery kit instead (UC-13).
    pub fn revoke(&mut self, key_id: KeyId, at: UtcMillis) -> Result<RotationRequired, DomainError> {
        let holder = self.holder_mut(key_id)?;
        if holder.status == KeyStatus::Revoked {
            return Err(DomainError::WrongKeyState);
        }
        if holder.role == Role::Authority {
            return Err(DomainError::AuthorityKeyRule);
        }
        let removed_device = holder.device_id.take();
        holder.status = KeyStatus::Revoked;
        holder.revoked_at = Some(at);
        self.retired.extend(removed_device.map(|device_id| (device_id, key_id)));
        Ok(RotationRequired { key_id, removed_device })
    }

    /// Hands a key to a successor (UC-16). The old PC loses access and the key waits
    /// to be activated on the successor's PC.
    pub fn reassign(&mut self, key_id: KeyId, successor: &str) -> Result<RotationRequired, DomainError> {
        let successor = successor.trim();
        if successor.is_empty() {
            return Err(DomainError::EmptyText);
        }
        if self.live().any(|h| h.person == successor && h.key_id != key_id) {
            return Err(DomainError::PersonAlreadyHoldsKey);
        }
        let holder = self.holder_mut(key_id)?;
        if holder.status == KeyStatus::Revoked {
            return Err(DomainError::WrongKeyState);
        }
        let removed_device = holder.device_id.take();
        successor.clone_into(&mut holder.person);
        holder.status = KeyStatus::Issued;
        holder.activated_at = None;
        self.retired.extend(removed_device.map(|device_id| (device_id, key_id)));
        Ok(RotationRequired { key_id, removed_device })
    }

    /// Every PC a key of this organisation was ever bound to, whatever its status now.
    ///
    /// A roster feeds a replay, and a replay must accept what a since-removed PC wrote while
    /// it was a member. So the ring remembers the PCs it retired and lists them here, as the
    /// signed device directory does. Whether a PC may still write is decided in the event
    /// stream, by the rotation that removes it.
    pub fn roster(&self) -> Roster {
        let bound = self.holders.values().filter_map(|h| Some((h.device_id?, h.key_id)));
        let retired = self.retired.iter().map(|(device_id, key_id)| (*device_id, *key_id));
        Roster::new(bound.chain(retired).filter_map(|(device_id, key_id)| {
            let holder = self.holders.get(&key_id)?;
            let active = holder.status == KeyStatus::Active && holder.device_id == Some(device_id);
            Some(RosterEntry { key_id, role: holder.role, device_id, active })
        }))
    }
}

/// One PC and the key it is, or was, bound to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RosterEntry {
    pub key_id: KeyId,
    pub role: Role,
    pub device_id: DeviceId,
    /// Whether the PC takes part now, as the signed device directory lists it. Only the
    /// Authority's entry is read for this: it says whose removals of other PCs are final.
    pub active: bool,
}

/// Every PC the organisation has ever registered, with the key each was bound to.
///
/// A key can have an old PC and a new one (UC-16), so entries are held by device. The roster
/// says who wrote an event. It does not say who may write now: a PC stops writing when a
/// `KeyEpochRotated` event in the tender's own stream removes it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Roster {
    entries: BTreeMap<DeviceId, RosterEntry>,
}

impl Roster {
    pub fn new(entries: impl IntoIterator<Item = RosterEntry>) -> Self {
        Self { entries: entries.into_iter().map(|e| (e.device_id, e)).collect() }
    }

    /// The actor behind an event, if that PC is or ever was registered to that key.
    pub fn author(&self, key_id: KeyId, device_id: DeviceId) -> Option<Actor> {
        let entry = self.entries.get(&device_id).filter(|e| e.key_id == key_id)?;
        Some(Actor { key_id, device_id, role: entry.role })
    }

    pub fn entries(&self) -> impl Iterator<Item = &RosterEntry> {
        self.entries.values()
    }

    /// The PC the Authority key is on now. A PC it replaced keeps the Authority role on the
    /// roster and is not active.
    pub fn active_authority(&self) -> Option<DeviceId> {
        self.entries.values().find(|e| e.active && e.role == Role::Authority).map(|e| e.device_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::Uuid7;

    fn key(n: u8) -> KeyId {
        Uuid7::from_parts(u64::from(n), &[n; 10]).into()
    }
    fn device(n: u8) -> DeviceId {
        Uuid7::from_parts(1_000 + u64::from(n), &[n; 10]).into()
    }
    fn at(ms: i64) -> UtcMillis {
        UtcMillis::new(ms).unwrap()
    }

    fn ring_with(package: Package, leads: u8) -> KeyRing {
        let mut ring = KeyRing::new(package);
        ring.issue(key(1), "authority", Role::Authority, None).unwrap();
        ring.issue(key(2), "bid manager", Role::BidManager, None).unwrap();
        for n in 0..leads {
            ring.issue(key(3 + n), &format!("lead {n}"), Role::DepartmentLead, Some(Department::Hse)).unwrap();
        }
        ring
    }

    #[test]
    fn c_01_core_package_stops_at_five_keys() {
        let mut ring = ring_with(Package::Core, 3);
        let sixth = ring.issue(key(9), "one too many", Role::DepartmentLead, Some(Department::Finance));
        assert_eq!(sixth, Err(DomainError::KeyLimitReached));
    }

    #[test]
    fn c_01_extended_package_stops_at_seven_keys() {
        let mut ring = ring_with(Package::Extended, 5);
        let eighth = ring.issue(key(9), "one too many", Role::DepartmentLead, Some(Department::Finance));
        assert_eq!(eighth, Err(DomainError::KeyLimitReached));
    }

    #[test]
    fn c_01_a_revoked_key_frees_its_slot() {
        let mut ring = ring_with(Package::Core, 3);
        let _ = ring.revoke(key(5), at(10)).unwrap();
        assert_eq!(ring.issue(key(9), "replacement", Role::DepartmentLead, Some(Department::Hse)), Ok(()));
    }

    #[test]
    fn c_02_one_key_per_person() {
        let mut ring = ring_with(Package::Core, 0);
        let second = ring.issue(key(9), " bid manager ", Role::DepartmentLead, Some(Department::Hse));
        assert_eq!(second, Err(DomainError::PersonAlreadyHoldsKey));
    }

    #[test]
    fn c_02_one_active_pc_per_key_and_one_key_per_pc() {
        let mut ring = ring_with(Package::Core, 1);
        ring.activate(key(2), device(1), at(1)).unwrap();
        assert_eq!(ring.activate(key(2), device(2), at(2)), Err(DomainError::WrongKeyState));
        assert_eq!(ring.activate(key(3), device(1), at(2)), Err(DomainError::DeviceAlreadyBound));
    }

    #[test]
    fn there_is_exactly_one_authority_key_and_it_cannot_be_revoked() {
        let mut ring = ring_with(Package::Core, 0);
        assert_eq!(ring.issue(key(9), "second boss", Role::Authority, None), Err(DomainError::AuthorityKeyRule));
        assert_eq!(ring.revoke(key(1), at(1)), Err(DomainError::AuthorityKeyRule));
    }

    #[test]
    fn revoking_a_key_reports_the_device_to_rotate_out() {
        let mut ring = ring_with(Package::Core, 1);
        ring.activate(key(3), device(3), at(1)).unwrap();
        let rotation = ring.revoke(key(3), at(2)).unwrap();
        assert_eq!(rotation, RotationRequired { key_id: key(3), removed_device: Some(device(3)) });
        assert_eq!(ring.revoke(key(3), at(3)), Err(DomainError::WrongKeyState));
    }

    #[test]
    fn uc_16_reassigning_a_key_drops_the_old_pc_and_waits_for_the_new_one() {
        let mut ring = ring_with(Package::Core, 1);
        ring.activate(key(3), device(3), at(1)).unwrap();
        let rotation = ring.reassign(key(3), "successor").unwrap();
        assert_eq!(rotation.removed_device, Some(device(3)));
        assert_eq!(
            ring.holders().find(|h| h.key_id == key(3)).map(|h| (h.status, h.device_id)),
            Some((KeyStatus::Issued, None))
        );
        ring.activate(key(3), device(4), at(5)).unwrap();
        assert_eq!(ring.roster().author(key(3), device(4)).map(|a| a.role), Some(Role::DepartmentLead));
    }

    #[test]
    fn uc_16_the_roster_keeps_a_replaced_or_revoked_pc_so_its_earlier_events_still_replay() {
        let mut ring = ring_with(Package::Core, 2);
        ring.activate(key(3), device(3), at(1)).unwrap();
        ring.activate(key(4), device(5), at(1)).unwrap();
        let _ = ring.reassign(key(3), "successor").unwrap();
        ring.activate(key(3), device(4), at(5)).unwrap();
        let _ = ring.revoke(key(4), at(6)).unwrap();

        let roster = ring.roster();
        let old_pc = Actor { key_id: key(3), device_id: device(3), role: Role::DepartmentLead };
        assert_eq!(roster.author(key(3), device(3)), Some(old_pc), "the PC that was replaced");
        assert_eq!(roster.author(key(3), device(4)).map(|a| a.device_id), Some(device(4)), "its successor");
        assert_eq!(roster.author(key(4), device(5)).map(|a| a.role), Some(Role::DepartmentLead), "a revoked key's PC");
        assert_eq!(roster.entries().count(), 3);
        let active: Vec<_> = roster.entries().filter(|e| e.active).map(|e| e.device_id).collect();
        assert_eq!(active, [device(4)], "only the PC a live key is bound to now");
    }

    #[test]
    fn the_roster_names_the_pc_the_authority_key_is_on_now() {
        let mut ring = ring_with(Package::Core, 0);
        assert_eq!(ring.roster().active_authority(), None, "issued, never activated");
        ring.activate(key(1), device(1), at(1)).unwrap();
        ring.activate(key(2), device(2), at(1)).unwrap();
        assert_eq!(ring.roster().active_authority(), Some(device(1)));
        let _ = ring.reassign(key(1), "next authority").unwrap();
        assert_eq!(ring.roster().active_authority(), None, "the old PC keeps the role and is not active");
        ring.activate(key(1), device(9), at(2)).unwrap();
        assert_eq!(ring.roster().active_authority(), Some(device(9)));
    }

    #[test]
    fn c_02_a_pc_is_registered_once_and_never_under_a_second_key() {
        let mut ring = ring_with(Package::Core, 2);
        ring.activate(key(3), device(3), at(1)).unwrap();
        let _ = ring.revoke(key(3), at(2)).unwrap();
        assert_eq!(ring.activate(key(4), device(3), at(3)), Err(DomainError::DeviceAlreadyBound));
    }

    #[test]
    fn the_roster_names_a_key_only_on_a_pc_it_was_bound_to() {
        let mut ring = ring_with(Package::Core, 1);
        ring.activate(key(1), device(1), at(1)).unwrap();
        ring.activate(key(3), device(3), at(1)).unwrap();
        ring.suspend(key(3)).unwrap();
        let roster = ring.roster();
        assert!(roster.author(key(1), device(1)).is_some_and(|a| a.is_authority()));
        assert!(roster.author(key(1), device(9)).is_none(), "a PC nobody registered");
        assert!(roster.author(key(1), device(3)).is_none(), "another key's PC");
        assert!(roster.author(key(2), device(2)).is_none(), "issued, never activated");
        assert!(roster.author(key(3), device(3)).is_some(), "suspended, and still the author of what it wrote");
    }
}
