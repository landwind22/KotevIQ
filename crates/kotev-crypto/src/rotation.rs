//! Key epochs. When a key holder leaves or a PC is lost, the tender gets a new content key
//! that is shared only with the devices that remain (UC-13, UC-16, handler E-07).
//!
//! A rotation has two parts. The `KeyEpochRotated` event names the devices that leave. On the
//! sequencer's spine it keeps exactly what is in its past of each. It is
//! sealed under the old epoch, so every PC that could read the tender so far receives it,
//! the removed ones included. The new key travels in key grants ([`crate::grant`]) to the
//! active devices of the signed directory and to the recovery slot. A removed PC is inactive
//! in that directory, gets no grant, and so cannot read anything written from the new epoch
//! on. Rotation does not take back what that PC already holds.

use std::collections::BTreeSet;

use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use kotev_domain::event::KeyEpochRotated;
use kotev_domain::ids::DeviceId;

use crate::content_key::{ContentKey, ContentKeyId};
use crate::directory::{DeviceStatus, VerifiedDirectory};
use crate::entropy::Entropy;

/// A device to remove is still active in the signed directory, so it would be granted the
/// new key. Sign a directory that lists it as inactive first.
pub const REMOVED_DEVICE_ACTIVE: PortError =
    PortError::new(PortErrorKind::Invalid, "rotation removes a device the directory lists as active");
/// A device to remove was never registered.
pub const REMOVED_DEVICE_UNKNOWN: PortError =
    PortError::new(PortErrorKind::Invalid, "rotation removes a device the directory does not list");
/// The epoch counter is exhausted.
pub const EPOCH_EXHAUSTED: PortError = PortError::new(PortErrorKind::Invalid, "rotation epoch exhausted");
/// The new epoch is not above the one being left.
pub const EPOCH_NOT_ABOVE: PortError =
    PortError::new(PortErrorKind::Invalid, "rotation epoch not above the current one");

/// The result of a rotation on the Authority's PC.
#[derive(Debug)]
pub struct Rotation {
    /// The key of the new epoch, to store in this PC's vault and grant with
    /// [`crate::grant::issue_to_all`].
    pub next_key: ContentKey,
    /// The event body to publish, sealed under the current epoch.
    pub event: KeyEpochRotated,
}

