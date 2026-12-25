//! Reminder rows (`notification`), the log of every attempt to send one (`reminder_log`), and
//! the copies of a reminder placed outside the app (`staged_trigger`).
//!
//! `kotev_deadline::schedule::tick` decides what to cancel, escalate, create and send. This
//! module stores those decisions and lets one sender at a time hold a row. The store may not
//! depend on the engine (`scripts/check-boundaries.mjs`), so these types mirror the engine's
//! and the desktop converts between them.

use std::str::FromStr;

use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use kotev_domain::ids::{DeviceId, KeyId, MilestoneId, NotificationId, Uuid7, WorkpackId};
use kotev_domain::notification::{DeliveryStep, NotificationStatus};
use kotev_domain::tender::Channel;
use kotev_domain::time::UtcMillis;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use crate::{Store, db, project};

/// The slot a row fills, as `kotev_deadline::plan::Slot` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReminderSlot {
    pub scheduled_at: UtcMillis,
    pub tender_id: WorkpackId,
    pub deadline_at: UtcMillis,
    /// `None` for the deadline reminder (N-01), the milestone for N-03.
    pub milestone_id: Option<MilestoneId>,
    pub channel: Channel,
    pub recipient: KeyId,
}

/// A stored row, as `kotev_deadline::plan::NotificationRow` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReminderRow {
    pub notification_id: NotificationId,
    pub slot: ReminderSlot,
    pub generation: u32,
    pub status: NotificationStatus,
}

/// A row the tick asks for, as `kotev_deadline::plan::NewRow` names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewReminder {
    pub slot: ReminderSlot,
    pub generation: u32,
    /// The engine's `dedupe_key`. A row whose key is already held is not created again.
    pub dedupe_key: String,
}

/// A row this caller holds for sending. Only the holder moves the row on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Claim {
    notification_id: NotificationId,
    claimed_at: UtcMillis,
}

/// One attempt to send a claimed row, made at the moment of the claim. It has no field for the
/// message or the address, and a failure is a port error, whose text is fixed (C-12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReminderAttempt<'a> {
    /// The way it left, spelled as `kotev_deadline::delivery::Route` serialises. `None` when no
    /// route could take it.
    pub route: Option<&'a str>,
    pub late: bool,
    /// The provider's reference, or why the send failed.
    pub outcome: Result<&'a str, PortError>,
}

/// Where a reminder copy was placed outside the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StagedKind {
    OsToast,
    OsTask,
    Ntfy,
    Ics,
}

impl StagedKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::OsToast => "os_toast",
            Self::OsTask => "os_task",
            Self::Ntfy => "ntfy",
            Self::Ics => "ics",
        }
    }

    fn parse(name: &str) -> PortResult<Self> {
        Ok(match name {
            "os_toast" => Self::OsToast,
            "os_task" => Self::OsTask,
            "ntfy" => Self::Ntfy,
            "ics" => Self::Ics,
            _ => return Err(corrupt()),
        })
    }
}

/// One copy placed outside the app, as `staged_trigger` holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedTrigger {
    pub trigger_id: Uuid7,
    pub notification_id: NotificationId,
    pub kind: StagedKind,
    /// Toast tag, task name, ntfy sequence ID or iCalendar UID.
    pub external_ref: String,
    pub staged_at: UtcMillis,
    pub withdrawn_at: Option<UtcMillis>,
}

/// An attempt as the log holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoggedAttempt {
    pub at: UtcMillis,
    pub route: Option<String>,
    pub late: bool,
    /// The provider's reference, or the port error as text.
    pub outcome: Result<String, String>,
    /// Which PC recorded this send attempt (ADR-0029 standby-sender coordination).
    pub device_id: Option<DeviceId>,
}

