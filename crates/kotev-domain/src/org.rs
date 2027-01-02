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

    /// Raises the ring to a larger licence package. A smaller package is left unchanged.
    pub fn raise_package(&mut self, package: Package) {
        if package.key_limit() > self.package.key_limit() {
            self.package = package;
        }
    }

    pub fn holders(&self) -> impl Iterator<Item = &KeyHolder> {
        self.holders.values()
    }

    /// True when this PC was bound to a key and later retired by a revoke or a hand-over.
    pub fn device_retired(&self, device_id: DeviceId) -> bool {
        self.retired.contains_key(&device_id)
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

    /// Records a key that was already revoked. The key uses no live package slot.
    pub fn record_revoked(
        &mut self,
        key_id: KeyId,
        person: &str,
        role: Role,
        retired_devices: &[DeviceId],
        at: UtcMillis,
    ) -> Result<(), DomainError> {
        let person = person.trim();
        if person.is_empty() {
            return Err(DomainError::EmptyText);
        }
        if self.holders.contains_key(&key_id) {
            return Err(DomainError::DuplicateId);
        }
        if role == Role::Authority {
            return Err(DomainError::AuthorityKeyRule);
        }
        self.holders.insert(
            key_id,
            KeyHolder {
                key_id,
                person: person.to_owned(),
                role,
                department: None,
                status: KeyStatus::Revoked,
                device_id: None,
                activated_at: None,
                revoked_at: Some(at),
            },
        );
        for device_id in retired_devices {
            self.retired.insert(*device_id, key_id);
        }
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

    /// Binds an active key to a replacement PC. The old PC is retired and never used again.
    pub fn rebind(&mut self, key_id: KeyId, device_id: DeviceId, at: UtcMillis) -> Result<(), DomainError> {
        if self.retired.contains_key(&device_id)
            || self.holders.values().any(|holder| holder.device_id == Some(device_id) && holder.key_id != key_id)
        {
            return Err(DomainError::DeviceAlreadyBound);
        }
        let (status, current) = {
            let holder = self.holders.get(&key_id).ok_or(DomainError::UnknownReference)?;
            (holder.status, holder.device_id)
        };
        if status != KeyStatus::Active {
            return Err(DomainError::WrongKeyState);
        }
        if current == Some(device_id) {
            return Ok(());
        }
        if let Some(old) = current {
            self.retired.insert(old, key_id);
        }
        let holder = self.holder_mut(key_id)?;
        holder.device_id = Some(device_id);
        holder.activated_at = Some(at);
        Ok(())
    }

    /// Unbinds an active key from its PC and leaves the key issued. The package slot stays filled.
    pub fn release(&mut self, key_id: KeyId) -> Result<RotationRequired, DomainError> {
        let holder = self.holder_mut(key_id)?;
        if holder.status != KeyStatus::Active {
            return Err(DomainError::WrongKeyState);
        }
        if holder.role == Role::Authority {
            return Err(DomainError::AuthorityKeyRule);
        }
        let removed_device = holder.device_id.take();
        holder.status = KeyStatus::Issued;
        holder.activated_at = None;
        Ok(RotationRequired { key_id, removed_device })
    }

    /// Records that this PC was bound to a key, so it cannot be bound again.
    pub fn retire_device(&mut self, device_id: DeviceId, key_id: KeyId) {
        self.retired.insert(device_id, key_id);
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

    /// Whether a live key other than `key_id` already goes by the name `person`.
    pub fn holds_name(&self, person: &str, key_id: KeyId) -> bool {
        self.live().any(|holder| holder.person == person && holder.key_id != key_id)
    }

    /// Sets the organisation's own reference for a live key holder.
    pub fn rename(&mut self, key_id: KeyId, person: &str) -> Result<(), DomainError> {
        let person = person.trim();
        if person.is_empty() {
            return Err(DomainError::EmptyText);
        }
        if self.holds_name(person, key_id) {
            return Err(DomainError::PersonAlreadyHoldsKey);
        }
        let holder = self.holder_mut(key_id)?;
        if holder.status == KeyStatus::Revoked {
            return Err(DomainError::WrongKeyState);
        }
        person.clone_into(&mut holder.person);
        Ok(())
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
    fn c_01_a_recorded_revoked_key_uses_no_live_slot() {
        let mut ring = ring_with(Package::Core, 3);
        ring.record_revoked(key(9), "departed", Role::DepartmentLead, &[device(9)], at(4)).unwrap();
        assert_eq!(
            ring.holders().find(|holder| holder.key_id == key(9)).map(|holder| holder.status),
            Some(KeyStatus::Revoked)
        );
        assert!(ring.device_retired(device(9)));
        assert_eq!(
            ring.issue(key(10), "replacement", Role::DepartmentLead, Some(Department::Hse)),
            Err(DomainError::KeyLimitReached)
        );
        assert_eq!(ring.activate(key(2), device(9), at(5)), Err(DomainError::DeviceAlreadyBound));
    }

    #[test]
    fn c_02_one_key_per_person() {
        let mut ring = ring_with(Package::Core, 0);
        let second = ring.issue(key(9), " bid manager ", Role::DepartmentLead, Some(Department::Hse));
        assert_eq!(second, Err(DomainError::PersonAlreadyHoldsKey));
    }

    #[test]
    fn c_02_renaming_a_holder_keeps_one_key_per_person() {
        let mut ring = ring_with(Package::Core, 1);
        ring.rename(key(3), "  HSE lead  ").unwrap();
        assert_eq!(
            ring.holders().find(|holder| holder.key_id == key(3)).map(|holder| holder.person.as_str()),
            Some("HSE lead")
        );
        assert_eq!(ring.rename(key(3), "bid manager"), Err(DomainError::PersonAlreadyHoldsKey));
        assert_eq!(ring.rename(key(3), "   "), Err(DomainError::EmptyText));
        let _ = ring.revoke(key(3), at(1)).unwrap();
        assert_eq!(ring.rename(key(3), "Someone"), Err(DomainError::WrongKeyState));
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
        assert_eq!(ring.holders().find(|h| h.key_id == key(3)).and_then(|h| h.device_id), Some(device(4)));
    }

    #[test]
    fn uc_13_releasing_an_inactive_pc_leaves_the_key_issued() {
        let mut ring = ring_with(Package::Core, 3);
        ring.activate(key(3), device(3), at(1)).unwrap();
        let released = ring.release(key(3)).unwrap();
        assert_eq!(released.removed_device, Some(device(3)));
        assert_eq!(
            ring.holders().find(|holder| holder.key_id == key(3)).map(|holder| (holder.status, holder.device_id)),
            Some((KeyStatus::Issued, None))
        );
        assert_eq!(
            ring.issue(key(9), "replacement", Role::DepartmentLead, Some(Department::Hse)),
            Err(DomainError::KeyLimitReached)
        );
        ring.activate(key(3), device(4), at(2)).unwrap();
        assert_eq!(
            ring.holders().find(|holder| holder.key_id == key(3)).and_then(|holder| holder.device_id),
            Some(device(4))
        );
    }

    #[test]
    fn uc_16_rebinding_an_active_key_retires_the_old_pc() {
        let mut ring = ring_with(Package::Core, 1);
        ring.activate(key(3), device(3), at(1)).unwrap();
        ring.rebind(key(3), device(4), at(2)).unwrap();
        assert_eq!(ring.holders().find(|h| h.key_id == key(3)).and_then(|h| h.device_id), Some(device(4)));
        assert_eq!(ring.activate(key(2), device(3), at(3)), Err(DomainError::DeviceAlreadyBound));
        assert_eq!(ring.rebind(key(2), device(5), at(4)), Err(DomainError::WrongKeyState));
    }

    #[test]
    fn c_02_a_pc_is_registered_once_and_never_under_a_second_key() {
        let mut ring = ring_with(Package::Core, 2);
        ring.activate(key(3), device(3), at(1)).unwrap();
        let _ = ring.revoke(key(3), at(2)).unwrap();
        assert_eq!(ring.activate(key(4), device(3), at(3)), Err(DomainError::DeviceAlreadyBound));
    }

    #[test]
    fn fr_03_runs_the_bid_identifies_authority_and_bid_manager() {
        let actor = |role| Actor { key_id: key(1), device_id: device(1), role };
        assert!(actor(Role::Authority).runs_the_bid());
        assert!(actor(Role::BidManager).runs_the_bid());
        assert!(!actor(Role::DepartmentLead).runs_the_bid());
    }

    #[test]
    fn c_01_raise_package_only_upgrades_and_authority_can_issue_after_other_roles() {
        let mut ring = KeyRing::new(Package::Core);
        ring.issue(key(2), "bid manager", Role::BidManager, None).unwrap();
        ring.issue(key(1), "authority", Role::Authority, None).unwrap();
        assert_eq!(ring.package(), Package::Core);
        ring.raise_package(Package::Core);
        assert_eq!(ring.package(), Package::Core);
        ring.raise_package(Package::Extended);
        assert_eq!(ring.package(), Package::Extended);
        ring.raise_package(Package::Core);
        assert_eq!(ring.package(), Package::Extended);
    }

    #[test]
    fn suspend_resume_and_retire_device_enforce_key_and_device_state() {
        let mut ring = ring_with(Package::Core, 1);
        assert_eq!(ring.suspend(key(3)), Err(DomainError::WrongKeyState));
        assert_eq!(ring.resume(key(3)), Err(DomainError::WrongKeyState));
        ring.activate(key(3), device(3), at(1)).unwrap();
        assert_eq!(ring.resume(key(3)), Err(DomainError::WrongKeyState));
        ring.suspend(key(3)).unwrap();
        assert_eq!(ring.holders().find(|h| h.key_id == key(3)).map(|h| h.status), Some(KeyStatus::Suspended));
        assert_eq!(ring.suspend(key(3)), Err(DomainError::WrongKeyState));
        ring.resume(key(3)).unwrap();
        assert_eq!(ring.holders().find(|h| h.key_id == key(3)).map(|h| h.status), Some(KeyStatus::Active));

        assert!(!ring.device_retired(device(8)));
        ring.retire_device(device(8), key(3));
        assert!(ring.device_retired(device(8)));
        assert_eq!(ring.activate(key(2), device(8), at(2)), Err(DomainError::DeviceAlreadyBound));
    }

    #[test]
    fn uc_16_rebind_and_reassign_handle_same_holder_and_retired_or_taken_devices() {
        let mut ring = ring_with(Package::Core, 1);
        ring.activate(key(2), device(2), at(1)).unwrap();
        ring.activate(key(3), device(3), at(1)).unwrap();

        assert_eq!(ring.rebind(key(3), device(3), at(2)), Ok(()));
        assert!(!ring.device_retired(device(3)));
        assert_eq!(ring.rebind(key(3), device(2), at(2)), Err(DomainError::DeviceAlreadyBound));
        ring.retire_device(device(9), key(3));
        assert_eq!(ring.rebind(key(3), device(9), at(2)), Err(DomainError::DeviceAlreadyBound));

        assert_eq!(ring.reassign(key(3), "bid manager"), Err(DomainError::PersonAlreadyHoldsKey));
        let same = ring.reassign(key(3), "lead 0").unwrap();
        assert_eq!(same.removed_device, Some(device(3)));
        assert_eq!(
            ring.holders().find(|h| h.key_id == key(3)).map(|h| (h.status, h.person.as_str())),
            Some((KeyStatus::Issued, "lead 0"))
        );
    }
}
