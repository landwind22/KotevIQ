//! Moves a Work Pack's ciphertext between PCs: sealed events, section files, key grants and
//! the signed device directory.
//!
//! - [`folder::FolderTransport`] is the Phase 2 Work Pack, a folder the organisation chooses.
//! - [`hosted`] is the Phase 3 hosted API. Its client needs the `hosted` feature.
//! - [`directory::OrgDirectory`] is this PC's pinned Authority key and its device directory.
//! - [`round::WorkPackSync`] drains the outbox to a transport, pulls what other PCs wrote,
//!   and holds the operations that create, rotate and destroy a tender's keys.
//!
//! Nothing readable passes through this crate: events leave sealed by `kotev_crypto::envelope`,
//! and section files leave as the bytes `kotev_crypto::object::seal_object` made. Everything
//! fetched is checked before it is decrypted or stored.

pub mod directory;
pub mod folder;
pub mod hosted;
pub mod round;

use kotev_app::ports::{ObjectKind, ObjectName};
use kotev_crypto::directory::MAX_DIRECTORY_BYTES;
use kotev_crypto::envelope::MAX_ENVELOPE_BYTES;
use kotev_crypto::grant::MAX_GRANT_BYTES;
use kotev_crypto::object::MAX_OBJECT_BYTES;
use kotev_crypto::team_objects::{
    MAX_ALERT_ADDRESS_BYTES, MAX_DECISION_TRAIL_BYTES, MAX_OFFERS_BYTES, MAX_REMINDER_ATTEMPTS_BYTES,
    MAX_STANDBY_DELIVERY_BYTES, MAX_STANDBY_PC_BYTES,
};

pub use directory::OrgDirectory;
pub use folder::FolderTransport;
pub use kotev_app::ports::SectionFiles;
pub use round::{PullReport, PushReport, Recovered, WorkPackSync, work_pack_unreachable};

/// The most bytes a transport reads or writes for one object, by what its name says it is.
pub(crate) fn max_bytes(name: &ObjectName) -> usize {
    match name.kind() {
        Some(ObjectKind::SectionVersion(_)) => MAX_OBJECT_BYTES,
        Some(ObjectKind::KeyGrant { .. } | ObjectKind::RecoveryGrant { .. }) => MAX_GRANT_BYTES,
        Some(ObjectKind::Directory { .. }) => MAX_DIRECTORY_BYTES,
        Some(ObjectKind::Offers { .. }) => MAX_OFFERS_BYTES,
        Some(ObjectKind::AlertAddress { .. }) => MAX_ALERT_ADDRESS_BYTES,
        Some(ObjectKind::StandbyPc { .. }) => MAX_STANDBY_PC_BYTES,
        Some(ObjectKind::StandbyDelivery { .. }) => MAX_STANDBY_DELIVERY_BYTES,
        Some(ObjectKind::ReminderAttempts { .. }) => MAX_REMINDER_ATTEMPTS_BYTES,
        Some(ObjectKind::DecisionTrail { .. }) => MAX_DECISION_TRAIL_BYTES,
        Some(ObjectKind::Event(_)) | None => MAX_ENVELOPE_BYTES,
    }
}