impl Store {
    /// Every reminder row of the Work Pack's tender, cancelled ones included, as the tick needs
    /// them. Rows of other Work Packs are never in the list.
    pub fn reminders(&self, workpack_id: WorkpackId) -> PortResult<Vec<ReminderRow>> {
        self.with_conn(|conn| {
            let mut stmt = conn
                .prepare_cached(
                    "SELECT n.notification_id, n.tender_id, n.milestone_id, n.channel, n.recipient_key, n.deadline_at,
                            n.scheduled_at, n.generation, n.status, n.claimed_at, n.retry_at
                     FROM notification n WHERE n.tender_id = ?1 ORDER BY n.scheduled_at, n.notification_id",
                )
                .map_err(db("read reminders"))?;
            let rows =
                stmt.query_map([workpack_id.to_string()], |row| Ok(parse_row(row))).map_err(db("read reminders"))?;
            rows.map(|row| row.map_err(db("read a reminder")).and_then(|row| row)).collect()
        })
    }

    /// Applies one tick's lists in one transaction.
    pub fn apply_reminder_tick(
        &self,
        cancel: &[NotificationId],
        escalate: &[NotificationId],
        create: &[NewReminder],
        now: UtcMillis,
    ) -> PortResult<()> {
        self.with_conn(|conn| {
            let tx =
                conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(db("begin a reminder tick"))?;
            for (ids, step) in [(cancel, DeliveryStep::Cancel), (escalate, DeliveryStep::Escalate)] {
                for id in ids {
                    advance(&tx, *id, step, now)?;
                }
            }
            for new in create {
                insert(&tx, new, now)?;
            }
            tx.commit().map_err(db("commit a reminder tick"))
        })
    }

