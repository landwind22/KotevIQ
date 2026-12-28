//! Pilot persistence: `ExternalSendLog` (C-13/FR-72), Success Log & lifecycle timestamps
//! (FR-50/FR-98), local Heritage folder rules (FR-10), in-app alerts (N-01..N-20), and
//! useful/forgotten document ratings (FR-105). All tables are strictly local and never synced.

use std::collections::{BTreeMap, BTreeSet};

use kotev_app::ports::{ExternalSendLog, ExternalSendRecord, PortError, PortErrorKind, PortResult};
use kotev_domain::ids::{KeyId, Uuid7, WorkpackId};
use kotev_domain::time::UtcMillis;
use rusqlite::{OptionalExtension, params};

use crate::{Store, db};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TenderOutcome {
    Won,
    Lost,
    Withdrawn,
    NoBid,
}

impl TenderOutcome {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Won => "won",
            Self::Lost => "lost",
            Self::Withdrawn => "withdrawn",
            Self::NoBid => "no_bid",
        }
    }

    pub fn parse(value: &str) -> PortResult<Self> {
        match value {
            "won" => Ok(Self::Won),
            "lost" => Ok(Self::Lost),
            "withdrawn" => Ok(Self::Withdrawn),
            "no_bid" => Ok(Self::NoBid),
            _ => Err(PortError::new(PortErrorKind::Corrupt, "unknown tender outcome")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuccessLogEntry {
    pub tender_id: WorkpackId,
    pub title: String,
    pub outcome: TenderOutcome,
    pub score_bps: Option<u16>,
    pub debrief: String,
    pub pack_loaded_at: Option<UtcMillis>,
    pub first_draft_at: Option<UtcMillis>,
    pub go_reached_at: Option<UtcMillis>,
    pub approved_at: Option<UtcMillis>,
    pub submitted_at: Option<UtcMillis>,
    pub baseline_hours: u32,
    pub actual_hours: u32,
    pub recorded_at: UtcMillis,
    pub buyer: Option<String>,
    pub jurisdiction: Option<String>,
    pub contract_value_band: Option<String>,
    pub currency: Option<String>,
    pub loss_reason_code: Option<String>,
    pub addendum_count: u32,
    pub deadline_revision_count: u32,
    pub override_count: u32,
    pub gate_blocks_at_submit: u32,
    pub dept_scores_json: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InAppAlert {
    pub alert_id: Uuid7,
    pub tender_id: Option<WorkpackId>,
    pub code: String,
    pub recipient_key: Option<KeyId>,
    pub summary: String,
    pub created_at: UtcMillis,
    pub acknowledged_at: Option<UtcMillis>,
    pub dedupe_key: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderRuleKind {
    Allow,
    Exclude,
}

impl FolderRuleKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Exclude => "exclude",
        }
    }

    pub fn parse(value: &str) -> PortResult<Self> {
        match value {
            "allow" => Ok(Self::Allow),
            "exclude" => Ok(Self::Exclude),
            _ => Err(PortError::new(PortErrorKind::Corrupt, "unknown heritage folder rule")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeritageFolderRule {
    pub folder_id: Option<String>,
    pub folder_path: String,
    pub rule: FolderRuleKind,
    pub updated_at: UtcMillis,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredReleaseFile {
    pub tender_id: WorkpackId,
    pub round: u32,
    pub format: String,
    pub filename: String,
    pub sha256: String,
    pub content: Vec<u8>,
    pub created_at: UtcMillis,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredNotificationAddress {
    pub recipient_key: KeyId,
    pub email: Option<String>,
    pub push_endpoint: Option<String>,
    pub sms_number: Option<String>,
    pub time_zone: String,
    pub bid_manager: bool,
    pub updated_at: UtcMillis,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewMatchRating<'a> {
    pub rating_id: Uuid7,
    pub tender_id: WorkpackId,
    pub department: &'a str,
    pub file_id: &'a str,
    pub useful: bool,
    pub forgotten: bool,
    pub at: UtcMillis,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredMatchRating {
    pub department: String,
    pub total: u32,
    pub useful: u32,
    pub forgotten: u32,
}

impl ExternalSendLog for Store {
    fn append(&self, record: ExternalSendRecord) -> PortResult<()> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO external_send_log
                    (send_id, tender_id, provider, excerpt_hash, redactions, confirmed_by, sent_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    record.send_id.to_string(),
                    record.tender_id.to_string(),
                    record.provider,
                    record.excerpt_hash.as_str(),
                    i64::from(record.redactions),
                    record.confirmed_by.to_string(),
                    record.sent_at.get(),
                ],
            )
            .map_err(db("record an external send"))?;
            Ok(())
        })
    }
}

impl Store {
    /// Counts recorded Mode B external sends (excerpt hashes only, never excerpts; C-13).
    pub fn external_send_count(&self) -> PortResult<u64> {
        self.with_read_conn(|conn| {
            let count: i64 = conn
                .query_row("SELECT count(*) FROM external_send_log", [], |row| row.get(0))
                .map_err(db("count external sends"))?;
            u64::try_from(count).map_err(|_| PortError::new(PortErrorKind::Corrupt, "negative send count"))
        })
    }

    /// Saves or updates a Success Log archive entry (FR-50, FR-98). Survives tender shred.
    pub fn record_success_log(&self, entry: &SuccessLogEntry) -> PortResult<()> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO success_log (
                    tender_id, title, outcome, score_bps, debrief,
                    pack_loaded_at, first_draft_at, go_reached_at, approved_at, submitted_at,
                    baseline_hours, actual_hours, recorded_at,
                    buyer, jurisdiction, contract_value_band, currency, loss_reason_code,
                    addendum_count, deadline_revision_count, override_count, gate_blocks_at_submit, dept_scores_json
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23)
                 ON CONFLICT (tender_id) DO UPDATE SET
                    title = excluded.title,
                    outcome = excluded.outcome,
                    score_bps = excluded.score_bps,
                    debrief = excluded.debrief,
                    pack_loaded_at = COALESCE(excluded.pack_loaded_at, success_log.pack_loaded_at),
                    first_draft_at = COALESCE(excluded.first_draft_at, success_log.first_draft_at),
                    go_reached_at = COALESCE(excluded.go_reached_at, success_log.go_reached_at),
                    approved_at = COALESCE(excluded.approved_at, success_log.approved_at),
                    submitted_at = COALESCE(excluded.submitted_at, success_log.submitted_at),
                    baseline_hours = excluded.baseline_hours,
                    actual_hours = excluded.actual_hours,
                    recorded_at = excluded.recorded_at,
                    buyer = COALESCE(excluded.buyer, success_log.buyer),
                    jurisdiction = COALESCE(excluded.jurisdiction, success_log.jurisdiction),
                    contract_value_band = COALESCE(excluded.contract_value_band, success_log.contract_value_band),
                    currency = COALESCE(excluded.currency, success_log.currency),
                    loss_reason_code = COALESCE(excluded.loss_reason_code, success_log.loss_reason_code),
                    addendum_count = excluded.addendum_count,
                    deadline_revision_count = excluded.deadline_revision_count,
                    override_count = excluded.override_count,
                    gate_blocks_at_submit = excluded.gate_blocks_at_submit,
                    dept_scores_json = COALESCE(excluded.dept_scores_json, success_log.dept_scores_json)",
                params![
                    entry.tender_id.to_string(),
                    entry.title,
                    entry.outcome.as_str(),
                    entry.score_bps.map(i64::from),
                    entry.debrief,
                    entry.pack_loaded_at.map(UtcMillis::get),
                    entry.first_draft_at.map(UtcMillis::get),
                    entry.go_reached_at.map(UtcMillis::get),
                    entry.approved_at.map(UtcMillis::get),
                    entry.submitted_at.map(UtcMillis::get),
                    i64::from(entry.baseline_hours),
                    i64::from(entry.actual_hours),
                    entry.recorded_at.get(),
                    entry.buyer,
                    entry.jurisdiction,
                    entry.contract_value_band,
                    entry.currency,
                    entry.loss_reason_code,
                    i64::from(entry.addendum_count),
                    i64::from(entry.deadline_revision_count),
                    i64::from(entry.override_count),
                    i64::from(entry.gate_blocks_at_submit),
                    entry.dept_scores_json,
                ],
            )
            .map_err(db("record a success log entry"))?;
            Ok(())
        })
    }

    pub fn success_logs(&self) -> PortResult<Vec<SuccessLogEntry>> {
        self.with_read_conn(|conn| {
            let mut stmt = conn
                .prepare_cached(
                    "SELECT tender_id, title, outcome, score_bps, debrief,
                            pack_loaded_at, first_draft_at, go_reached_at, approved_at, submitted_at,
                            baseline_hours, actual_hours, recorded_at,
                            buyer, jurisdiction, contract_value_band, currency, loss_reason_code,
                            addendum_count, deadline_revision_count, override_count, gate_blocks_at_submit,
                            dept_scores_json
                     FROM success_log ORDER BY recorded_at DESC",
                )
                .map_err(db("read the success log"))?;
            let rows = stmt.query_map([], read_success_log_row).map_err(db("read the success log"))?;
            let mut out = Vec::new();
            for row in rows {
                let raw = row.map_err(db("read a success log row"))?;
                out.push(raw.into_entry()?);
            }
            Ok(out)
        })
    }

    pub fn has_success_log(&self, tender_id: WorkpackId) -> PortResult<bool> {
        self.with_read_conn(|conn| {
            conn.query_row(
                "SELECT EXISTS (SELECT 1 FROM success_log WHERE tender_id = ?1)",
                [tender_id.to_string()],
                |row| row.get(0),
            )
            .map_err(db("check success log"))
        })
    }

    /// Inserts an in-app alert if its `dedupe_key` is not already recorded (N-01..N-20).
    /// Alerts for an already-shredded Work Pack are skipped.
    pub fn record_in_app_alert(&self, alert: &InAppAlert) -> PortResult<bool> {
        self.with_conn(|conn| {
            let inserted = conn
                .execute(
                    "INSERT INTO in_app_alert
                        (alert_id, tender_id, code, recipient_key, summary, created_at, acknowledged_at, dedupe_key)
                     SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8
                     WHERE ?2 IS NULL OR NOT EXISTS (SELECT 1 FROM shredded_work_pack WHERE workpack_id = ?2)
                     ON CONFLICT (dedupe_key) DO NOTHING",
                    params![
                        alert.alert_id.to_string(),
                        alert.tender_id.map(|id| id.to_string()),
                        alert.code,
                        alert.recipient_key.map(|k| k.to_string()),
                        alert.summary,
                        alert.created_at.get(),
                        alert.acknowledged_at.map(UtcMillis::get),
                        alert.dedupe_key,
                    ],
                )
                .map_err(db("record an in-app alert"))?;
            Ok(inserted > 0)
        })
    }

    pub fn in_app_alerts(&self, tender_id: Option<WorkpackId>) -> PortResult<Vec<InAppAlert>> {
        let tid = tender_id.map(|id| id.to_string());
        self.with_conn(|conn| {
            let mut stmt = conn
                .prepare_cached(
                    "SELECT alert_id, tender_id, code, recipient_key, summary, created_at, acknowledged_at, dedupe_key
                     FROM in_app_alert
                     WHERE (?1 IS NULL OR tender_id = ?1 OR tender_id IS NULL)
                     ORDER BY created_at DESC",
                )
                .map_err(db("read in-app alerts"))?;
            let rows = stmt
                .query_map([tid], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Option<String>>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, Option<String>>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, i64>(5)?,
                        row.get::<_, Option<i64>>(6)?,
                        row.get::<_, String>(7)?,
                    ))
                })
                .map_err(db("read in-app alerts"))?;
            let mut out = Vec::new();
            for row in rows {
                let (aid, t, code, rkey, summary, created, ack, dedupe) = row.map_err(db("read an alert"))?;
                out.push(InAppAlert {
                    alert_id: aid.parse().map_err(|_| corrupt("alert_id"))?,
                    tender_id: t.map(|s| s.parse().map_err(|_| corrupt("alert tender_id"))).transpose()?,
                    code,
                    recipient_key: rkey.map(|s| s.parse().map_err(|_| corrupt("alert recipient_key"))).transpose()?,
                    summary,
                    created_at: UtcMillis::new(created).map_err(|_| corrupt("alert created_at"))?,
                    acknowledged_at: opt_ts(ack)?,
                    dedupe_key: dedupe,
                });
            }
            Ok(out)
        })
    }

    pub fn save_heritage_folder(&self, folder_path: &str, rule: FolderRuleKind, at: UtcMillis) -> PortResult<()> {
        self.save_heritage_folder_with_id(None, folder_path, rule, at)
    }

    pub fn save_heritage_folder_with_id(
        &self,
        folder_id: Option<&str>,
        folder_path: &str,
        rule: FolderRuleKind,
        at: UtcMillis,
    ) -> PortResult<()> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO heritage_folder (folder_path, rule, updated_at, folder_id) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (folder_path) DO UPDATE SET
                   rule = excluded.rule,
                   updated_at = excluded.updated_at,
                   folder_id = COALESCE(heritage_folder.folder_id, excluded.folder_id)",
                params![folder_path, rule.as_str(), at.get(), folder_id],
            )
            .map_err(db("save a heritage folder rule"))?;
            Ok(())
        })
    }

    pub fn remove_heritage_folder(&self, folder_path: &str) -> PortResult<()> {
        self.with_conn(|conn| {
            conn.execute("DELETE FROM heritage_folder WHERE folder_path = ?1", [folder_path])
                .map_err(db("remove a heritage folder rule"))?;
            Ok(())
        })
    }

    pub fn remove_heritage_folder_by_id(&self, folder_id: &str) -> PortResult<bool> {
        self.with_conn(|conn| {
            let deleted = conn
                .execute("DELETE FROM heritage_folder WHERE folder_id = ?1 OR folder_path = ?1", [folder_id])
                .map_err(db("remove a heritage folder rule"))?;
            Ok(deleted > 0)
        })
    }

    pub fn heritage_folders(&self) -> PortResult<Vec<HeritageFolderRule>> {
        self.with_conn(|conn| {
            let mut stmt = conn
                .prepare_cached(
                    "SELECT folder_id, folder_path, rule, updated_at FROM heritage_folder ORDER BY folder_path",
                )
                .map_err(db("read heritage folders"))?;
            let rows = stmt
                .query_map([], |row| {
                    Ok((
                        row.get::<_, Option<String>>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, i64>(3)?,
                    ))
                })
                .map_err(db("read heritage folders"))?;
            let mut out = Vec::new();
            for row in rows {
                let (folder_id, folder_path, rule, updated) = row.map_err(db("read a heritage folder"))?;
                out.push(HeritageFolderRule {
                    folder_id,
                    folder_path,
                    rule: FolderRuleKind::parse(&rule)?,
                    updated_at: UtcMillis::new(updated).map_err(|_| corrupt("folder updated_at"))?,
                });
            }
            Ok(out)
        })
    }

    /// Saves a Final Polish release artifact encrypted inside SQLCipher (never plain on disk).
    /// Writes for already-shredded Work Packs are skipped.
    pub fn save_release_file(&self, file: &StoredReleaseFile) -> PortResult<()> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO release_file (tender_id, round, format, filename, sha256, content, created_at)
                 SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7
                 WHERE NOT EXISTS (SELECT 1 FROM shredded_work_pack WHERE workpack_id = ?1)
                 ON CONFLICT (tender_id, round) DO UPDATE SET
                   format = excluded.format,
                   filename = excluded.filename,
                   sha256 = excluded.sha256,
                   content = excluded.content,
                   created_at = excluded.created_at",
                params![
                    file.tender_id.to_string(),
                    i64::from(file.round),
                    file.format,
                    file.filename,
                    file.sha256,
                    file.content,
                    file.created_at.get(),
                ],
            )
            .map_err(db("save an encrypted release file"))?;
            Ok(())
        })
    }

    /// The name and size of a release file, without reading its content.
    pub fn release_file_name_and_size(&self, tender_id: WorkpackId, round: u32) -> PortResult<Option<(String, i64)>> {
        self.with_conn(|conn| {
            conn.query_row(
                "SELECT filename, length(content) FROM release_file WHERE tender_id = ?1 AND round = ?2",
                params![tender_id.to_string(), i64::from(round)],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(db("read the name of a release file"))
        })
    }

    pub fn release_file(&self, tender_id: WorkpackId, round: u32) -> PortResult<Option<StoredReleaseFile>> {
        self.with_conn(|conn| {
            let row = conn
                .query_row(
                    "SELECT format, filename, sha256, content, created_at
                     FROM release_file WHERE tender_id = ?1 AND round = ?2",
                    params![tender_id.to_string(), i64::from(round)],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, Vec<u8>>(3)?,
                            row.get::<_, i64>(4)?,
                        ))
                    },
                )
                .optional()
                .map_err(db("read a release file"))?;
            row.map(|(format, filename, sha256, content, created_at)| {
                Ok(StoredReleaseFile {
                    tender_id,
                    round,
                    format,
                    filename,
                    sha256,
                    content,
                    created_at: UtcMillis::new(created_at).map_err(|_| corrupt("release_file created_at"))?,
                })
            })
            .transpose()
        })
    }

    pub fn save_notification_address(&self, addr: &StoredNotificationAddress) -> PortResult<()> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO notification_address
                    (recipient_key, email, push_endpoint, sms_number, time_zone, bid_manager, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT (recipient_key) DO UPDATE SET
                    email = excluded.email,
                    push_endpoint = excluded.push_endpoint,
                    sms_number = excluded.sms_number,
                    time_zone = excluded.time_zone,
                    bid_manager = excluded.bid_manager,
                    updated_at = excluded.updated_at",
                params![
                    addr.recipient_key.to_string(),
                    addr.email,
                    addr.push_endpoint,
                    addr.sms_number,
                    addr.time_zone,
                    i64::from(addr.bid_manager),
                    addr.updated_at.get(),
                ],
            )
            .map_err(db("save a notification address"))?;
            Ok(())
        })
    }

    /// Forgets where the holder of `key_id` gets alerts. Whoever holds the key next leaves an address of their own.
    pub fn forget_notification_address(&self, key_id: KeyId) -> PortResult<()> {
        self.with_conn(|conn| {
            conn.execute("DELETE FROM notification_address WHERE recipient_key = ?1", [key_id.to_string()])
                .map_err(db("forget a notification address"))?;
            Ok(())
        })
    }

    /// Forgets every address but those of `keys`.
    pub fn keep_notification_addresses(&self, keys: &BTreeSet<KeyId>) -> PortResult<()> {
        let known = self.notification_addresses()?.into_iter().map(|row| row.recipient_key);
        known.filter(|key| !keys.contains(key)).try_for_each(|key| self.forget_notification_address(key))
    }

    pub fn notification_addresses(&self) -> PortResult<Vec<StoredNotificationAddress>> {
        self.with_conn(|conn| {
            let mut stmt = conn
                .prepare_cached(
                    "SELECT recipient_key, email, push_endpoint, sms_number, time_zone, bid_manager, updated_at
                     FROM notification_address ORDER BY recipient_key",
                )
                .map_err(db("read notification addresses"))?;
            let rows = stmt
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Option<String>>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, Option<String>>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, i64>(5)?,
                        row.get::<_, i64>(6)?,
                    ))
                })
                .map_err(db("read notification addresses"))?;
            let mut out = Vec::new();
            for row in rows {
                let (key, email, push, sms, tz, bm, updated) = row.map_err(db("read a notification address"))?;
                out.push(StoredNotificationAddress {
                    recipient_key: key.parse().map_err(|_| corrupt("notification recipient_key"))?,
                    email,
                    push_endpoint: push,
                    sms_number: sms,
                    time_zone: tz,
                    bid_manager: bm != 0,
                    updated_at: UtcMillis::new(updated).map_err(|_| corrupt("notification updated_at"))?,
                });
            }
            Ok(out)
        })
    }

    pub fn save_local_licence(&self, bytes: &[u8], at: UtcMillis) -> PortResult<()> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO local_licence (singleton, bytes, updated_at) VALUES (1, ?1, ?2)
                 ON CONFLICT (singleton) DO UPDATE SET bytes = excluded.bytes, updated_at = excluded.updated_at",
                params![bytes, at.get()],
            )
            .map_err(db("save local licence"))?;
            Ok(())
        })
    }

    pub fn local_licence(&self) -> PortResult<Option<Vec<u8>>> {
        self.with_conn(|conn| {
            conn.query_row("SELECT bytes FROM local_licence WHERE singleton = 1", [], |row| row.get(0))
                .optional()
                .map_err(db("read local licence"))
        })
    }

    /// Records a useful/forgotten rating for one local heritage document (FR-105).
    /// Ratings for an already-shredded Work Pack are skipped.
    pub fn record_match_rating(&self, rating: &NewMatchRating<'_>) -> PortResult<()> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO match_rating (rating_id, tender_id, department, file_id, useful, forgotten, recorded_at)
                 SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7
                 WHERE NOT EXISTS (SELECT 1 FROM shredded_work_pack WHERE workpack_id = ?2)
                 ON CONFLICT (tender_id, department, file_id) DO UPDATE SET
                   useful = excluded.useful,
                   forgotten = excluded.forgotten,
                   recorded_at = excluded.recorded_at",
                params![
                    rating.rating_id.to_string(),
                    rating.tender_id.to_string(),
                    rating.department,
                    rating.file_id,
                    i64::from(rating.useful),
                    i64::from(rating.forgotten),
                    rating.at.get(),
                ],
            )
            .map_err(db("record a match rating"))?;
            Ok(())
        })
    }

    pub fn match_ratings(&self, tender_id: WorkpackId) -> PortResult<Vec<StoredMatchRating>> {
        self.with_read_conn(|conn| {
            let mut stmt = conn
                .prepare_cached(
                    "SELECT department, COUNT(*), SUM(useful), SUM(forgotten)
                     FROM match_rating WHERE tender_id = ?1
                     GROUP BY department ORDER BY department",
                )
                .map_err(db("read match ratings"))?;
            let rows = stmt
                .query_map([tender_id.to_string()], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?, row.get::<_, i64>(2)?, row.get::<_, i64>(3)?))
                })
                .map_err(db("read match ratings"))?;
            let mut out = Vec::new();
            for row in rows {
                let (department, total, useful, forgotten) = row.map_err(db("read a match rating"))?;
                out.push(StoredMatchRating {
                    department,
                    total: u32::try_from(total).map_err(|_| corrupt("total count"))?,
                    useful: u32::try_from(useful).map_err(|_| corrupt("useful count"))?,
                    forgotten: u32::try_from(forgotten).map_err(|_| corrupt("forgotten count"))?,
                });
            }
            Ok(out)
        })
    }

    /// Returns persisted `(useful, forgotten)` flags keyed by `file_id` (content hash) for one department.
    pub fn match_ratings_for_department(
        &self,
        tender_id: WorkpackId,
        department: &str,
    ) -> PortResult<BTreeMap<String, (bool, bool)>> {
        self.with_read_conn(|conn| {
            let mut stmt = conn
                .prepare_cached(
                    "SELECT file_id, useful, forgotten FROM match_rating
                     WHERE tender_id = ?1 AND department = ?2",
                )
                .map_err(db("read department match ratings"))?;
            let rows = stmt
                .query_map(params![tender_id.to_string(), department], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?, row.get::<_, i64>(2)?))
                })
                .map_err(db("read department match ratings"))?;
            let mut out = BTreeMap::new();
            for row in rows {
                let (file_id, useful, forgotten) = row.map_err(db("read a department match rating"))?;
                out.insert(file_id, (useful != 0, forgotten != 0));
            }
            Ok(out)
        })
    }

    /// Looks up the cached `(modified_at, size)` of an already indexed file so the
    /// incremental walker (FR-11) can skip unchanged files without reparsing.
    pub fn indexed_file_stamp(&self, path: &str) -> PortResult<Option<(i64, i64)>> {
        self.with_read_conn(|conn| {
            conn.query_row("SELECT modified_at, size FROM source_file WHERE path = ?1", [path], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()
            .map_err(db("check indexed file stamp"))
        })
    }

    /// Records a password-protected local file without altering it (FR-12).
    pub fn record_locked_file(
        &self,
        file_id: Uuid7,
        folder_id: &str,
        path: &str,
        size: u64,
        modified_at: UtcMillis,
        indexed_at: UtcMillis,
    ) -> PortResult<()> {
        let size = i64::try_from(size).map_err(|_| PortError::new(PortErrorKind::Invalid, "file size overflow"))?;
        let placeholder_sha = "0".repeat(64);
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO source_file (file_id, folder_id, path, sha256, size, modified_at, locked, indexed_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, ?7)
                 ON CONFLICT (path) DO UPDATE SET
                   size = excluded.size,
                   modified_at = excluded.modified_at,
                   locked = 1,
                   indexed_at = excluded.indexed_at",
                params![
                    file_id.to_string(),
                    folder_id,
                    path,
                    placeholder_sha,
                    size,
                    modified_at.get(),
                    indexed_at.get()
                ],
            )
            .map_err(db("record a locked source file"))?;
            Ok(())
        })
    }

    /// Lists locked local files needing user password confirmation (FR-12). Returns file names only (C-19).
    pub fn locked_file_names(&self) -> PortResult<Vec<String>> {
        self.with_read_conn(|conn| {
            let mut stmt = conn
                .prepare_cached("SELECT path FROM source_file WHERE locked = 1 ORDER BY path")
                .map_err(db("list locked source files"))?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0)).map_err(db("list locked source files"))?;
            let mut names = Vec::new();
            for row in rows {
                let full = row.map_err(db("read locked path"))?;
                let name = full.rsplit(['/', '\\']).next().unwrap_or(&full).to_owned();
                names.push(name);
            }
            Ok(names)
        })
    }
}

