//! `LocalPolicy`: the organisation policy as this PC holds it, and the per-section publish
//! setting (FR-86).

use kotev_app::ports::{LocalPolicy, PortError, PortErrorKind, PortResult};
use kotev_domain::ids::{DeviceId, SectionId};
use kotev_domain::policy::OrgPolicy;
use rusqlite::OptionalExtension;

use crate::{Store, db, encoding_error};

/// The Authority's switch for the "With authority" status (FR-87), as one signed file states it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatusSwitch {
    pub signer: DeviceId,
    /// Grows with each change that one signer makes.
    pub serial: u32,
    pub visible: bool,
}

impl Store {
    /// Remembers `switch`, unless this PC holds a newer one from the same signer.
    pub fn accept_status_switch(&self, switch: &StatusSwitch) -> PortResult<()> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO status_switch (id, signer_device_id, serial, visible) VALUES (1, ?1, ?2, ?3)
                 ON CONFLICT (id) DO UPDATE
                 SET signer_device_id = excluded.signer_device_id, serial = excluded.serial, visible = excluded.visible
                 WHERE signer_device_id <> excluded.signer_device_id OR serial < excluded.serial",
                rusqlite::params![switch.signer.to_string(), switch.serial, switch.visible],
            )
            .map_err(db("save the status switch"))?;
            Ok(())
        })
    }

    /// The newest switch from `signer` that this PC accepted.
    pub fn status_switch(&self, signer: DeviceId) -> PortResult<Option<StatusSwitch>> {
        self.with_read_conn(|conn| {
            conn.query_row(
                "SELECT serial, visible FROM status_switch WHERE signer_device_id = ?1",
                [signer.to_string()],
                |row| Ok(StatusSwitch { signer, serial: row.get(0)?, visible: row.get(1)? }),
            )
            .optional()
            .map_err(db("read the status switch"))
        })
    }

    /// Replaces the organisation policy this PC holds.
    pub fn set_org_policy(&self, policy: &OrgPolicy) -> PortResult<()> {
        let json = serde_json::to_string(policy).map_err(|_| encoding_error())?;
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO org_policy (id, policy) VALUES (1, ?1) ON CONFLICT (id) DO UPDATE SET policy = excluded.policy",
                [json],
            )
            .map_err(db("save the organisation policy"))?;
            Ok(())
        })
    }

    /// The owner's choice for one section. A section is private until marked publishable.
    pub fn set_section_publishable(&self, section_id: SectionId, publishable: bool) -> PortResult<()> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO section_publish (section_id, publishable) VALUES (?1, ?2)
                 ON CONFLICT (section_id) DO UPDATE SET publishable = excluded.publishable",
                rusqlite::params![section_id.to_string(), publishable],
            )
            .map_err(db("save a publish setting"))?;
            Ok(())
        })
    }
}

impl LocalPolicy for Store {
    /// The saved policy, or the default (Mode B off, SMS off) before one is saved.
    fn org_policy(&self) -> PortResult<OrgPolicy> {
        self.with_conn(|conn| {
            let json: Option<String> = conn
                .query_row("SELECT policy FROM org_policy WHERE id = 1", [], |row| row.get(0))
                .optional()
                .map_err(db("read the organisation policy"))?;
            json.map_or_else(
                || Ok(OrgPolicy::default()),
                |json| {
                    serde_json::from_str(&json).map_err(|_| {
                        PortError::new(PortErrorKind::Corrupt, "the saved organisation policy does not parse")
                    })
                },
            )
        })
    }

    fn section_publishable(&self, section_id: SectionId) -> PortResult<bool> {
        self.with_conn(|conn| {
            let publishable: Option<bool> = conn
                .query_row(
                    "SELECT publishable FROM section_publish WHERE section_id = ?1",
                    [section_id.to_string()],
                    |row| row.get(0),
                )
                .optional()
                .map_err(db("read a publish setting"))?;
            Ok(publishable.unwrap_or(false))
        })
    }
}