    /// Takes the row for sending at `now` if it is still open as the tick read it.
    pub fn claim_reminder(&self, notification_id: NotificationId, now: UtcMillis) -> PortResult<Option<Claim>> {
        self.with_conn(|conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(db("begin a claim"))?;
            let claimed = advance(&tx, notification_id, DeliveryStep::Claim { at: now }, now)?;
            tx.commit().map_err(db("commit a claim"))?;
            Ok(claimed.then_some(Claim { notification_id, claimed_at: now }))
        })
    }

    /// Logs one attempt on a claimed row and moves the row to `status`.
    pub fn record_reminder_attempt(
        &self,
        claim: Claim,
        attempt: &ReminderAttempt<'_>,
        status: NotificationStatus,
    ) -> PortResult<()> {
        self.record_reminder_attempt_by_device(claim, attempt, status, None)
    }

    /// Records a reminder attempt attributed to `device_id` so standby PCs can avoid duplicate sends (ADR-0029).
    pub fn record_reminder_attempt_by_device(
        &self,
        claim: Claim,
        attempt: &ReminderAttempt<'_>,
        status: NotificationStatus,
        device_id: Option<DeviceId>,
    ) -> PortResult<()> {
        use NotificationStatus::{Escalated, Failed, Sent};
        if !matches!(status, Sent | Failed { .. } | Escalated) {
            return Err(PortError::new(PortErrorKind::Invalid, "a send ends sent, failed or escalated"));
        }
        let (provider_ref, error) = match attempt.outcome {
            Ok(reference) => (Some(reference), None),
            Err(error) => (None, Some(error.to_string())),
        };
        let id = claim.notification_id.to_string();
        let dev = device_id.map(|d| d.to_string());
        self.with_conn(|conn| {
            let tx =
                conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(db("begin a send record"))?;
            tx.execute(
                "INSERT INTO reminder_log (attempt_id, notification_id, attempt_no, sent_at, late, route, provider_ref, error, device_id)
                 SELECT ?1 || '/' || n, ?1, n, ?2, ?3, ?4, ?5, ?6, ?7
                 FROM (SELECT count(*) + 1 AS n FROM reminder_log WHERE notification_id = ?1)",
                params![id, claim.claimed_at.get(), attempt.late, attempt.route, provider_ref, error, dev],
            )
            .map_err(db("log a send attempt"))?;
            let (name, _, retry_at) = columns(status);
            tx.execute(
                "UPDATE notification SET status = ?2, claimed_at = NULL, retry_at = ?3
                 WHERE notification_id = ?1 AND status = 'sending' AND claimed_at = ?4",
                params![id, name, retry_at, claim.claimed_at.get()],
            )
            .map_err(db("record a send"))?;
            tx.commit().map_err(db("commit a send record"))
        })
    }

    /// Records a copy placed outside the app. Staging the same kind and external reference
    /// again reopens a withdrawn row, or keeps the live one, so a retry converges.
    pub fn stage_trigger(
        &self,
        notification_id: NotificationId,
        kind: StagedKind,
        external_ref: &str,
        now: UtcMillis,
    ) -> PortResult<StagedTrigger> {
        if external_ref.is_empty() {
            return Err(PortError::new(PortErrorKind::Invalid, "a staged copy needs an external reference"));
        }
        self.with_conn(|conn| {
            let tx =
                conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(db("begin a staged copy"))?;
            let exists: bool = tx
                .query_row(
                    "SELECT 1 FROM notification WHERE notification_id = ?1",
                    [notification_id.to_string()],
                    |_| Ok(true),
                )
                .optional()
                .map_err(db("read a reminder for a staged copy"))?
                .unwrap_or(false);
            if !exists {
                return Err(PortError::new(PortErrorKind::NotFound, "no reminder for this staged copy"));
            }
            let existing: Option<(String, String, Option<i64>)> = tx
                .query_row(
                    "SELECT trigger_id, notification_id, withdrawn_at FROM staged_trigger
                     WHERE kind = ?1 AND external_ref = ?2",
                    params![kind.as_str(), external_ref],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()
                .map_err(db("read a staged copy"))?;
            let trigger_id = if let Some((trigger_id, stored_notification, withdrawn_at)) = existing {
                if withdrawn_at.is_some() || stored_notification != notification_id.to_string() {
                    tx.execute(
                        "UPDATE staged_trigger SET notification_id = ?2, staged_at = ?3, withdrawn_at = NULL
                         WHERE trigger_id = ?1",
                        params![trigger_id, notification_id.to_string(), now.get()],
                    )
                    .map_err(db("reopen a staged copy"))?;
                }
                parse(&trigger_id)?
            } else {
                let random: [u8; 10] =
                    tx.query_row("SELECT randomblob(10)", [], |row| row.get(0)).map_err(db("draw a staged copy ID"))?;
                let trigger_id = Uuid7::from_parts(u64::try_from(now.get()).unwrap_or(0), &random);
                tx.execute(
                    "INSERT INTO staged_trigger (trigger_id, notification_id, kind, external_ref, staged_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![
                        trigger_id.to_string(),
                        notification_id.to_string(),
                        kind.as_str(),
                        external_ref,
                        now.get()
                    ],
                )
                .map_err(db("record a staged copy"))?;
                trigger_id
            };
            tx.commit().map_err(db("commit a staged copy"))?;
            Ok(StagedTrigger {
                trigger_id,
                notification_id,
                kind,
                external_ref: external_ref.to_owned(),
                staged_at: now,
                withdrawn_at: None,
            })
        })
    }

    /// Marks a live copy withdrawn. Withdrawing one that is already gone succeeds with `false`.
    pub fn withdraw_trigger(&self, kind: StagedKind, external_ref: &str, now: UtcMillis) -> PortResult<bool> {
        self.with_conn(|conn| {
            let changed = conn
                .execute(
                    "UPDATE staged_trigger SET withdrawn_at = ?3
                     WHERE kind = ?1 AND external_ref = ?2 AND withdrawn_at IS NULL",
                    params![kind.as_str(), external_ref, now.get()],
                )
                .map_err(db("withdraw a staged copy"))?;
            Ok(changed > 0)
        })
    }

    /// Live copies of this Work Pack's reminders, oldest first.
    pub fn live_staged_triggers(&self, workpack_id: WorkpackId) -> PortResult<Vec<StagedTrigger>> {
        self.with_conn(|conn| {
            let mut stmt = conn
                .prepare_cached(
                    "SELECT s.trigger_id, s.notification_id, s.kind, s.external_ref, s.staged_at, s.withdrawn_at
                     FROM staged_trigger s JOIN notification n ON n.notification_id = s.notification_id
                     WHERE n.tender_id = ?1 AND s.withdrawn_at IS NULL
                     ORDER BY s.staged_at, s.trigger_id",
                )
                .map_err(db("read staged copies"))?;
            let rows = stmt
                .query_map([workpack_id.to_string()], |row| Ok(parse_staged(row)))
                .map_err(db("read staged copies"))?;
            rows.map(|row| row.map_err(db("read a staged copy")).and_then(|row| row)).collect()
        })
    }

    /// The attempts logged for a row, oldest first.
    pub fn reminder_log(&self, notification_id: NotificationId) -> PortResult<Vec<LoggedAttempt>> {
        self.with_conn(|conn| {
            let mut stmt = conn
                .prepare_cached(
                    "SELECT sent_at, route, late, provider_ref, error, device_id FROM reminder_log
                     WHERE notification_id = ?1 ORDER BY attempt_no",
                )
                .map_err(db("read the reminder log"))?;
            let rows = stmt
                .query_map([notification_id.to_string()], |row| {
                    Ok((
                        row.get::<_, Option<i64>>(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get::<_, Option<String>>(5)?,
                    ))
                })
                .map_err(db("read the reminder log"))?;
            rows.map(|row| {
                let (at, route, late, provider_ref, error, dev) = row.map_err(db("read a logged attempt"))?;
                let outcome = match (provider_ref, error) {
                    (Some(reference), None) => Ok(reference),
                    (None, Some(error)) => Err(error),
                    _ => return Err(corrupt()),
                };
                let device_id = dev.map(|s| s.parse().map_err(|_| corrupt())).transpose()?;
                Ok(LoggedAttempt { at: instant(at.ok_or_else(corrupt)?)?, route, late, outcome, device_id })
            })
            .collect()
        })
    }
}