struct RawSuccessLogRow {
    tid: String,
    title: String,
    outcome: String,
    score_bps: Option<i64>,
    debrief: String,
    pack_loaded: Option<i64>,
    first_draft: Option<i64>,
    go_reached: Option<i64>,
    approved: Option<i64>,
    submitted: Option<i64>,
    baseline_h: i64,
    actual_h: i64,
    recorded: i64,
    buyer: Option<String>,
    jurisdiction: Option<String>,
    contract_value_band: Option<String>,
    currency: Option<String>,
    loss_reason_code: Option<String>,
    addendum_count: i64,
    deadline_revision_count: i64,
    override_count: i64,
    gate_blocks_at_submit: i64,
    dept_scores_json: Option<String>,
}

fn read_success_log_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawSuccessLogRow> {
    Ok(RawSuccessLogRow {
        tid: row.get(0)?,
        title: row.get(1)?,
        outcome: row.get(2)?,
        score_bps: row.get(3)?,
        debrief: row.get(4)?,
        pack_loaded: row.get(5)?,
        first_draft: row.get(6)?,
        go_reached: row.get(7)?,
        approved: row.get(8)?,
        submitted: row.get(9)?,
        baseline_h: row.get(10)?,
        actual_h: row.get(11)?,
        recorded: row.get(12)?,
        buyer: row.get(13)?,
        jurisdiction: row.get(14)?,
        contract_value_band: row.get(15)?,
        currency: row.get(16)?,
        loss_reason_code: row.get(17)?,
        addendum_count: row.get(18)?,
        deadline_revision_count: row.get(19)?,
        override_count: row.get(20)?,
        gate_blocks_at_submit: row.get(21)?,
        dept_scores_json: row.get(22)?,
    })
}

