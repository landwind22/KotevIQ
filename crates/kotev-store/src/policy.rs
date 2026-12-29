//! `LocalPolicy`: the organisation policy as this PC holds it, and the per-section publish
//! setting (FR-86).

use kotev_app::ports::{LocalPolicy, PortError, PortErrorKind, PortResult};
use kotev_domain::audit::AuditEntry;
use kotev_domain::ids::{DeviceId, SectionId};
use kotev_domain::names::{ClientNames, OrganisationNames};
use kotev_domain::policy::OrgPolicy;
use rusqlite::{OptionalExtension, TransactionBehavior};

use crate::{Store, audit, db, encoding_error};

/// The Authority's switch for the "With authority" status (FR-87), as one signed file states it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatusSwitch {
    pub signer: DeviceId,
    /// Grows with each change that one signer makes.
    pub serial: u32,
    pub visible: bool,
}

/// The organisation's names (FR-106) and those of other clients (FR-34, FR-16), as one signed file states them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedNames {
    pub signer: DeviceId,
    /// Grows with each change that one signer makes.
    pub serial: u32,
    pub names: OrganisationNames,
    /// A text that holds one of these says something about somebody else.
    pub clients: ClientNames,
}

impl SignedNames {
    /// Both lists as the store keeps them.
    fn lists(&self) -> PortResult<[String; 2]> {
        let names = serde_json::to_string(&self.names).map_err(|_| encoding_error())?;
        Ok([names, serde_json::to_string(&self.clients).map_err(|_| encoding_error())?])
    }
}

const NO_NUMBER_LEFT: PortError = PortError::new(PortErrorKind::Invalid, "the names have no number left");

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

    /// Remembers `signed` from the shared folder, unless this PC holds the same or newer names from the same signer,
    /// or names that have yet to reach the folder.
    pub fn accept_organisation_names(&self, signed: &SignedNames) -> PortResult<()> {
        let [names, clients] = signed.lists()?;
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO organisation_names (id, signer_device_id, serial, names, clients)
                 VALUES (1, ?1, ?2, ?3, ?4)
                 ON CONFLICT (id) DO UPDATE
                 SET signer_device_id = excluded.signer_device_id, serial = excluded.serial, names = excluded.names,
                     clients = excluded.clients, is_waiting = 0
                 WHERE signer_device_id <> excluded.signer_device_id OR (serial < excluded.serial AND NOT is_waiting)",
                rusqlite::params![signed.signer.to_string(), signed.serial, names, clients],
            )
            .map_err(db("save the organisation's names"))?;
            Ok(())
        })
    }

    /// Remembers names that the Authority entered on this PC, together with the audit entry of the change. They wait
    /// until the shared folder holds them. Their number is the one offered, or the next one when this signer used
    /// that already.
    pub fn enter_organisation_names(&self, signed: &SignedNames, change: AuditEntry) -> PortResult<()> {
        let [names, clients] = signed.lists()?;
        self.with_conn(|conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(db("begin a change"))?;
            let changed = tx
                .execute(
                    "INSERT INTO organisation_names (id, signer_device_id, serial, names, is_waiting, clients)
                     VALUES (1, ?1, ?2, ?3, 1, ?5)
                     ON CONFLICT (id) DO UPDATE
                     SET serial = CASE WHEN signer_device_id = excluded.signer_device_id
                                       THEN MAX(excluded.serial, serial + 1) ELSE excluded.serial END,
                         signer_device_id = excluded.signer_device_id, names = excluded.names,
                         clients = excluded.clients, is_waiting = 1
                     WHERE signer_device_id <> excluded.signer_device_id OR serial < ?4",
                    rusqlite::params![signed.signer.to_string(), signed.serial, names, u32::MAX, clients],
                )
                .map_err(db("save the entered names"))?;
            if changed == 0 {
                return Err(NO_NUMBER_LEFT);
            }
            audit::append(&tx, self.digest.as_ref(), change)?;
            tx.commit().map_err(db("commit the entered names"))
        })
    }

    /// Gives names that wait a number above `serial`, which the other PCs have seen already.
    pub fn number_waiting_names_above(&self, serial: u32) -> PortResult<()> {
        let next = serial.checked_add(1).ok_or(NO_NUMBER_LEFT)?;
        self.with_conn(|conn| {
            conn.execute("UPDATE organisation_names SET serial = ?1 WHERE is_waiting AND serial < ?1", [next])
                .map_err(db("number the entered names"))?;
            Ok(())
        })
    }

    /// The shared folder holds `signed`.
    pub fn organisation_names_arrived(&self, signed: &SignedNames) -> PortResult<()> {
        let [names, clients] = signed.lists()?;
        self.with_conn(|conn| {
            conn.execute(
                "UPDATE organisation_names SET is_waiting = 0 WHERE serial = ?1 AND names = ?2 AND clients = ?3",
                rusqlite::params![signed.serial, names, clients],
            )
            .map_err(db("note that the names arrived"))?;
            Ok(())
        })
    }

    /// The organisation's names that this PC accepted last. Whoever signed them, they hold until others arrive.
    pub fn organisation_names(&self) -> PortResult<Option<SignedNames>> {
        const CORRUPT: PortError = PortError::new(PortErrorKind::Corrupt, "the organisation's names");
        let row = self.with_read_conn(|conn| {
            let sql = "SELECT signer_device_id, serial, names, clients FROM organisation_names WHERE id = 1";
            conn.query_row(sql, [], |row| {
                Ok((row.get::<_, String>(0)?, row.get(1)?, row.get::<_, String>(2)?, row.get::<_, String>(3)?))
            })
            .optional()
            .map_err(db("read the organisation's names"))
        })?;
        row.map(|(signer, serial, names, clients)| {
            Ok(SignedNames {
                signer: signer.parse().map_err(|_| CORRUPT)?,
                serial,
                names: serde_json::from_str(&names).map_err(|_| CORRUPT)?,
                clients: serde_json::from_str(&clients).map_err(|_| CORRUPT)?,
            })
        })
        .transpose()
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
