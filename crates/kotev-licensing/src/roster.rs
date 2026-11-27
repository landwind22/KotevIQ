//! The roster port, served from the organisation's key ring.

use std::sync::RwLock;

use kotev_app::ports::{PortError, PortErrorKind, PortResult, RosterSource};
use kotev_domain::ids::WorkpackId;
use kotev_domain::org::{KeyRing, Roster};

use crate::licence::VerifiedLicence;

/// The key ring was built for a package other than the one the licence grants (C-01).
pub const PACKAGE_MISMATCH: PortError =
    PortError::new(PortErrorKind::Denied, "key ring package differs from the licence");
/// The key ring cannot be read now.
pub const ROSTER_UNAVAILABLE: PortError = PortError::new(PortErrorKind::Unavailable, "key ring");

/// An organisation's key ring, held for the life of the app.
///
/// Every Work Pack of an organisation has the same roster: every PC a key was ever bound
/// to, so that what a since-removed PC wrote still replays. The ring's own rules cap the
/// number of keys at its package (C-01), and the constructor makes sure that package is the
/// one the vendor signed. A PC that syncs serves its roster from the Authority's signed
/// directory instead (`kotev_sync::OrgDirectory`), which lists the same devices.
#[derive(Debug)]
pub struct KeyRingRoster(RwLock<KeyRing>);

impl KeyRingRoster {
    /// Refuses a key ring whose package is not the licensed one, so a key ring edited on
    /// disk cannot raise its own key limit.
    pub fn new(ring: KeyRing, licence: &VerifiedLicence) -> PortResult<Self> {
        if ring.package() == licence.licence().package { Ok(Self(RwLock::new(ring))) } else { Err(PACKAGE_MISMATCH) }
    }

    /// Runs one change on the key ring, such as `issue`, `activate` or `revoke`, and
    /// returns what the change returned. The next `roster` call sees the result.
    pub fn edit<T>(&self, change: impl FnOnce(&mut KeyRing) -> T) -> PortResult<T> {
        self.0.write().map(|mut ring| change(&mut ring)).map_err(|_| ROSTER_UNAVAILABLE)
    }
}

impl RosterSource for KeyRingRoster {
    fn roster(&self, _workpack_id: WorkpackId) -> PortResult<Roster> {
        self.0.read().map(|ring| ring.roster()).map_err(|_| ROSTER_UNAVAILABLE)
    }
}