impl RawSuccessLogRow {
    fn into_entry(self) -> PortResult<SuccessLogEntry> {
        Ok(SuccessLogEntry {
            tender_id: self.tid.parse().map_err(|_| corrupt("success_log tender_id"))?,
            title: self.title,
            outcome: TenderOutcome::parse(&self.outcome)?,
            score_bps: self
                .score_bps
                .map(|v| u16::try_from(v).map_err(|_| corrupt("success_log score_bps")))
                .transpose()?,
            debrief: self.debrief,
            pack_loaded_at: opt_ts(self.pack_loaded)?,
            first_draft_at: opt_ts(self.first_draft)?,
            go_reached_at: opt_ts(self.go_reached)?,
            approved_at: opt_ts(self.approved)?,
            submitted_at: opt_ts(self.submitted)?,
            baseline_hours: u32::try_from(self.baseline_h).map_err(|_| corrupt("baseline_hours"))?,
            actual_hours: u32::try_from(self.actual_h).map_err(|_| corrupt("actual_hours"))?,
            recorded_at: UtcMillis::new(self.recorded).map_err(|_| corrupt("recorded_at"))?,
            buyer: self.buyer,
            jurisdiction: self.jurisdiction,
            contract_value_band: self.contract_value_band,
            currency: self.currency,
            loss_reason_code: self.loss_reason_code,
            addendum_count: u32::try_from(self.addendum_count).map_err(|_| corrupt("addendum_count"))?,
            deadline_revision_count: u32::try_from(self.deadline_revision_count)
                .map_err(|_| corrupt("deadline_revision_count"))?,
            override_count: u32::try_from(self.override_count).map_err(|_| corrupt("override_count"))?,
            gate_blocks_at_submit: u32::try_from(self.gate_blocks_at_submit)
                .map_err(|_| corrupt("gate_blocks_at_submit"))?,
            dept_scores_json: self.dept_scores_json,
        })
    }
}

fn opt_ts(raw: Option<i64>) -> PortResult<Option<UtcMillis>> {
    raw.map(|ms| UtcMillis::new(ms).map_err(|_| corrupt("timestamp"))).transpose()
}

const fn corrupt(context: &'static str) -> PortError {
    PortError::new(PortErrorKind::Corrupt, context)
}