/// Moves the row by `step` if, as it stands at `now`, it is open: scheduled, or failed, which a
/// lapsed claim reads as. Returns whether it moved. The caller holds a write transaction, so
/// nothing moves the row between this read and this write.
fn advance(conn: &Connection, id: NotificationId, step: DeliveryStep, now: UtcMillis) -> PortResult<bool> {
    let stored: Option<(String, Option<i64>, Option<i64>)> = conn
        .query_row(
            "SELECT status, claimed_at, retry_at FROM notification WHERE notification_id = ?1",
            [id.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(db("read a reminder status"))?;
    let Some((name, claimed_at, retry_at)) = stored else { return Ok(false) };
    let current = status(&name, claimed_at, retry_at)?.as_of(now);
    let open = matches!(current, NotificationStatus::Scheduled | NotificationStatus::Failed { .. });
    let Some(next) = current.after(step).ok().filter(|_| open) else { return Ok(false) };
    let (name, claimed_at, retry_at) = columns(next);
    conn.execute(
        "UPDATE notification SET status = ?2, claimed_at = ?3, retry_at = ?4 WHERE notification_id = ?1",
        params![id.to_string(), name, claimed_at, retry_at],
    )
    .map_err(db("move a reminder"))?;
    Ok(true)
}

fn insert(conn: &Connection, new: &NewReminder, now: UtcMillis) -> PortResult<()> {
    let random: [u8; 10] =
        conn.query_row("SELECT randomblob(10)", [], |row| row.get(0)).map_err(db("draw a reminder ID"))?;
    let notification_id = Uuid7::from_parts(u64::try_from(now.get()).unwrap_or(0), &random);
    let slot = &new.slot;
    let channel = project::name(&slot.channel)?;
    conn.prepare_cached(
        "INSERT INTO notification (notification_id, tender_id, milestone_id, code, channel, recipient_key,
                                   deadline_at, scheduled_at, generation, dedupe_key)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10) ON CONFLICT (dedupe_key) DO NOTHING",
    )
    .and_then(|mut stmt| {
        stmt.execute(params![
            notification_id.to_string(),
            slot.tender_id.to_string(),
            slot.milestone_id.map(|m| m.to_string()),
            if slot.milestone_id.is_some() { "N-03" } else { "N-01" },
            channel,
            slot.recipient.to_string(),
            slot.deadline_at.get(),
            slot.scheduled_at.get(),
            new.generation,
            new.dedupe_key,
        ])
    })
    .map_err(db("create a reminder"))?;
    Ok(())
}