/// Makes a fresh key for `new_epoch` and the event that removes `removed`.
///
/// `current` is the key of the epoch being left; `new_epoch` is above it, and the caller picks
/// one no key anyone holds was made for. Every removed device must already be inactive in
/// `directory`, because the grants of the new key go to its active devices.
pub fn rotate(
    current: &ContentKey,
    new_epoch: u32,
    directory: &VerifiedDirectory,
    removed: BTreeSet<DeviceId>,
    entropy: &dyn Entropy,
) -> PortResult<Rotation> {
    for device_id in &removed {
        match directory.entries().iter().find(|entry| entry.device.device_id == *device_id).map(|entry| entry.status) {
            Some(DeviceStatus::Inactive) => {}
            Some(DeviceStatus::Active) => return Err(REMOVED_DEVICE_ACTIVE),
            None => return Err(REMOVED_DEVICE_UNKNOWN),
        }
    }
    let ContentKeyId { workpack_id, epoch } = current.id();
    if new_epoch <= epoch {
        return Err(EPOCH_NOT_ABOVE);
    }
    let next_key = ContentKey::generate(ContentKeyId { workpack_id, epoch: new_epoch }, entropy)?;
    Ok(Rotation { next_key, event: KeyEpochRotated { new_epoch, removed } })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use kotev_app::ports::EventNames as _;
    use kotev_domain::event::{Draft, EventBody, EventPayload, TenderSubmitted};
    use kotev_domain::ids::WorkpackId;
    use kotev_domain::org::Role;
    use kotev_testkit::World;
    use kotev_testkit::fixtures::id;

    use super::*;
    use crate::device::DeviceIdentity;
    use crate::directory::{self, Directory, DirectoryEntry};
    use crate::entropy::SeededEntropy;
    use crate::envelope;
    use crate::names::Sha256Names;
    use crate::recovery::RecoveryKey;
    use crate::vault::{KeyVault as _, MemoryKeyVault};

    const WP: WorkpackId = WorkpackId::from_bytes([50; 32]);

    /// A directory with the Authority on PC 101, a lead whose PC 103 was replaced, and the
    /// successor's PC 104.
    fn handed_over(entropy: &SeededEntropy) -> (DeviceIdentity, VerifiedDirectory) {
        let authority = DeviceIdentity::generate(id(101), entropy).unwrap();
        let entry = |device: u64, key: u64, role, status| DirectoryEntry {
            device: DeviceIdentity::generate(id(device), entropy).unwrap().public().unwrap(),
            key_id: id(key),
            role,
            status,
        };
        let listed = Directory {
            org_id: id(71),
            serial: 2,
            recovery_public: RecoveryKey::generate(entropy).unwrap().public().unwrap(),
            recovery_change: None,
            earlier_recovery_changes: Vec::new(),
            earlier_attested: None,
            devices: vec![
                DirectoryEntry {
                    device: authority.public().unwrap(),
                    ..entry(101, 1, Role::Authority, DeviceStatus::Active)
                },
                entry(103, 3, Role::DepartmentLead, DeviceStatus::Inactive),
                entry(104, 3, Role::DepartmentLead, DeviceStatus::Active),
            ],
        };
        let signed = directory::sign(&listed, &authority, kotev_domain::org::Package::Core).unwrap();
        let verified = directory::verify(&signed, &authority.public().unwrap().ed25519_public, 0).unwrap();
        (authority, verified)
    }

    #[test]
    fn uc_16_a_rotation_names_the_removed_pcs_and_starts_the_next_epoch_with_a_new_key() {
        let entropy = SeededEntropy::new(72);
        let (_, directory) = handed_over(&entropy);
        let current = ContentKey::first(WP, &entropy).unwrap();

        let rotation = rotate(&current, 2, &directory, BTreeSet::from([id(103)]), &entropy).unwrap();

        assert_eq!(rotation.event, KeyEpochRotated { new_epoch: 2, removed: BTreeSet::from([id(103)]) });
        assert_eq!(rotation.next_key.id(), ContentKeyId { workpack_id: WP, epoch: 2 });
        assert!(!rotation.next_key.same_as(&ContentKey::from_secret(rotation.next_key.id(), current.secret())));
    }

    #[test]
    fn e_07_a_rotation_cannot_remove_a_pc_that_would_still_be_granted_the_new_key() {
        let entropy = SeededEntropy::new(73);
        let (_, directory) = handed_over(&entropy);
        let current = ContentKey::first(WP, &entropy).unwrap();
        let refusal = |device: u64| rotate(&current, 2, &directory, BTreeSet::from([id(device)]), &entropy).map(|_| ());

        assert_eq!(refusal(104), Err(REMOVED_DEVICE_ACTIVE), "the successor's PC is active");
        assert_eq!(refusal(999), Err(REMOVED_DEVICE_UNKNOWN));
        assert_eq!(refusal(103), Ok(()));
    }

    #[test]
    fn uc_13_the_old_key_does_not_open_the_new_epoch_even_when_relabelled_as_the_new_key() {
        let mut world = World::with_names(Arc::new(Sha256Names));
        world.create_tender();
        let first = world.events[0].clone();
        // An event of the next epoch, named for it as its author would.
        let event = Sha256Names.name(Draft {
            workpack_id: first.meta.workpack_id,
            key_epoch: 2,
            device_id: first.meta.device_id,
            payload: EventPayload { body: EventBody::TenderSubmitted(TenderSubmitted {}), ..first.payload },
        });

        let entropy = SeededEntropy::new(70);
        let (_, directory) = handed_over(&entropy);
        let author = DeviceIdentity::generate(event.meta.device_id, &entropy).unwrap();
        let devices = [DirectoryEntry {
            device: author.public().unwrap(),
            key_id: world.bid_manager,
            role: Role::BidManager,
            status: DeviceStatus::Active,
        }];
        let old_key = ContentKey::first(world.workpack_id, &entropy).unwrap();
        let rotation = rotate(&old_key, 2, &directory, BTreeSet::new(), &entropy).unwrap();
        let sealed = envelope::seal(&event, &rotation.next_key, &author, &entropy).unwrap();

        // The removed PC still holds the old key, and files it under the new epoch.
        let removed_vault = MemoryKeyVault::new();
        removed_vault.store(&ContentKey::from_secret(rotation.next_key.id(), old_key.secret())).unwrap();

        assert_eq!(
            envelope::open(&sealed, world.workpack_id, event.meta.event_id, &devices[..], &removed_vault),
            Err(envelope::BAD_CIPHERTEXT)
        );
    }

    #[test]
    fn a_rotation_never_names_an_epoch_at_or_below_the_one_it_leaves() {
        let entropy = SeededEntropy::new(71);
        let (_, directory) = handed_over(&entropy);
        let last = ContentKey::from_secret(ContentKeyId { workpack_id: WP, epoch: u32::MAX }, &[1; 32]);
        assert_eq!(rotate(&last, u32::MAX, &directory, BTreeSet::new(), &entropy).map(|_| ()), Err(EPOCH_NOT_ABOVE));
        let current = ContentKey::first(WP, &entropy).unwrap();
        let skipped = rotate(&current, 3, &directory, BTreeSet::new(), &entropy).unwrap();
        assert_eq!(skipped.next_key.id().epoch, 3, "an epoch a take-over cut is skipped");
    }
}
