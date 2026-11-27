//! The Work Pack ID is bound to the PC that creates the Work Pack.
//!
//! Any key holder may open a tender, and every key holder holds the tender's first key. So
//! nothing in the encrypted stream could stop a second key holder from writing a creation
//! event of its own for a Work Pack that exists, with a clock value that sorts first. The
//! binding is in the ID instead. A Work Pack ID is a `UUIDv7`-shaped value: its timestamp is
//! the creation time, and its other 74 bits are the start of a SHA-256 over the creating
//! device's ID, the nonce in `TenderCreated` and that timestamp. [`crate::envelope::open`]
//! refuses a creation event whose Work Pack ID is not the one its signing device derives, and
//! [`crate::grant::may_grant`] takes the first key from that device.
//!
//! # The limit of this binding
//!
//! A `UUIDv7` leaves 74 bits for the digest. Another device needs a nonce whose digest matches
//! those bits for one given Work Pack, which is a second-preimage search of about 2^74 hashes.

use kotev_app::ports::PortResult;
use kotev_domain::ids::{CreationNonce, DeviceId, Uuid7, WorkpackId};
use kotev_domain::time::UtcMillis;

use crate::digest::sha256;
use crate::entropy::Entropy;
use crate::framing::Framed;

const DOMAIN: &str = "KotevIQ/work-pack-id/v1";
/// A `UUIDv7` carries 48 bits of time.
const TIME_MASK: u64 = 0xffff_ffff_ffff;

/// A fresh nonce for a new tender's `TenderCreated`.
pub fn new_nonce(entropy: &dyn Entropy) -> PortResult<CreationNonce> {
    let mut bytes = [0u8; 16];
    entropy.fill(&mut bytes)?;
    Ok(CreationNonce::from_bytes(bytes))
}

/// The ID of the Work Pack that `device_id` creates at `created_at` with `nonce`.
pub fn workpack_id(device_id: DeviceId, nonce: &CreationNonce, created_at: UtcMillis) -> WorkpackId {
    derive(device_id, nonce, u64::try_from(created_at.get()).unwrap_or(0))
}

/// Whether `workpack_id` is the ID `device_id` derives with `nonce`. The creation time is
/// read from the ID itself, so no clock takes part in the check.
pub fn created_by(workpack_id: WorkpackId, device_id: DeviceId, nonce: &CreationNonce) -> bool {
    let id = workpack_id.get().get().into_bytes();
    let unix_ms = u64::from_be_bytes([0, 0, id[0], id[1], id[2], id[3], id[4], id[5]]);
    derive(device_id, nonce, unix_ms) == workpack_id
}

fn derive(device_id: DeviceId, nonce: &CreationNonce, unix_ms: u64) -> WorkpackId {
    let unix_ms = unix_ms & TIME_MASK;
    let framed = Framed::new(DOMAIN, &[&device_id.get().get().into_bytes(), &nonce.to_bytes(), &unix_ms.to_be_bytes()]);
    let digest = sha256(framed.as_bytes());
    let mut rest = [0u8; 10];
    rest.copy_from_slice(&digest[..10]);
    Uuid7::from_parts(unix_ms, &rest).into()
}

#[cfg(test)]
mod tests {
    use kotev_testkit::World;
    use kotev_testkit::fixtures::{id, ts};

    use super::*;
    use crate::entropy::SeededEntropy;

    fn nonce(n: u8) -> CreationNonce {
        CreationNonce::from_bytes([n; 16])
    }

    #[test]
    fn c_a_work_pack_id_is_a_uuid_v7_of_the_creation_time_that_only_its_creator_derives() {
        let created_at = ts("2027-01-10T09:00:00Z");
        let derived = workpack_id(id(102), &nonce(7), created_at);

        assert_eq!(derived.get().get().get_version_num(), 7);
        assert_eq!(
            derived.to_string()[..13],
            WorkpackId::from(Uuid7::from_parts(1_799_571_600_000, &[0; 10])).to_string()[..13]
        );
        assert!(created_by(derived, id(102), &nonce(7)));
        assert!(!created_by(derived, id(104), &nonce(7)), "another PC");
        assert!(!created_by(derived, id(102), &nonce(8)), "another nonce");
        assert_ne!(workpack_id(id(102), &nonce(7), ts("2027-01-10T09:00:00.001Z")), derived, "another moment");
        assert!(!created_by(id(50), id(102), &nonce(7)), "an ID that was not derived");
    }

    #[test]
    fn c_the_derivation_is_this_fixed_value_on_every_pc() {
        let derived = workpack_id(id(102), &nonce(7), ts("2027-01-10T09:00:00Z"));
        assert_eq!(derived.to_string(), "01a2fed3-7280-71f3-88a8-dbebdbc307b9");
    }

    #[test]
    fn c_the_scripted_world_runs_in_the_work_pack_its_bid_manager_pc_creates() {
        let world = World::new();
        let creator = world.device(world.bid_manager);
        assert_eq!(world.workpack_id, workpack_id(creator, &World::creation_nonce(), world.now));
    }

    #[test]
    fn a_new_nonce_is_drawn_from_the_entropy_source() {
        let entropy = SeededEntropy::new(5);
        assert_ne!(new_nonce(&entropy).unwrap(), new_nonce(&entropy).unwrap());
    }
}