fn parse_staged(row: &rusqlite::Row<'_>) -> PortResult<StagedTrigger> {
    let read = db("read a staged copy");
    let withdrawn = row.get::<_, Option<i64>>(5).map_err(&read)?;
    Ok(StagedTrigger {
        trigger_id: parse(&row.get::<_, String>(0).map_err(&read)?)?,
        notification_id: parse(&row.get::<_, String>(1).map_err(&read)?)?,
        kind: StagedKind::parse(&row.get::<_, String>(2).map_err(&read)?)?,
        external_ref: row.get(3).map_err(&read)?,
        staged_at: instant(row.get(4).map_err(&read)?)?,
        withdrawn_at: withdrawn.map(instant).transpose()?,
    })
}

fn parse_row(row: &rusqlite::Row<'_>) -> PortResult<ReminderRow> {
    let read = db("read a reminder");
    let text = |i| row.get::<_, String>(i).map_err(&read);
    let int = |i| row.get::<_, i64>(i).map_err(&read);
    let opt_int = |i| row.get::<_, Option<i64>>(i).map_err(&read);
    let milestone_id = row.get::<_, Option<String>>(2).map_err(&read)?;
    Ok(ReminderRow {
        notification_id: parse(&text(0)?)?,
        slot: ReminderSlot {
            scheduled_at: instant(int(6)?)?,
            tender_id: parse(&text(1)?)?,
            deadline_at: instant(int(5)?)?,
            milestone_id: milestone_id.as_deref().map(parse).transpose()?,
            channel: serde_json::from_value(serde_json::Value::String(text(3)?)).map_err(|_| corrupt())?,
            recipient: parse(&text(4)?)?,
        },
        generation: u32::try_from(int(7)?).map_err(|_| corrupt())?,
        status: status(&text(8)?, opt_int(9)?, opt_int(10)?)?,
    })
}

/// A status as its three columns hold it: the name, `claimed_at` and `retry_at`.
fn columns(status: NotificationStatus) -> (&'static str, Option<i64>, Option<i64>) {
    match status {
        NotificationStatus::Scheduled => ("scheduled", None, None),
        NotificationStatus::Sending { claimed_at } => ("sending", Some(claimed_at.get()), None),
        NotificationStatus::Sent => ("sent", None, None),
        NotificationStatus::Delivered => ("delivered", None, None),
        NotificationStatus::Failed { retry_at } => ("failed", None, Some(retry_at.get())),
        NotificationStatus::Escalated => ("escalated", None, None),
        NotificationStatus::Cancelled => ("cancelled", None, None),
    }
}

fn status(name: &str, claimed_at: Option<i64>, retry_at: Option<i64>) -> PortResult<NotificationStatus> {
    Ok(match (name, claimed_at, retry_at) {
        ("scheduled", None, None) => NotificationStatus::Scheduled,
        ("sending", Some(at), None) => NotificationStatus::Sending { claimed_at: instant(at)? },
        ("sent", None, None) => NotificationStatus::Sent,
        ("delivered", None, None) => NotificationStatus::Delivered,
        ("failed", None, Some(at)) => NotificationStatus::Failed { retry_at: instant(at)? },
        ("escalated", None, None) => NotificationStatus::Escalated,
        ("cancelled", None, None) => NotificationStatus::Cancelled,
        _ => return Err(corrupt()),
    })
}

fn parse<T: FromStr>(text: &str) -> PortResult<T> {
    text.parse().map_err(|_| corrupt())
}

fn instant(millis: i64) -> PortResult<UtcMillis> {
    UtcMillis::new(millis).map_err(|_| corrupt())
}

fn corrupt() -> PortError {
    PortError::new(PortErrorKind::Corrupt, "a stored reminder does not parse")
}
