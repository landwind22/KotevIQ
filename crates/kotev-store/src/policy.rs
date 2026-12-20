//! `LocalPolicy`: the organisation policy as this PC holds it, and the per-section publish
//! setting (FR-86).

use kotev_app::ports::{LocalPolicy, PortError, PortErrorKind, PortResult};
use kotev_domain::ids::SectionId;
use kotev_domain::policy::OrgPolicy;
use rusqlite::OptionalExtension;

use crate::{Store, db, encoding_error};

impl Store {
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
