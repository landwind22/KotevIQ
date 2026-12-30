//! Reminder layer 3: the headless `--deliver-due` run that a per-user scheduled task starts
//! while the app is closed, and the same pass on a timer while the window is open. Each pass
//! syncs, ticks each Work Pack, sends what is due through the configured routes and records each
//! attempt.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use kotev_app::ports::{
    LocalPolicy as _, NotificationRoute, PortError, PortErrorKind, PortResult, ReadinessCalculator as _,
};
use kotev_crypto::device::{DeviceDirectory as _, DevicePublic};
use kotev_crypto::directory::{DeviceStatus, DirectoryEntry, VerifiedDirectory};
use kotev_crypto::framing::Framed;
use kotev_crypto::signature::Signature;
use kotev_crypto::wrap::{open_bytes, seal_bytes};
use kotev_deadline::countdown::countdown;
use kotev_deadline::delivery::{
    Attempt, DEFAULT_SMS_ROUTES, NextStep, Route, after_failure, next_route, standby_may_send,
};
use kotev_deadline::plan::{
    Audience, NotificationRow, Recipient, Reminder, Slot, active_deadline, deadline_reminder_times,
    milestone_reminder_times,
};
use kotev_deadline::schedule::{LATE_AFTER_MS, Tick, tick};
use kotev_domain::ids::{DeviceId, KeyId, NotificationId, WorkpackId};
use kotev_domain::notification::{ExternalPayload, NotificationStatus};
use kotev_domain::org::{Department, Role};
use kotev_domain::readiness::Band;
use kotev_domain::state::TenderState;
use kotev_domain::tender::{Channel, MissingItem, Requirement, TenderStatus};
use kotev_domain::time::{Deadline, PlainDate, TzName, UtcMillis};
use kotev_notify::email::{SmtpConfig, SmtpRoute, SmtpSecurity};
use kotev_notify::ics::{CalendarRequest, MilestoneEntry, calendar as render_ics};
use kotev_notify::modem::ModemRoute;
use kotev_notify::ntfy::NtfyRoute;
use kotev_notify::sms_gateway::SmsGatewayRoute;
use kotev_readiness::Rail;
use kotev_store::{
    InAppAlert, LoggedAttempt, NewReminder, ReminderAttempt, ReminderRow, ReminderSlot, StagedKind, StagedTrigger,
    StoredNotificationAddress, TenderReadinessPoint,
};

use crate::app::{App, Config, DATA_DIR_UNAVAILABLE, StartError};
use crate::diagnostics::Event;
use crate::error::CommandError;
use crate::release_review::review_alert_key;
use crate::team_files::read_small_json;
use crate::views::PassView;

/// The argument the scheduled task passes.
pub const DELIVER_DUE_FLAG: &str = "--deliver-due";

/// The exit code of a run that found the data folder in use, by the app's window or another run:
/// sysexits' `EX_TEMPFAIL`, try again later. That run synced and sent nothing (ADR-0045).
pub const DATA_FOLDER_IN_USE: u8 = 75;

/// N-09 fires this many calendar days before the client's submission deadline, for each item that is still missing.
/// It leaves a week to chase a certificate or a signature.
const MISSING_ITEM_NOTICE_DAYS: i32 = 7;

/// The addresses of the Bid Managers who want the deadline reminders. An address stays in the store when its person
/// leaves or gets another role, so the directory decides who still is one.
fn bid_managers_who_opted_in<'a>(
    directory: &'a VerifiedDirectory,
    addresses: &'a [StoredNotificationAddress],
) -> impl Iterator<Item = &'a StoredNotificationAddress> {
    let runs_the_bid = |key_id| {
        directory.entries().iter().any(|entry| {
            entry.key_id == key_id && entry.role == Role::BidManager && entry.status == DeviceStatus::Active
        })
    };
    addresses.iter().filter(move |row| row.bid_manager && runs_the_bid(row.recipient_key))
}

/// Whether the reminder is still to be sent.
const fn waits(status: NotificationStatus) -> bool {
    matches!(status, NotificationStatus::Scheduled | NotificationStatus::Failed { .. })
}

/// A push that waits on the server names its topic, so that it can be taken back when the address is gone.
fn push_copy(sequence: &str, topic: &str) -> String {
    format!("{sequence} {topic}")
}

/// The items that N-09 speaks of now, by the key of their alert. A new owner or a new deadline makes a new alert, and so
/// does another time zone, because the text names the hour there.
/// They stop at the hour of the deadline: from then on nobody can hand anything in.
fn missing_items_due<'a>(
    state: &'a TenderState,
    deadline: &Deadline,
    now: UtcMillis,
) -> BTreeMap<String, &'a MissingItem> {
    if now >= deadline.at || deadline.days_remaining(now) > MISSING_ITEM_NOTICE_DAYS {
        return BTreeMap::new();
    }
    let due = format!("{}/{}", deadline.at.get(), deadline.tz);
    state.open_items().map(|item| (format!("N-09/{}/{}/{due}", item.item_id, item.owner_key_id), item)).collect()
}

/// The key of the N-20 alert about each document of the bid that runs out. The bid can stop asking for one: its clause got
/// new words or does not apply, or another document took its place.
fn expiring_documents(state: &TenderState) -> BTreeMap<String, (&Requirement, PlainDate)> {
    let asked = state.requirements.values().filter(|req| req.asks_for_document());
    asked
        .flat_map(|req| req.evidence.iter().filter_map(move |document| Some((req, document.expires_on?))))
        .map(|(req, expires_on)| (format!("N-20/{}/{expires_on}", req.req_id), (req, expires_on)))
        .collect()
}

/// No route is configured for the row's channel, or no address for its recipient.
pub const NO_ROUTE: PortError = PortError::new(PortErrorKind::NotFound, "no route or address for this channel");

/// Where each key holder receives each external channel. The organisation keeps it; it is
/// never synced.
pub type Addresses = BTreeMap<(KeyId, Channel), String>;

/// The signed-in key holder's local alert addresses, as the Alerts screen shows them.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct NotificationSettingsView {
    pub email: Option<String>,
    pub push_endpoint: Option<String>,
    pub sms_number: Option<String>,
    pub time_zone: String,
    pub bid_manager: bool,
}

/// Whether the Authority has switched SMS on for this organisation (FR-32).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct SmsEnabledView {
    pub enabled: bool,
}

/// The second PC the Authority named as the standby sender, if any.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct StandbyPcView {
    pub device_id: Option<DeviceId>,
}

pub(crate) fn department_words(department: Department) -> &'static str {
    match department {
        Department::QaQc => "QA/QC",
        Department::Hse => "HSE",
        Department::Finance => "Finance",
        Department::CoreTechnical => "Core Technical",
        Department::LegalHrNationalContent => "Legal, HR and National Content",
    }
}

/// The last two saved scores when their bands differ. Nobody worked on a bid whose band moved because another formula
/// counts it (ADR-0082).
fn last_verdict_change(points: &[TenderReadinessPoint]) -> Option<(&TenderReadinessPoint, &TenderReadinessPoint)> {
    let [.., previous, latest] = points else { return None };
    (previous.model == latest.model && previous.band != latest.band).then_some((previous, latest))
}

fn band_words(band: Band) -> &'static str {
    match band {
        Band::NoGo => "NO-GO",
        Band::Intermediate => "INTERMEDIATE",
        Band::Go => "GO",
    }
}

fn clean_optional(value: Option<&str>) -> Option<String> {
    value.map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned)
}

/// The routes a pass sends through, in the order each channel tries them.
pub type Routes = Vec<(Route, Arc<dyn NotificationRoute>)>;

/// How often the window runs a pass: the deadline engine's own one-minute tick.
pub const WINDOW_TICK: Duration = Duration::from_secs(60);

/// How long the end of the window waits for the indexer.
const INDEXING_GRACE: Duration = Duration::from_secs(2);

const _: () = assert!(WINDOW_TICK.as_secs() * 1000 < LATE_AFTER_MS.unsigned_abs());

/// Reminder layer 3 while the window is open (ADR-0047): one pass when it starts and one every
/// `every` after it, on a thread of its own, until [`Self::stop`].
#[derive(Debug)]
pub struct WindowTick {
    stop_when_dropped: Sender<()>,
    thread: JoinHandle<()>,
}

impl WindowTick {
    pub fn start(app: Arc<App>, every: Duration, routes: Routes, addresses: Addresses) -> io::Result<Self> {
        let (stop_when_dropped, stopped) = mpsc::channel::<()>();
        let thread = thread::Builder::new().name("kotev-window-tick".into()).spawn(move || {
            let closing = Arc::new(AtomicBool::new(false));
            let mut indexing: Option<JoinHandle<()>> = None;
            loop {
                if app.check_unlocked().is_ok() {
                    let owned = if routes.is_empty() { app.configured_notification_routes() } else { routes.clone() };
                    let live: Vec<(Route, &dyn NotificationRoute)> =
                        owned.iter().map(|(route, sender)| (*route, sender.as_ref())).collect();
                    app.pass(&live, &addresses);
                    // On a thread of its own, because one long PDF takes minutes and a reminder must not wait.
                    if indexing.as_ref().is_none_or(JoinHandle::is_finished) {
                        let (app, closing) = (Arc::clone(&app), Arc::clone(&closing));
                        let index = move || drop(app.index_heritage_folders_while_idle(&closing));
                        indexing = thread::Builder::new().name("kotev-indexing".into()).spawn(index).ok();
                    }
                }
                if stopped.recv_timeout(every) != Err(RecvTimeoutError::Timeout) {
                    break;
                }
            }
            // The run ends after the file it reads. The end of the process cuts a longer one off.
            closing.store(true, Ordering::Relaxed);
            let give_up = Instant::now() + INDEXING_GRACE;
            while indexing.as_ref().is_some_and(|run| !run.is_finished()) && Instant::now() < give_up {
                thread::sleep(Duration::from_millis(5));
            }
        })?;
        Ok(Self { stop_when_dropped, thread })
    }

    /// Ends the loop at once, after the pass under way, so a reminder it sent is recorded.
    pub fn stop(self) {
        drop(self.stop_when_dropped);
        let _ = self.thread.join();
    }
}

/// One send attempt, as the reminder log records it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delivery {
    pub notification_id: NotificationId,
    pub channel: Channel,
    /// Sent after its time because the PC was asleep or the app closed (E-10).
    pub late: bool,
    /// The provider's reference, or why the send failed.
    pub outcome: Result<String, PortError>,
}

impl App {
    /// One pass of reminder layer 3. The sync also writes each retention confirmation that has
    /// come due, and the Authority's PC asks for each deletion that is due (FR-23). What the pass found stays for [`Self::sync_status`] until the next pass.
    pub(crate) fn pass(&self, routes: &[(Route, &dyn NotificationRoute)], addresses: &Addresses) -> PassView {
        let at = self.clock.now();
        let synced = self.sync().map_err(CommandError::from);
        let clock_offset = synced.as_ref().ok().and_then(|report| report.clock_offset_ms);
        let offline = synced.as_ref().map_or_else(
            |err| err.code == crate::error::ErrorCode::Unavailable,
            |report| report.offline || report.pushed.stopped.is_some_and(|e| e.kind == PortErrorKind::Unavailable),
        );
        let delivered = self.deliver_due(routes, addresses, self.clock.now()).and_then(|deliveries| {
            // Only right after a full sync, so this PC knows whether another one took over.
            if synced.is_ok() && !offline {
                self.request_due_shreds(self.clock.now())?;
            }
            Ok(deliveries)
        });
        self.check_licence();
        let found = PassView::of(at, &synced, &delivered);
        self.diagnostics().record(Event::Pass(found.failure.or(found.reminders_failure).map(|failure| failure.code)));
        if !self.store_is_sealed() {
            *self.lock_last_clock_offset() = clock_offset;
            *self.lock_last_sync_offline() = offline;
            *self.lock_last_pass() = Some(found.clone());
        }
        found
    }

    /// Ticks every Work Pack at `now` and sends each reminder that is due.
    ///
    /// `kotev_deadline::schedule::tick` reads one Work Pack's rows and decides: only for a
    /// confirmed deadline that has not passed, only to a recipient the audience still includes,
    /// and never an SMS in quiet hours. Its cancel, escalate and create lists are stored in one
    /// transaction, and it ticks again at once when it created rows, because a created row
    /// whose time has passed is due on the next tick. Each due row is claimed before it is sent,
    /// so two runs never both send it, and the attempt is recorded after: sent, failed with the
    /// engine's retry time, or escalated once no route is left. Each message carries only the
    /// three fields C-12 allows.
    ///
    /// A Work Pack that fails does not stop the others' reminders. The run still returns the
    /// first failure, so the scheduled task reports it. Every send is already in the store's log.
    pub fn deliver_due(
        &self,
        routes: &[(Route, &dyn NotificationRoute)],
        addresses: &Addresses,
        now: UtcMillis,
    ) -> Result<Vec<Delivery>, CommandError> {
        self.collect_shared_alert_addresses();
        self.collect_standby_pc();
        // A PC that cannot reach the folder now tries again on the next pass.
        let _ = self.collect_handovers();
        let _ = self.collect_organisation_names();
        if self.actor().is_ok_and(|actor| actor.role == Role::Authority) {
            let _ = self.publish_standby_delivery();
            let _ = self.repair_status_switch();
            let _ = self.repair_organisation_names();
        } else {
            let _ = self.repair_alert_address();
        }
        let _ = self.collect_offers();
        let _ = self.repair_offers();
        self.collect_standby_delivery();
        let directory = self.org.current()?;
        let sms_enabled = self.store.org_policy()?.sms_enabled;
        let authority = directory.entries().iter().find(|e| e.role == Role::Authority).map(|e| e.key_id);
        let mut deliveries = Vec::new();
        let mut first_failure = None;
        for workpack_id in self.workpacks()? {
            match self.deliver_due_in(workpack_id, authority, sms_enabled, routes, addresses, now) {
                Ok(mut sent) => deliveries.append(&mut sent),
                Err(failure) => {
                    first_failure.get_or_insert(failure);
                }
            }
            // A tender with no confirmed deadline sends no reminder, and has alerts all the same.
            let _ = self.evaluate_in_app_alerts(workpack_id, now);
            let _ = self.keep_what_teaches(workpack_id);
        }
        if self.publishes_reminder_attempts() {
            let _ = self.publish_reminder_attempts();
        }
        self.maybe_run_daily_sms_health_check(now);
        #[cfg(windows)]
        if self.actor().is_ok_and(|actor| actor.role == Role::Authority) {
            self.stage_os_task(now);
        }
        first_failure.map_or(Ok(deliveries), Err)
    }

    fn deliver_due_in(
        &self,
        workpack_id: WorkpackId,
        authority: Option<KeyId>,
        sms_enabled: bool,
        routes: &[(Route, &dyn NotificationRoute)],
        addresses: &Addresses,
        now: UtcMillis,
    ) -> Result<Vec<Delivery>, CommandError> {
        let state = self.service.view(workpack_id)?.state;
        let (Some(tender), Some(authority)) = (state.tender.as_ref(), authority) else { return Ok(Vec::new()) };
        let Some(payload) = ExternalPayload::for_tender(tender, now) else { return Ok(Vec::new()) };
        let stored_addrs = self.store.notification_addresses().unwrap_or_default();
        let mut effective_addresses = addresses_from_rows(&stored_addrs);
        for (key, value) in addresses {
            effective_addresses.insert(*key, value.clone());
        }
        let authority_tz = stored_addrs
            .iter()
            .find(|a| a.recipient_key == authority)
            .and_then(|a| TzName::parse(&a.time_zone).ok())
            .unwrap_or_else(|| payload.deadline.tz.clone());
        let bid_managers = bid_managers_who_opted_in(&self.org.current()?, &stored_addrs)
            .map(|row| Recipient {
                key_id: row.recipient_key,
                tz: TzName::parse(&row.time_zone).unwrap_or_else(|_| payload.deadline.tz.clone()),
            })
            .collect();
        let audience = Audience { authority: Recipient { key_id: authority, tz: authority_tz }, bid_managers };
        let mut deliveries = Vec::new();
        let decide = |rows: &[NotificationRow]| {
            let mut decided = tick(rows, &state, &audience, sms_enabled, now);
            // A Bid Manager gets a reminder where they left an address. Without this, each way that they do not use
            // would fail, and send the Authority one more copy of a reminder that the Authority already has. What was
            // planned for an address that is gone is cancelled, and planned again when there is a new one.
            let reaches = |slot: &Slot| {
                let has_address = effective_addresses.contains_key(&(slot.recipient, slot.channel));
                !slot.channel.is_external() || slot.recipient == authority || has_address
            };
            decided.create.retain(|new| reaches(&new.slot));
            for row in rows.iter().filter(|row| waits(row.status.as_of(now)) && !reaches(&row.slot)) {
                decided.send.retain(|due| due.notification_id != row.notification_id);
                if !decided.cancel.contains(&row.notification_id) {
                    decided.cancel.push(row.notification_id);
                }
            }
            decided
        };
        let mut rows = self.reminders(workpack_id)?;
        let mut decided = decide(&rows);
        self.apply(&decided, now)?;
        if !decided.create.is_empty() {
            rows = self.reminders(workpack_id)?;
            decided = decide(&rows);
            self.apply(&decided, now)?;
        }
        rows = self.reminders(workpack_id)?;
        let sends_as_authority = self.actor().is_ok_and(|actor| actor.role == Role::Authority);
        if sends_as_authority {
            self.stage_outside_copies(workpack_id, &rows, &effective_addresses, now);
        }
        let sends_as_standby = self
            .actor()
            .ok()
            .zip(self.store.org_policy().ok())
            .is_some_and(|(actor, policy)| policy.standby_device == Some(actor.device_id));
        let authority_device = self.org.current().ok().and_then(|directory| directory.authority_device());
        for due in decided.send {
            let Some(row) = rows.iter().find(|r| r.notification_id == due.notification_id) else { continue };
            let channel = row.slot.channel;
            if matches!(channel, Channel::InApp | Channel::Os) {
                if let Some(delivery) = self.deliver_local(workpack_id, row, due.late, &state, now)? {
                    deliveries.push(delivery);
                }
                continue;
            }
            if !channel.is_external() {
                continue;
            }
            let standby_ok = sends_as_standby
                && authority_device.is_some_and(|device| {
                    standby_may_send(row, &self.authority_attempts_for(&row.dedupe_key()), device, now)
                });
            if !sends_as_authority && !standby_ok {
                continue;
            }
            let send = ExternalSend { authority, routes, addresses: &effective_addresses, payload: &payload, now };
            if let Some(delivery) = self.send_due_external(row, due.late, &send)? {
                deliveries.push(delivery);
            }
        }
        Ok(deliveries)
    }

    fn send_due_external(
        &self,
        row: &NotificationRow,
        late: bool,
        send: &ExternalSend<'_>,
    ) -> Result<Option<Delivery>, CommandError> {
        let channel = row.slot.channel;
        let Some(claim) = self.store.claim_reminder(row.notification_id, send.now)? else { return Ok(None) };
        let mut attempts = self.attempts(row.notification_id)?;
        let order: Vec<Route> =
            send.routes.iter().filter(|(_, sender)| sender.channel() == channel).map(|(route, _)| *route).collect();
        let target = next_route(channel, &order, &attempts)
            .and_then(|next| send.routes.iter().find(|(route, _)| *route == next))
            .zip(send.addresses.get(&(row.slot.recipient, channel)));
        let (route, outcome) = match target {
            Some(((route, sender), address)) => (Some(*route), sender.send(address, send.payload)),
            None => (None, Err(NO_ROUTE)),
        };
        let mut email_authority = false;
        let status = match (&outcome, route) {
            (Ok(_), _) => NotificationStatus::Sent,
            (Err(_), Some(route)) => {
                attempts.push(Attempt { device_id: self.device_id(), route, at: send.now });
                let after =
                    after_failure(NotificationStatus::Sending { claimed_at: send.now }, channel, &order, &attempts)?;
                email_authority = matches!(after.next, NextStep::Escalate { email_the_authority: true });
                after.status
            }
            // Nothing can carry it, so the Authority Desk has to show it now.
            (Err(_), None) => {
                email_authority = channel != Channel::Email;
                NotificationStatus::Escalated
            }
        };
        if email_authority {
            email_the_authority(send.authority, send.routes, send.addresses, send.payload);
        }
        let route = route.and_then(route_name);
        let outcome_ref = outcome.as_deref().map_err(|error| *error);
        let attempt = ReminderAttempt { route: route.as_deref(), late, outcome: outcome_ref };
        self.store.record_reminder_attempt_by_device(claim, &attempt, status, Some(self.device_id()))?;
        Ok(Some(Delivery { notification_id: row.notification_id, channel, late, outcome }))
    }

    /// Exports an RFC 5545 `.ics` calendar file for the tender's deadline and internal milestones (FR-30, E-02).
    pub fn export_calendar_ics(&self, workpack_id: WorkpackId) -> Result<String, CommandError> {
        let state = self.service.view(workpack_id)?.state;
        let tender = state.tender.as_ref().ok_or_else(|| CommandError::new(crate::error::ErrorCode::NotFound))?;
        let now = self.clock.now();
        let payload = ExternalPayload::for_tender(tender, now)
            .ok_or_else(|| CommandError::new(crate::error::ErrorCode::Refused))?;
        let deadline_alarms = deadline_reminder_times(&payload.deadline, &payload.deadline.tz);
        let milestones: Vec<MilestoneEntry> = state
            .milestones
            .values()
            .map(|m| MilestoneEntry {
                milestone_id: m.milestone_id,
                due_at: m.due_at,
                alarms: milestone_reminder_times(m.due_at, &payload.deadline),
            })
            .collect();
        let sequence = u32::try_from(state.deadline_changes.len()).unwrap_or(u32::MAX);
        Ok(render_ics(&CalendarRequest {
            tender_id: workpack_id,
            payload: &payload,
            deadline_alarms: &deadline_alarms,
            milestones: &milestones,
            sequence,
            stamped_at: now,
        }))
    }

    /// The in-app alerts of one tender after a fresh look at it. An N-09 leaves the list as soon as it is no longer
    /// true: the item is closed, it has another owner, or the deadline moved. An N-20 leaves it when the bid no longer
    /// asks for that document.
    pub(crate) fn alerts_that_hold(&self, workpack_id: WorkpackId, state: &TenderState) -> PortResult<Vec<InAppAlert>> {
        let now = self.clock.now();
        let _ = self.evaluate_in_app_alerts(workpack_id, now);
        let missing = active_deadline(state).map_or_default(|deadline| missing_items_due(state, deadline, now));
        let expiring = expiring_documents(state);
        let mut alerts = self.store.in_app_alerts(Some(workpack_id))?;
        alerts.retain(|alert| match alert.code.as_str() {
            "N-09" => missing.contains_key(&alert.dedupe_key),
            "N-20" => expiring.contains_key(&alert.dedupe_key),
            _ => true,
        });
        Ok(alerts)
    }

    /// Evaluates missing items that are still open shortly before they are due (E-09/N-09), evidence that expires
    /// within 30 days (N-20) and the end of the retention period (N-18), persisting deduplicated in-app alerts.
    /// Days count where the tender is, as on every screen (ADR-0037).
    pub fn evaluate_in_app_alerts(&self, workpack_id: WorkpackId, now: UtcMillis) -> PortResult<usize> {
        let state = self.service.view(workpack_id).map_err(|_| DATA_DIR_UNAVAILABLE)?.state;
        let today = state.today(now);
        let mut added = 0usize;
        // Before submission only: an item that stayed open in a bid that has gone out is no work any more.
        let deadline = active_deadline(&state);
        let due = deadline.map_or_default(|deadline| countdown(deadline, &deadline.tz, now).in_tender_zone);
        for (dedupe_key, item) in deadline.map_or_default(|deadline| missing_items_due(&state, deadline, now)) {
            let alert = InAppAlert {
                alert_id: self.ids.next(),
                tender_id: Some(workpack_id),
                code: "N-09".to_owned(),
                recipient_key: Some(item.owner_key_id),
                summary: format!("Still missing, due {due}: {}", item.brief),
                created_at: now,
                acknowledged_at: None,
                dedupe_key,
            };
            added += self.raise_alert(&alert)?;
        }
        let thirty_days_later =
            UtcMillis::new(now.get().saturating_add(30 * 86_400_000)).map_or(today, |ts| state.today(ts));
        for (dedupe_key, (req, expires_on)) in expiring_documents(&state) {
            if expires_on < today || expires_on > thirty_days_later {
                continue;
            }
            let clause = req.clause_ref.as_deref().unwrap_or("requirement");
            let alert = InAppAlert {
                alert_id: self.ids.next(),
                tender_id: Some(workpack_id),
                code: "N-20".to_owned(),
                recipient_key: None,
                summary: format!("Evidence for {clause} expires on {expires_on}"),
                created_at: now,
                acknowledged_at: None,
                dedupe_key,
            };
            added += self.raise_alert(&alert)?;
        }
        if let Some(alert) = self.retention_alert(workpack_id, &state, now).map_err(|_| DATA_DIR_UNAVAILABLE)? {
            added += self.raise_alert(&alert)?;
        }
        added += self.raise_publish_and_status_alerts(workpack_id, &state, now)?;
        Ok(added)
    }

    fn raise_publish_and_status_alerts(
        &self,
        workpack_id: WorkpackId,
        state: &kotev_domain::state::TenderState,
        now: UtcMillis,
    ) -> PortResult<usize> {
        let mut added = 0usize;
        for section in state.sections.values() {
            for version in &section.versions {
                let alert = InAppAlert {
                    alert_id: self.ids.next(),
                    tender_id: Some(workpack_id),
                    code: "N-05".to_owned(),
                    recipient_key: None,
                    summary: format!("The {} section has a new version", department_words(section.department)),
                    created_at: now,
                    acknowledged_at: None,
                    dedupe_key: format!("N-05/{workpack_id}/{}", version.version_id),
                };
                added += self.raise_alert(&alert)?;
            }
        }
        let readiness = Rail.compute(state, now);
        let snapshots = self.store.tender_readiness_snapshots(workpack_id)?;
        if let Some((previous, latest)) = last_verdict_change(&snapshots) {
            let held = if latest.blocked { ", and mandatory gates still hold the bid" } else { "" };
            let alert = InAppAlert {
                alert_id: self.ids.next(),
                tender_id: Some(workpack_id),
                code: "N-06".to_owned(),
                recipient_key: None,
                summary: format!("From {} to {}{held}", band_words(previous.band), band_words(latest.band)),
                created_at: now,
                acknowledged_at: None,
                dedupe_key: format!("N-06/{workpack_id}/{:?}/{:?}", previous.band, latest.band),
            };
            added += self.raise_alert(&alert)?;
        }
        if readiness.blocked {
            let alert = InAppAlert {
                alert_id: self.ids.next(),
                tender_id: Some(workpack_id),
                code: "N-07".to_owned(),
                recipient_key: None,
                summary: "The bid does not comply until every mandatory gate is met".to_owned(),
                created_at: now,
                acknowledged_at: None,
                dedupe_key: format!("N-07/{workpack_id}"),
            };
            added += self.raise_alert(&alert)?;
        }
        if state
            .tender
            .as_ref()
            .is_some_and(|tender| tender.status == kotev_domain::tender::TenderStatus::WithAuthority)
        {
            let alert = InAppAlert {
                alert_id: self.ids.next(),
                tender_id: Some(workpack_id),
                code: "N-12".to_owned(),
                recipient_key: None,
                summary: "The Authority is working on the combined draft".to_owned(),
                created_at: now,
                acknowledged_at: None,
                dedupe_key: format!("N-12/{workpack_id}"),
            };
            added += self.raise_alert(&alert)?;
        }
        added += self.raise_release_alerts(workpack_id, state, now)?;
        if state.tender.as_ref().is_some_and(|tender| tender.key_epoch > 1) {
            let epoch = state.tender.as_ref().map_or(1, |tender| tender.key_epoch);
            let alert = InAppAlert {
                alert_id: self.ids.next(),
                tender_id: Some(workpack_id),
                code: "N-13".to_owned(),
                recipient_key: None,
                summary: format!("This tender now uses key number {epoch}"),
                created_at: now,
                acknowledged_at: None,
                dedupe_key: format!("N-13/{workpack_id}/{epoch}"),
            };
            added += self.raise_alert(&alert)?;
        }
        Ok(added)
    }

    fn raise_alert(&self, alert: &InAppAlert) -> PortResult<usize> {
        Ok(usize::from(self.store.record_in_app_alert(alert)?))
    }

    /// N-10 goes to every key holder. N-11 goes to the owner of each section (N-10, N-11).
    fn raise_release_alerts(
        &self,
        workpack_id: WorkpackId,
        state: &kotev_domain::state::TenderState,
        now: UtcMillis,
    ) -> PortResult<usize> {
        let Some(tender) = state.tender.as_ref() else { return Ok(0) };
        if !matches!(tender.status, TenderStatus::Approved | TenderStatus::Submitted) {
            return Ok(0);
        }
        let mut added = 0usize;
        let round = state.approvals.last().map_or(0, |approval| approval.round);
        let released = InAppAlert {
            alert_id: self.ids.next(),
            tender_id: Some(workpack_id),
            code: "N-10".to_owned(),
            recipient_key: None,
            summary: format!("Release approved for {}", tender.title),
            created_at: now,
            acknowledged_at: None,
            dedupe_key: format!("N-10/{workpack_id}/{round}"),
        };
        added += self.raise_alert(&released)?;
        let key_id = self.actor().map_err(|_| DATA_DIR_UNAVAILABLE)?.key_id;
        for section in state.sections.values().filter(|section| section.owner_key_id == key_id) {
            let review = InAppAlert {
                alert_id: self.ids.next(),
                tender_id: Some(workpack_id),
                code: "N-11".to_owned(),
                recipient_key: Some(section.owner_key_id),
                summary: format!("Review the approved release for {}", tender.title),
                created_at: now,
                acknowledged_at: None,
                dedupe_key: review_alert_key(workpack_id, round, section.section_id),
            };
            added += self.raise_alert(&review)?;
        }
        Ok(added)
    }

    /// The reminder rows of one Work Pack, cancelled ones included, as the engine reads them.
    pub fn reminders(&self, workpack_id: WorkpackId) -> PortResult<Vec<NotificationRow>> {
        Ok(self.store.reminders(workpack_id)?.iter().map(engine_row).collect())
    }

    /// Live copies of this Work Pack's reminders placed outside the app.
    pub fn staged_triggers(&self, workpack_id: WorkpackId) -> PortResult<Vec<StagedTrigger>> {
        self.store.live_staged_triggers(workpack_id)
    }

    /// The attempts logged for one reminder, oldest first.
    pub fn reminder_log(&self, notification_id: NotificationId) -> PortResult<Vec<LoggedAttempt>> {
        self.store.reminder_log(notification_id)
    }

    /// Places layers 2 to 4 outside the app and withdraws copies whose rows are no longer due
    /// to fire. A staging failure is left for the next tick.
    fn stage_outside_copies(
        &self,
        workpack_id: WorkpackId,
        rows: &[NotificationRow],
        addresses: &Addresses,
        now: UtcMillis,
    ) {
        let Ok(live) = self.store.live_staged_triggers(workpack_id) else { return };
        let ntfy = self.configured_ntfy();
        for copy in &live {
            if copy.kind == StagedKind::Ics {
                continue;
            }
            let push = (copy.kind == StagedKind::Ntfy).then(|| copy.external_ref.split_once(' ')).flatten();
            let still_needed = rows.iter().any(|row| {
                let topic = addresses.get(&(row.slot.recipient, Channel::Push));
                row.notification_id == copy.notification_id
                    && waits(row.status)
                    && row.slot.scheduled_at > now
                    && push.is_none_or(|(_, staged_on)| topic.is_some_and(|topic| topic == staged_on))
            });
            if still_needed {
                continue;
            }
            if let Some((sequence, staged_on)) = push {
                let Some(route) = ntfy.as_ref() else { continue };
                if route.cancel(staged_on, sequence).is_err() {
                    continue;
                }
            }
            #[cfg(windows)]
            if copy.kind == StagedKind::OsToast && kotev_notify::windows::withdraw_toast(&copy.external_ref).is_err() {
                continue;
            }
            #[cfg(windows)]
            if copy.kind == StagedKind::OsTask {
                continue;
            }
            let _ = self.store.withdraw_trigger(copy.kind, &copy.external_ref, now);
        }

        if let Some(route) = ntfy.as_ref() {
            for row in rows
                .iter()
                .filter(|row| row.slot.channel == Channel::Push && waits(row.status) && row.slot.scheduled_at > now)
            {
                let Some(topic) = addresses.get(&(row.slot.recipient, Channel::Push)) else { continue };
                let sequence = row.notification_id.to_string();
                let Ok(payload) = self.export_payload(workpack_id, now) else { continue };
                if route.schedule(topic, &payload, row.slot.scheduled_at, &sequence).is_ok() {
                    let staged = push_copy(&sequence, topic);
                    let _ = self.store.stage_trigger(row.notification_id, StagedKind::Ntfy, &staged, now);
                }
            }
        }

        let Some(anchor) = rows.iter().find(|row| waits(row.status)) else { return };
        let Ok(ics) = self.export_calendar_ics(workpack_id) else { return };
        let dir = self.data_dir().join("calendars");
        if crate::files::create_private_dir(&dir).is_err() {
            return;
        }
        let path = dir.join(format!("{workpack_id}.ics"));
        if crate::files::write_atomically(&path, ics.as_bytes()).is_err() {
            return;
        }
        let uid = format!("{workpack_id}-deadline@kotev-iq");
        let _ = self.store.stage_trigger(anchor.notification_id, StagedKind::Ics, &uid, now);

        #[cfg(windows)]
        self.stage_windows_toasts(rows, now);
    }

    #[cfg(windows)]
    fn stage_windows_toasts(&self, rows: &[NotificationRow], now: UtcMillis) {
        for row in rows.iter().filter(|row| waits(row.status) && row.slot.scheduled_at > now) {
            let tag = kotev_notify::toast_tag(&row.dedupe_key());
            let Ok(payload) = self.export_payload(row.slot.tender_id, row.slot.scheduled_at) else { continue };
            let body = kotev_notify::external_message(&payload);
            if kotev_notify::windows::stage_toast(&tag, &body, row.slot.scheduled_at).is_ok() {
                let _ = self.store.stage_trigger(row.notification_id, StagedKind::OsToast, &tag, now);
            }
        }
    }

    #[cfg(windows)]
    fn stage_os_task(&self, now: UtcMillis) {
        let Ok(workpacks) = self.workpacks() else { return };
        let mut next = None;
        let mut anchor = None;
        for workpack_id in workpacks {
            let Ok(rows) = self.reminders(workpack_id) else { continue };
            for row in rows {
                if matches!(row.status, NotificationStatus::Scheduled | NotificationStatus::Failed { .. })
                    && row.slot.scheduled_at > now
                    && next.is_none_or(|at| row.slot.scheduled_at < at)
                {
                    next = Some(row.slot.scheduled_at);
                    anchor = Some(row.notification_id);
                }
            }
        }
        let Some(at) = next else {
            let _ = kotev_notify::windows::withdraw_task();
            let _ = self.store.withdraw_trigger(StagedKind::OsTask, kotev_notify::windows::TASK_NAME, now);
            return;
        };
        let Ok(exe) = std::env::current_exe() else { return };
        if kotev_notify::windows::stage_task(&exe, at).is_ok()
            && let Some(notification_id) = anchor
        {
            let _ =
                self.store.stage_trigger(notification_id, StagedKind::OsTask, kotev_notify::windows::TASK_NAME, now);
        }
    }

    fn export_payload(&self, workpack_id: WorkpackId, now: UtcMillis) -> Result<ExternalPayload, CommandError> {
        let state = self.service.view(workpack_id)?.state;
        let tender = state.tender.as_ref().ok_or_else(|| CommandError::new(crate::error::ErrorCode::NotFound))?;
        ExternalPayload::for_tender(tender, now).ok_or_else(|| CommandError::new(crate::error::ErrorCode::Refused))
    }

    fn configured_ntfy(&self) -> Option<NtfyRoute> {
        let timeout = Duration::from_secs(15);
        if let Some(settings) = self.load_route_settings() {
            let secrets = self.load_route_secrets().unwrap_or_default();
            return settings.ntfy_url.and_then(|url| NtfyRoute::new(&url, secrets.ntfy_token, timeout).ok());
        }
        let url = std::env::var("KOTEV_NTFY_URL").ok()?;
        let token = std::env::var("KOTEV_NTFY_TOKEN").ok().filter(|token| !token.trim().is_empty());
        NtfyRoute::new(&url, token, timeout).ok()
    }

    fn apply(&self, decided: &Tick, now: UtcMillis) -> PortResult<()> {
        let create: Vec<NewReminder> = decided
            .create
            .iter()
            .map(|new| NewReminder {
                slot: store_slot(&new.slot),
                generation: new.generation,
                dedupe_key: new.dedupe_key(),
            })
            .collect();
        self.store.apply_reminder_tick(&decided.cancel, &decided.escalate, &create, now)
    }

    /// Claims a due in-app or OS row for this PC's key holder and raises the matching alert.
    /// This PC has no show-now toast, so an OS row is shown in the app and logged as in-app.
    fn deliver_local(
        &self,
        workpack_id: WorkpackId,
        row: &NotificationRow,
        late: bool,
        state: &kotev_domain::state::TenderState,
        now: UtcMillis,
    ) -> Result<Option<Delivery>, CommandError> {
        if row.slot.recipient != self.actor()?.key_id {
            return Ok(None);
        }
        let Some(claim) = self.store.claim_reminder(row.notification_id, now)? else { return Ok(None) };
        let (code, summary) = match row.slot.reminder {
            Reminder::Deadline => ("N-01", "Submission deadline reminder".to_owned()),
            Reminder::Milestone(milestone_id) => (
                "N-03",
                state.milestones.get(&milestone_id).map_or_else(
                    || "Milestone reminder".to_owned(),
                    |milestone| format!("Milestone reminder: {}", milestone.name),
                ),
            ),
        };
        self.raise_alert(&InAppAlert {
            alert_id: self.ids.next(),
            tender_id: Some(workpack_id),
            code: code.to_owned(),
            recipient_key: Some(row.slot.recipient),
            summary,
            created_at: now,
            acknowledged_at: None,
            dedupe_key: format!("{code}/{}", row.notification_id),
        })?;
        let attempt = ReminderAttempt { route: Some("in_app"), late, outcome: Ok("in-app") };
        self.store.record_reminder_attempt_by_device(
            claim,
            &attempt,
            NotificationStatus::Sent,
            Some(self.device_id()),
        )?;
        Ok(Some(Delivery {
            notification_id: row.notification_id,
            channel: row.slot.channel,
            late,
            outcome: Ok("in-app".to_owned()),
        }))
    }

    fn attempts(&self, notification_id: NotificationId) -> PortResult<Vec<Attempt>> {
        let local_device = self.device_id();
        let logged = self.store.reminder_log(notification_id)?;
        Ok(logged
            .into_iter()
            .filter_map(|attempt| {
                let route = serde_json::from_value(serde_json::Value::String(attempt.route?)).ok()?;
                Some(Attempt { device_id: attempt.device_id.unwrap_or(local_device), route, at: attempt.at })
            })
            .collect())
    }
}

/// Sends the C-12 payload to the Authority after a non-email reminder has no route left.
/// A missing email route or address leaves the escalation on the Authority Desk.
fn email_the_authority(
    authority: KeyId,
    routes: &[(Route, &dyn NotificationRoute)],
    addresses: &Addresses,
    payload: &ExternalPayload,
) {
    let Some((_, sender)) = routes.iter().find(|(route, _)| *route == Route::Email) else { return };
    let Some(address) = addresses.get(&(authority, Channel::Email)) else { return };
    let _ = sender.send(address, payload);
}

/// The routes, addresses and clock one external send uses.
struct ExternalSend<'a> {
    authority: KeyId,
    routes: &'a [(Route, &'a dyn NotificationRoute)],
    addresses: &'a Addresses,
    payload: &'a ExternalPayload,
    now: UtcMillis,
}

/// A route as `reminder_log.route` spells it: the name serde gives it.
fn route_name(route: Route) -> Option<String> {
    match serde_json::to_value(route) {
        Ok(serde_json::Value::String(name)) => Some(name),
        _ => None,
    }
}

fn engine_row(row: &ReminderRow) -> NotificationRow {
    let slot = row.slot;
    NotificationRow {
        notification_id: row.notification_id,
        slot: Slot {
            scheduled_at: slot.scheduled_at,
            tender_id: slot.tender_id,
            deadline_at: slot.deadline_at,
            reminder: slot.milestone_id.map_or(Reminder::Deadline, Reminder::Milestone),
            channel: slot.channel,
            recipient: slot.recipient,
        },
        generation: row.generation,
        status: row.status,
    }
}

fn store_slot(slot: &Slot) -> ReminderSlot {
    ReminderSlot {
        scheduled_at: slot.scheduled_at,
        tender_id: slot.tender_id,
        deadline_at: slot.deadline_at,
        milestone_id: match slot.reminder {
            Reminder::Deadline => None,
            Reminder::Milestone(milestone_id) => Some(milestone_id),
        },
        channel: slot.channel,
        recipient: slot.recipient,
    }
}

/// This user's KotevIQ data folder: `%LOCALAPPDATA%\KotevIQ` on Windows, under Local and
/// never Roaming, `~/Library/Application Support/KotevIQ` on macOS, and the XDG data folder
/// everywhere else.
pub fn default_data_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("KotevIQ"))
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support/KotevIQ"))
    } else {
        xdg_data_dir(std::env::var_os("XDG_DATA_HOME"), std::env::var_os("HOME"))
    }
}

/// `$XDG_DATA_HOME/KotevIQ`, else `$HOME/.local/share/KotevIQ`. The XDG spec ignores an
/// empty or relative path.
fn xdg_data_dir(data_home: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let absolute = |dir: OsString| Some(PathBuf::from(dir)).filter(|dir| dir.is_absolute());
    let data_home = data_home.and_then(absolute).or_else(|| Some(home.and_then(absolute)?.join(".local/share")));
    Some(data_home?.join("KotevIQ"))
}

impl App {
    /// Persists a key holder's local external notification routes and timezone (never synced).
    pub fn save_notification_address(&self, addr: &StoredNotificationAddress) -> PortResult<()> {
        self.store.save_notification_address(addr)
    }

    pub fn notification_addresses(&self) -> PortResult<Addresses> {
        Ok(addresses_from_rows(&self.store.notification_addresses()?))
    }

    /// The signed-in key holder's local alert addresses. Empty fields mean that channel is off.
    pub fn notification_settings_view(&self) -> Result<NotificationSettingsView, crate::error::CommandError> {
        let actor = self.actor().map_err(crate::error::CommandError::from)?;
        let row = self
            .store
            .notification_addresses()
            .map_err(crate::error::CommandError::from)?
            .into_iter()
            .find(|addr| addr.recipient_key == actor.key_id);
        Ok(match row {
            Some(addr) => NotificationSettingsView {
                email: addr.email,
                push_endpoint: addr.push_endpoint,
                sms_number: addr.sms_number,
                time_zone: addr.time_zone,
                bid_manager: addr.bid_manager,
            },
            None => NotificationSettingsView {
                email: None,
                push_endpoint: None,
                sms_number: None,
                time_zone: self.time_zone.to_string(),
                bid_manager: actor.role == kotev_domain::org::Role::BidManager,
            },
        })
    }

    /// Saves the signed-in key holder's local alert addresses. The window never sends another
    /// person's key.
    pub fn save_notification_settings_view(
        &self,
        email: Option<&str>,
        push_endpoint: Option<&str>,
        sms_number: Option<&str>,
        time_zone: &str,
        bid_manager: bool,
    ) -> Result<NotificationSettingsView, crate::error::CommandError> {
        let actor = self.actor().map_err(crate::error::CommandError::from)?;
        let zone = kotev_domain::time::TzName::parse(time_zone)
            .map_err(|_| crate::error::CommandError::new(crate::error::ErrorCode::Invalid))?;
        let email = clean_optional(email);
        if email.as_deref().is_some_and(|value| !value.contains('@') || value.len() > 200) {
            return Err(crate::error::CommandError::new(crate::error::ErrorCode::Invalid));
        }
        let push_endpoint = clean_optional(push_endpoint);
        let sms_number = clean_optional(sms_number);
        // Later than the last one, also when the clock was set back since. The Authority PC keeps the latest.
        let now = self.clock.now();
        let after_last = |last: StoredNotificationAddress| UtcMillis::new(last.updated_at.get() + 1).unwrap_or(now);
        let updated_at = self.address_of(actor.key_id)?.map_or(now, |last| now.max(after_last(last)));
        self.save_notification_address(&StoredNotificationAddress {
            recipient_key: actor.key_id,
            email,
            push_endpoint,
            sms_number,
            time_zone: zone.to_string(),
            bid_manager,
            updated_at,
        })
        .map_err(crate::error::CommandError::from)?;
        self.publish_alert_address().map_err(crate::error::CommandError::from)?;
        self.notification_settings_view()
    }

    /// FR-32: SMS stays off until the Authority switches it on.
    pub fn sms_enabled_view(&self) -> Result<SmsEnabledView, crate::error::CommandError> {
        if !self.actor().map_err(crate::error::CommandError::from)?.is_authority() {
            return Err(crate::error::CommandError::new(crate::error::ErrorCode::NotAllowed));
        }
        Ok(SmsEnabledView { enabled: self.store.org_policy()?.sms_enabled })
    }

    /// FR-32: the Authority switches SMS on or off for the last 72 hours.
    pub fn set_sms_enabled_view(&self, enabled: bool) -> Result<SmsEnabledView, crate::error::CommandError> {
        if !self.actor().map_err(crate::error::CommandError::from)?.is_authority() {
            return Err(crate::error::CommandError::new(crate::error::ErrorCode::NotAllowed));
        }
        let mut policy = self.store.org_policy()?;
        policy.sms_enabled = enabled;
        self.store.set_org_policy(&policy).map_err(crate::error::CommandError::from)?;
        self.sms_enabled_view()
    }

    /// The named standby PC. A team PC reads the Authority's signed share record first.
    pub fn standby_pc_view(&self) -> Result<StandbyPcView, crate::error::CommandError> {
        let actor = self.actor().map_err(crate::error::CommandError::from)?;
        if !actor.is_authority() {
            self.collect_standby_pc();
        }
        Ok(StandbyPcView { device_id: self.store.org_policy()?.standby_device })
    }

    /// The Authority names a second active PC, or clears the name with `None`.
    pub fn set_standby_pc_view(
        &self,
        device_id: Option<DeviceId>,
    ) -> Result<StandbyPcView, crate::error::CommandError> {
        let actor = self.actor().map_err(crate::error::CommandError::from)?;
        if !actor.is_authority() {
            return Err(crate::error::CommandError::new(crate::error::ErrorCode::NotAllowed));
        }
        if let Some(named) = device_id {
            self.refuse_unusable_standby(actor.device_id, named)?;
        }
        let mut policy = self.store.org_policy()?;
        policy.standby_device = device_id;
        self.store.set_org_policy(&policy).map_err(crate::error::CommandError::from)?;
        self.publish_standby_pc(device_id).map_err(crate::error::CommandError::from)?;
        self.publish_standby_delivery().map_err(crate::error::CommandError::from)?;
        self.standby_pc_view()
    }

    fn refuse_unusable_standby(
        &self,
        authority_device: DeviceId,
        named: DeviceId,
    ) -> Result<(), crate::error::CommandError> {
        if named == authority_device {
            return Err(crate::error::CommandError::new(crate::error::ErrorCode::Refused));
        }
        let directory = self.org.current().map_err(crate::error::CommandError::from)?;
        let usable = directory.entries().iter().any(|entry| {
            entry.device.device_id == named && entry.status == DeviceStatus::Active && entry.role != Role::Authority
        });
        if usable { Ok(()) } else { Err(crate::error::CommandError::new(crate::error::ErrorCode::Refused)) }
    }

    /// Builds configured external delivery routes (`kotev-notify` SMTP, ntfy push, SMS Gateway)
    /// from saved Authority settings, then from the environment. Unconfigured channels fall
    /// through cleanly to escalation.
    pub fn configured_notification_routes(&self) -> Routes {
        let saved = self.load_saved_routes();
        if saved.is_empty() { build_routes_from_env() } else { saved }
    }

    /// Route settings the Authority saved on this PC. Passwords never leave the secret store.
    pub fn notification_routes_view(&self) -> Result<NotificationRoutesView, crate::error::CommandError> {
        if !self.actor().map_err(crate::error::CommandError::from)?.is_authority() {
            return Err(crate::error::CommandError::new(crate::error::ErrorCode::NotAllowed));
        }
        let settings = self.load_route_settings().unwrap_or_default();
        let secrets = self.load_route_secrets().unwrap_or_default();
        let sms_order = effective_sms_order(&settings.sms_order).into_iter().filter_map(route_name).collect();
        Ok(NotificationRoutesView {
            smtp_host: settings.smtp_host,
            smtp_port: settings.smtp_port,
            smtp_user: settings.smtp_user,
            smtp_from: settings.smtp_from,
            smtp_password_set: secrets.smtp_pass.as_ref().is_some_and(|value| !value.is_empty()),
            ntfy_url: settings.ntfy_url,
            ntfy_token_set: secrets.ntfy_token.as_ref().is_some_and(|value| !value.is_empty()),
            sms_url: settings.sms_url,
            sms_user: settings.sms_user,
            sms_password_set: secrets.sms_pass.as_ref().is_some_and(|value| !value.is_empty()),
            modem_port: settings.modem_port,
            sms_order,
            sms_health: self.load_sms_health(),
        })
    }

    /// Runs the SMS route health check on the Authority PC and persists the privacy-safe result.
    pub fn check_sms_health_view(&self) -> Result<SmsHealthView, crate::error::CommandError> {
        if !self.actor().map_err(crate::error::CommandError::from)?.is_authority() {
            return Err(crate::error::CommandError::new(crate::error::ErrorCode::NotAllowed));
        }
        let settings = self.load_route_settings().unwrap_or_default();
        let secrets = self.load_route_secrets().unwrap_or_default();
        self.check_sms_health_with(&settings, &secrets, self.clock.now())
    }

    fn check_sms_health_with(
        &self,
        settings: &RouteSettings,
        secrets: &RouteSecrets,
        now: UtcMillis,
    ) -> Result<SmsHealthView, crate::error::CommandError> {
        let timeout = Duration::from_secs(5);
        let android_gateway = match (
            settings.sms_url.as_deref(),
            settings.sms_user.as_deref(),
            non_empty_secret(secrets.sms_pass.as_deref()),
        ) {
            (Some(url), Some(user), Some(pass)) => {
                match SmsGatewayRoute::new(url, user.to_owned(), pass, timeout).and_then(|route| route.health()) {
                    Ok(()) => RouteHealthStatus::Ok,
                    Err(_) => RouteHealthStatus::Failed,
                }
            }
            _ => RouteHealthStatus::Unconfigured,
        };
        let (modem, modem_signal) = match settings.modem_port.as_deref() {
            Some(port) => {
                match with_modem_lock(port, || ModemRoute::open(port, timeout).and_then(|route| route.signal())) {
                    Ok(rssi) => (RouteHealthStatus::Ok, Some(rssi)),
                    Err(_) => (RouteHealthStatus::Failed, None),
                }
            }
            None => (RouteHealthStatus::Unconfigured, None),
        };
        let view = SmsHealthView { checked_at: Some(now), android_gateway, modem, modem_signal };
        let json = serde_json::to_vec_pretty(&view)
            .map_err(|_| crate::error::CommandError::new(crate::error::ErrorCode::Invalid))?;
        crate::files::write_atomically(&self.data_dir().join(SMS_HEALTH_FILE), &json)
            .map_err(|_| crate::error::CommandError::from(crate::app::DATA_DIR_UNAVAILABLE))?;
        Ok(view)
    }

    fn maybe_run_daily_sms_health_check(&self, now: UtcMillis) {
        if !self.actor().is_ok_and(|actor| actor.role == Role::Authority) {
            return;
        }
        let Some(settings) = self.load_route_settings() else { return };
        let secrets = self.load_route_secrets().unwrap_or_default();
        let gateway_configured = settings.sms_url.is_some()
            && settings.sms_user.is_some()
            && non_empty_secret(secrets.sms_pass.as_deref()).is_some();
        if !gateway_configured && settings.modem_port.is_none() {
            return;
        }
        let due = self
            .load_sms_health()
            .checked_at
            .is_none_or(|last| now.get().abs_diff(last.get()) >= SMS_HEALTH_CHECK_INTERVAL_MS.unsigned_abs());
        if due {
            let _ = self.check_sms_health_with(&settings, &secrets, now);
        }
    }

    fn load_sms_health(&self) -> SmsHealthView {
        let mut view: SmsHealthView =
            crate::app::read_local_json(&self.data_dir().join(SMS_HEALTH_FILE)).ok().flatten().unwrap_or_default();
        if view.modem_signal.is_some_and(|signal| signal > 31) {
            view.modem_signal = None;
            view.modem = RouteHealthStatus::Failed;
        }
        view
    }

    /// Saves reminder routes on the Authority PC. Empty secrets keep the stored ones, and
    /// `sms_order: None` keeps the saved SMS route order.
    pub fn save_notification_routes_view(
        &self,
        input: &NotificationRoutesInput,
    ) -> Result<NotificationRoutesView, crate::error::CommandError> {
        if !self.actor().map_err(crate::error::CommandError::from)?.is_authority() {
            return Err(crate::error::CommandError::new(crate::error::ErrorCode::NotAllowed));
        }
        if input.smtp_port == Some(0) {
            return Err(crate::error::CommandError::new(crate::error::ErrorCode::Invalid));
        }
        let previous = self.load_route_settings().unwrap_or_default();
        let sms_order = match input.sms_order.as_deref() {
            Some(items) => normalize_sms_order(Some(items))?,
            None => effective_sms_order(&previous.sms_order),
        };
        let settings = RouteSettings {
            smtp_host: clean_optional(input.smtp_host.as_deref()),
            smtp_port: input.smtp_port,
            smtp_user: clean_optional(input.smtp_user.as_deref()),
            smtp_from: clean_optional(input.smtp_from.as_deref()),
            ntfy_url: clean_optional(input.ntfy_url.as_deref()),
            sms_url: clean_optional(input.sms_url.as_deref()),
            sms_user: clean_optional(input.sms_user.as_deref()),
            modem_port: clean_optional(input.modem_port.as_deref()),
            sms_order,
        };
        let mut secrets = self.load_route_secrets().unwrap_or_default();
        if let Some(pass) = non_empty_secret(input.smtp_pass.as_deref()) {
            secrets.smtp_pass = Some(pass);
        }
        if let Some(token) = non_empty_secret(input.ntfy_token.as_deref()) {
            secrets.ntfy_token = Some(token);
        }
        let sms_pass_updated = non_empty_secret(input.sms_pass.as_deref()).map(|pass| {
            secrets.sms_pass = Some(pass);
        });
        let sms_changed = settings.sms_url != previous.sms_url
            || settings.sms_user != previous.sms_user
            || settings.modem_port != previous.modem_port
            || sms_pass_updated.is_some();
        let json = serde_json::to_vec_pretty(&settings)
            .map_err(|_| crate::error::CommandError::new(crate::error::ErrorCode::Invalid))?;
        crate::files::write_atomically(&self.data_dir().join(ROUTE_SETTINGS_FILE), &json)
            .map_err(|_| crate::error::CommandError::from(crate::app::DATA_DIR_UNAVAILABLE))?;
        let secret_json = serde_json::to_vec(&secrets)
            .map_err(|_| crate::error::CommandError::new(crate::error::ErrorCode::Invalid))?;
        self.secrets
            .store(crate::secrets::SecretName::NotificationSecrets, &secret_json)
            .map_err(crate::error::CommandError::from)?;
        if sms_changed {
            let _ = fs::remove_file(self.data_dir().join(SMS_HEALTH_FILE));
        }
        self.publish_standby_delivery().map_err(crate::error::CommandError::from)?;
        self.notification_routes_view()
    }

    /// Sends a test message on one saved route to this Authority PC's own address.
    pub fn test_notification_route_view(&self, channel: &str) -> Result<bool, crate::error::CommandError> {
        if !self.actor().map_err(crate::error::CommandError::from)?.is_authority() {
            return Err(crate::error::CommandError::new(crate::error::ErrorCode::NotAllowed));
        }
        let routes = self.configured_notification_routes();
        let wanted = match channel {
            "email" => Route::Email,
            "push" => Route::Push,
            "sms" => routes
                .iter()
                .find(|(route, _)| is_sms_route(*route))
                .map(|(route, _)| *route)
                .ok_or_else(|| crate::error::CommandError::new(crate::error::ErrorCode::Refused))?,
            _ => return Err(CommandError::new(crate::error::ErrorCode::Invalid)),
        };
        let Some((_, sender)) = routes.iter().find(|(route, _)| *route == wanted) else {
            return Err(crate::error::CommandError::new(crate::error::ErrorCode::Refused));
        };
        let settings = self.notification_settings_view()?;
        let recipient = match wanted {
            Route::Email => settings.email,
            Route::Push => settings.push_endpoint,
            Route::SmsAndroid | Route::SmsModem | Route::SmsAggregator => settings.sms_number,
            Route::InApp | Route::OsToast | Route::OsTask => None,
        }
        .ok_or_else(|| crate::error::CommandError::new(crate::error::ErrorCode::Invalid))?;
        let payload = kotev_domain::notification::ExternalPayload {
            tender_title: "KotevIQ route check".to_owned(),
            deadline: kotev_domain::time::Deadline {
                at: self.clock.now(),
                tz: kotev_domain::time::TzName::parse(&settings.time_zone)
                    .map_err(|_| crate::error::CommandError::new(crate::error::ErrorCode::Invalid))?,
            },
            days_remaining: 0,
        };
        sender.send(&recipient, &payload).map_err(crate::error::CommandError::from)?;
        Ok(true)
    }

    fn load_route_settings(&self) -> Option<RouteSettings> {
        crate::app::read_local_json(&self.data_dir().join(ROUTE_SETTINGS_FILE)).ok().flatten()
    }

    fn load_route_secrets(&self) -> Option<RouteSecrets> {
        let bytes = self.secrets.load(crate::secrets::SecretName::NotificationSecrets).ok().flatten()?;
        serde_json::from_slice(&bytes).ok()
    }

    fn load_saved_routes(&self) -> Routes {
        let Some(settings) = self.load_route_settings() else {
            return Routes::new();
        };
        let secrets = self.load_route_secrets().unwrap_or_default();
        build_routes_from_settings(&settings, &secrets)
    }
}

const ROUTE_SETTINGS_FILE: &str = "notification-routes.json";
const SMS_HEALTH_FILE: &str = "sms-health.json";

/// How often the Authority PC automatically checks configured SMS routes.
pub const SMS_HEALTH_CHECK_INTERVAL_MS: i64 = 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RouteHealthStatus {
    #[default]
    Unconfigured,
    Ok,
    Failed,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SmsHealthView {
    pub checked_at: Option<UtcMillis>,
    pub android_gateway: RouteHealthStatus,
    pub modem: RouteHealthStatus,
    pub modem_signal: Option<u8>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NotificationRoutesInput {
    pub smtp_host: Option<String>,
    pub smtp_port: Option<u16>,
    pub smtp_user: Option<String>,
    pub smtp_pass: Option<String>,
    pub smtp_from: Option<String>,
    pub ntfy_url: Option<String>,
    pub ntfy_token: Option<String>,
    pub sms_url: Option<String>,
    pub sms_user: Option<String>,
    pub sms_pass: Option<String>,
    pub modem_port: Option<String>,
    pub sms_order: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct RouteSettings {
    smtp_host: Option<String>,
    smtp_port: Option<u16>,
    smtp_user: Option<String>,
    smtp_from: Option<String>,
    ntfy_url: Option<String>,
    sms_url: Option<String>,
    sms_user: Option<String>,
    modem_port: Option<String>,
    #[serde(default = "default_sms_order")]
    sms_order: Vec<Route>,
}

fn is_sms_route(route: Route) -> bool {
    matches!(route, Route::SmsAndroid | Route::SmsModem | Route::SmsAggregator)
}

fn default_sms_order() -> Vec<Route> {
    DEFAULT_SMS_ROUTES.to_vec()
}

fn effective_sms_order(order: &[Route]) -> Vec<Route> {
    if order.len() == DEFAULT_SMS_ROUTES.len()
        && order.iter().copied().all(is_sms_route)
        && order.iter().enumerate().all(|(i, route)| order.get(..i).is_some_and(|head| !head.contains(route)))
    {
        order.to_vec()
    } else {
        default_sms_order()
    }
}

fn normalize_sms_order(order: Option<&[String]>) -> Result<Vec<Route>, CommandError> {
    let Some(items) = order else {
        return Ok(default_sms_order());
    };
    if items.len() != DEFAULT_SMS_ROUTES.len() {
        return Err(CommandError::new(crate::error::ErrorCode::Invalid));
    }
    let mut parsed = Vec::with_capacity(DEFAULT_SMS_ROUTES.len());
    for item in items {
        let route = parse_route(item)
            .filter(|route| is_sms_route(*route))
            .ok_or_else(|| CommandError::new(crate::error::ErrorCode::Invalid))?;
        if parsed.contains(&route) {
            return Err(CommandError::new(crate::error::ErrorCode::Invalid));
        }
        parsed.push(route);
    }
    Ok(parsed)
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct RouteSecrets {
    smtp_pass: Option<String>,
    ntfy_token: Option<String>,
    sms_pass: Option<String>,
}

/// Route settings the Alerts screen may show. Secrets are only reported as set or unset.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct NotificationRoutesView {
    pub smtp_host: Option<String>,
    pub smtp_port: Option<u16>,
    pub smtp_user: Option<String>,
    pub smtp_from: Option<String>,
    pub smtp_password_set: bool,
    pub ntfy_url: Option<String>,
    pub ntfy_token_set: bool,
    pub sms_url: Option<String>,
    pub sms_user: Option<String>,
    pub sms_password_set: bool,
    pub modem_port: Option<String>,
    pub sms_order: Vec<String>,
    pub sms_health: SmsHealthView,
}

fn non_empty_secret(value: Option<&str>) -> Option<String> {
    value.map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned)
}

fn with_modem_lock<T>(path: &str, work: impl FnOnce() -> T) -> T {
    static LOCKS: OnceLock<Mutex<BTreeMap<String, Arc<Mutex<()>>>>> = OnceLock::new();
    let lock = {
        let mut map = LOCKS.get_or_init(Mutex::default).lock().unwrap_or_else(PoisonError::into_inner);
        map.entry(path.trim().to_owned()).or_insert_with(|| Arc::new(Mutex::new(()))).clone()
    };
    let _guard = lock.lock().unwrap_or_else(PoisonError::into_inner);
    work()
}

struct ManagedModemRoute {
    path: String,
    timeout: Duration,
}

impl std::fmt::Debug for ManagedModemRoute {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ManagedModemRoute").finish_non_exhaustive()
    }
}

impl NotificationRoute for ManagedModemRoute {
    fn channel(&self) -> Channel {
        Channel::Sms
    }

    fn send(&self, recipient: &str, payload: &ExternalPayload) -> PortResult<String> {
        with_modem_lock(&self.path, || ModemRoute::open(&self.path, self.timeout)?.send(recipient, payload))
    }
}

fn build_routes_from_settings(settings: &RouteSettings, secrets: &RouteSecrets) -> Routes {
    let mut routes: Routes = Vec::new();
    let timeout = Duration::from_secs(15);
    if let (Some(host), Some(username), Some(password), Some(from)) =
        (settings.smtp_host.clone(), settings.smtp_user.clone(), secrets.smtp_pass.clone(), settings.smtp_from.clone())
    {
        let port = settings.smtp_port.unwrap_or(587);
        if let Ok(smtp) = SmtpRoute::new(SmtpConfig {
            host,
            port,
            security: SmtpSecurity::StartTls,
            username,
            password,
            from,
            timeout,
        }) {
            routes.push((Route::Email, Arc::new(smtp)));
        }
    }
    if let Some(ntfy_url) = settings.ntfy_url.clone()
        && let Ok(ntfy) = NtfyRoute::new(&ntfy_url, secrets.ntfy_token.clone(), timeout)
    {
        routes.push((Route::Push, Arc::new(ntfy)));
    }
    for sms_route in effective_sms_order(&settings.sms_order) {
        match sms_route {
            Route::SmsAndroid => {
                if let (Some(sms_url), Some(username), Some(password)) =
                    (settings.sms_url.clone(), settings.sms_user.clone(), non_empty_secret(secrets.sms_pass.as_deref()))
                    && let Ok(sms) = SmsGatewayRoute::new(&sms_url, username, password, timeout)
                {
                    routes.push((Route::SmsAndroid, Arc::new(sms)));
                }
            }
            Route::SmsModem => {
                if let Some(path) = non_empty_secret(settings.modem_port.as_deref()) {
                    routes.push((Route::SmsModem, Arc::new(ManagedModemRoute { path, timeout })));
                }
            }
            _ => {}
        }
    }
    routes
}

const ALERT_ADDRESS_PURPOSE: &str = "KotevIQ/alert-address/v1";
const ALERT_ADDRESS_SIGNATURE: &str = "KotevIQ/alert-address/signature/v1";

#[derive(serde::Serialize, serde::Deserialize)]
struct AlertAddressPayload {
    email: Option<String>,
    push_endpoint: Option<String>,
    sms_number: Option<String>,
    time_zone: String,
    bid_manager: bool,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct AlertAddressFile {
    device_id: DeviceId,
    /// The Authority PC that can open it, and when its owner saved it. The PC of the owner reads both to know when to
    /// seal it again. The signature covers them, so nobody can pass an older file off as the latest one.
    sealed_for: DeviceId,
    saved_at: UtcMillis,
    key_id: KeyId,
    sealed: String,
    signature: Signature,
}

fn address_purpose(authority: DeviceId, key_id: KeyId) -> Framed {
    Framed::new(ALERT_ADDRESS_PURPOSE, &[&authority.get().get().into_bytes(), &key_id.get().get().into_bytes()])
}

fn address_signature_message(
    device_id: DeviceId,
    sealed_for: DeviceId,
    saved_at: UtcMillis,
    key_id: KeyId,
    sealed: &str,
) -> Framed {
    Framed::new(
        ALERT_ADDRESS_SIGNATURE,
        &[
            &device_id.get().get().into_bytes(),
            &sealed_for.get().get().into_bytes(),
            &saved_at.get().to_be_bytes(),
            &key_id.get().get().into_bytes(),
            sealed.as_bytes(),
        ],
    )
}

impl AlertAddressFile {
    fn is_signed_by(&self, device: &DevicePublic) -> bool {
        let Self { device_id, sealed_for, saved_at, key_id, sealed, signature } = self;
        let message = address_signature_message(*device_id, *sealed_for, *saved_at, *key_id, sealed);
        device.ed25519_public.verify(&message, signature).is_ok()
    }
}

pub(crate) const ALERT_ADDRESS_PREFIX: &str = "alert-address-";

fn alert_address_path(dir: &Path, key_id: KeyId) -> PathBuf {
    dir.join(format!("{ALERT_ADDRESS_PREFIX}{key_id}.json"))
}

impl App {
    fn address_of(&self, key_id: KeyId) -> PortResult<Option<StoredNotificationAddress>> {
        Ok(self.store.notification_addresses()?.into_iter().find(|row| row.recipient_key == key_id))
    }

    /// Writes this key holder's alert address into the shared folder, sealed to the Authority.
    fn publish_alert_address(&self) -> PortResult<()> {
        let actor = self.actor()?;
        let Some(row) = self.address_of(actor.key_id)? else { return Ok(()) };
        let directory = self.org.current()?;
        // The key passed to somebody else, whose own PC writes this file now.
        if !directory
            .entries()
            .iter()
            .any(|e| e.device.device_id == actor.device_id && e.status == DeviceStatus::Active)
        {
            return Ok(());
        }
        let authority = directory.authority_device().ok_or(crate::app::NOT_LISTED)?;
        let recipient = directory.device(authority)?.ok_or(crate::app::NOT_LISTED)?;
        let payload = serde_json::to_vec(&AlertAddressPayload {
            email: row.email,
            push_endpoint: row.push_endpoint,
            sms_number: row.sms_number,
            time_zone: row.time_zone,
            bid_manager: row.bid_manager,
        })
        .map_err(|_| PortError::new(PortErrorKind::Invalid, "alert address"))?;
        let sealed =
            seal_bytes(&recipient, &address_purpose(authority, actor.key_id), &payload, self.entropy.as_ref())?;
        let message = address_signature_message(actor.device_id, authority, row.updated_at, actor.key_id, &sealed);
        let signature = self.identity.sign(&message);
        let bytes = serde_json::to_vec(&AlertAddressFile {
            device_id: actor.device_id,
            sealed_for: authority,
            saved_at: row.updated_at,
            key_id: actor.key_id,
            sealed,
            signature,
        })
        .map_err(|_| PortError::new(PortErrorKind::Invalid, "alert address"))?;
        fs::write(alert_address_path(&self.workpack_dir(), actor.key_id), bytes)
            .map_err(|_| PortError::new(PortErrorKind::Unavailable, "alert address folder"))
    }

    /// Seals the address again when the shared copy is gone, is older than the saved one, was not signed by this PC, or
    /// is for an Authority PC that has been replaced.
    fn repair_alert_address(&self) -> PortResult<()> {
        let actor = self.actor()?;
        let (authority, own) = (self.org.current()?.authority_device(), self.device_public()?);
        let shared = read_small_json::<AlertAddressFile>(&alert_address_path(&self.workpack_dir(), actor.key_id));
        let saved_at = self.address_of(actor.key_id)?.map(|row| row.updated_at);
        let is_current = |file: AlertAddressFile| {
            let is_latest = file.key_id == actor.key_id && Some(file.saved_at) == saved_at;
            is_latest && Some(file.sealed_for) == authority && file.is_signed_by(&own)
        };
        if shared.is_some_and(is_current) {
            return Ok(());
        }
        self.publish_alert_address()
    }

    /// The Authority PC opens every signed alert address in the shared folder into its local store.
    fn collect_shared_alert_addresses(&self) {
        let Ok(actor) = self.actor() else { return };
        if actor.role != Role::Authority {
            return;
        }
        let _turn = self.alert_addresses.lock().unwrap_or_else(PoisonError::into_inner);
        let Ok(directory) = self.org.current() else { return };
        let Some(authority) = directory.authority_device() else { return };
        // A key without a PC in use was withdrawn, or waits for its next holder. Every pass looks, so an address also goes
        // when the app stopped in the middle of the ceremony.
        // A PC that cannot read who was withdrawn takes no address in, until it can.
        let Some(withdrawn) = self.withdrawn() else { return };
        let in_use: BTreeMap<DeviceId, &DirectoryEntry> = directory
            .entries()
            .iter()
            .filter(|entry| entry.status == DeviceStatus::Active && !withdrawn.holds(entry))
            .map(|entry| (entry.device.device_id, entry))
            .collect();
        let _ = self.store.keep_notification_addresses(&in_use.values().map(|entry| entry.key_id).collect());
        let Ok(known) = self.store.notification_addresses() else { return };
        for listed in in_use.values() {
            let path = alert_address_path(&self.workpack_dir(), listed.key_id);
            let Some(file) = read_small_json::<AlertAddressFile>(&path) else { continue };
            let is_theirs = file.device_id == listed.device.device_id && file.key_id == listed.key_id;
            // An older file that somebody put back does not replace the address that this PC has read since.
            let is_old = known.iter().any(|row| row.recipient_key == file.key_id && row.updated_at > file.saved_at);
            if !is_theirs || is_old || !file.is_signed_by(&listed.device) {
                continue;
            }
            let Ok(plain) = open_bytes(&self.identity, &address_purpose(authority, file.key_id), &file.sealed) else {
                continue;
            };
            let Ok(payload) = serde_json::from_slice::<AlertAddressPayload>(&plain) else { continue };
            let _ = self.store.save_notification_address(&StoredNotificationAddress {
                recipient_key: file.key_id,
                email: payload.email,
                push_endpoint: payload.push_endpoint,
                sms_number: payload.sms_number,
                time_zone: payload.time_zone,
                bid_manager: payload.bid_manager,
                updated_at: file.saved_at,
            });
        }
    }
}

pub(crate) const STANDBY_PC_FILE: &str = "standby-pc.json";
const STANDBY_PC_SIGNATURE: &str = "KotevIQ/standby-pc/signature/v1";

#[derive(serde::Serialize, serde::Deserialize)]
struct StandbyPcFile {
    signer_device_id: DeviceId,
    device_id: Option<DeviceId>,
    updated_at: i64,
    signature: Signature,
}

fn standby_signature_message(signer: DeviceId, named: Option<DeviceId>, updated_at: i64) -> Framed {
    let signer_bytes = signer.get().get().into_bytes();
    let flag = [u8::from(named.is_some())];
    let named_bytes = named.map_or([0; 16], |id| id.get().get().into_bytes());
    let updated = updated_at.to_be_bytes();
    Framed::new(STANDBY_PC_SIGNATURE, &[&signer_bytes, &flag, &named_bytes, &updated])
}

pub(crate) const STANDBY_DELIVERY_FILE: &str = "standby-delivery.json";
const STANDBY_DELIVERY_PURPOSE: &str = "KotevIQ/standby-delivery/v1";
const STANDBY_DELIVERY_SIGNATURE: &str = "KotevIQ/standby-delivery/signature/v1";

#[derive(serde::Serialize, serde::Deserialize)]
struct StandbyAddress {
    recipient_key: KeyId,
    email: Option<String>,
    push_endpoint: Option<String>,
    sms_number: Option<String>,
    time_zone: String,
    bid_manager: bool,
    updated_at: i64,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct StandbyDeliveryPayload {
    settings: RouteSettings,
    secrets: RouteSecrets,
    addresses: Vec<StandbyAddress>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct StandbyDeliveryFile {
    signer_device_id: DeviceId,
    device_id: DeviceId,
    sealed: String,
    updated_at: i64,
    signature: Signature,
}

fn standby_delivery_purpose(authority: DeviceId, named: DeviceId) -> Framed {
    Framed::new(STANDBY_DELIVERY_PURPOSE, &[&authority.get().get().into_bytes(), &named.get().get().into_bytes()])
}

fn standby_delivery_signature(signer: DeviceId, named: DeviceId, updated_at: i64, sealed: &str) -> Framed {
    Framed::new(
        STANDBY_DELIVERY_SIGNATURE,
        &[
            &signer.get().get().into_bytes(),
            &named.get().get().into_bytes(),
            &updated_at.to_be_bytes(),
            sealed.as_bytes(),
        ],
    )
}

impl App {
    fn publish_standby_pc(&self, device_id: Option<DeviceId>) -> PortResult<()> {
        let actor = self.actor()?;
        let updated_at = self.clock.now().get();
        let signature = self.identity.sign(&standby_signature_message(actor.device_id, device_id, updated_at));
        let bytes =
            serde_json::to_vec(&StandbyPcFile { signer_device_id: actor.device_id, device_id, updated_at, signature })
                .map_err(|_| PortError::new(PortErrorKind::Invalid, "standby pc"))?;
        crate::files::write_atomically(&self.workpack_dir().join(STANDBY_PC_FILE), &bytes)
            .map_err(|_| PortError::new(PortErrorKind::Unavailable, "standby pc folder"))
    }

    fn collect_standby_pc(&self) {
        let Ok(directory) = self.org.current() else { return };
        let Some(authority) = directory.authority_device() else { return };
        let Ok(bytes) = fs::read(self.workpack_dir().join(STANDBY_PC_FILE)) else { return };
        let Ok(file) = serde_json::from_slice::<StandbyPcFile>(&bytes) else { return };
        if file.signer_device_id != authority {
            return;
        }
        let Some(listed) = directory.entries().iter().find(|item| item.device.device_id == authority) else {
            return;
        };
        if listed.status != DeviceStatus::Active {
            return;
        }
        let message = standby_signature_message(file.signer_device_id, file.device_id, file.updated_at);
        if listed.device.ed25519_public.verify(&message, &file.signature).is_err() {
            return;
        }
        if let Some(named) = file.device_id {
            let usable = directory.entries().iter().any(|entry| {
                entry.device.device_id == named && entry.status == DeviceStatus::Active && entry.role != Role::Authority
            });
            if !usable {
                return;
            }
        }
        let Ok(mut policy) = self.store.org_policy() else { return };
        if policy.standby_device == file.device_id {
            return;
        }
        policy.standby_device = file.device_id;
        let _ = self.store.set_org_policy(&policy);
    }

    /// Seals the Authority routes and collected addresses to the named standby PC.
    fn publish_standby_delivery(&self) -> PortResult<()> {
        let actor = self.actor()?;
        if actor.role != Role::Authority {
            return Ok(());
        }
        let path = self.workpack_dir().join(STANDBY_DELIVERY_FILE);
        let Some(named) = self.store.org_policy()?.standby_device else {
            let _ = fs::remove_file(&path);
            return Ok(());
        };
        let directory = self.org.current()?;
        let recipient = directory.device(named)?.ok_or(crate::app::NOT_LISTED)?;
        let mut settings = self.load_route_settings().unwrap_or_default();
        settings.modem_port = None;
        let addresses = self
            .store
            .notification_addresses()?
            .into_iter()
            .map(|row| StandbyAddress {
                recipient_key: row.recipient_key,
                email: row.email,
                push_endpoint: row.push_endpoint,
                sms_number: row.sms_number,
                time_zone: row.time_zone,
                bid_manager: row.bid_manager,
                updated_at: row.updated_at.get(),
            })
            .collect();
        let payload =
            StandbyDeliveryPayload { settings, secrets: self.load_route_secrets().unwrap_or_default(), addresses };
        let plain =
            serde_json::to_vec(&payload).map_err(|_| PortError::new(PortErrorKind::Invalid, "standby delivery"))?;
        let sealed =
            seal_bytes(&recipient, &standby_delivery_purpose(actor.device_id, named), &plain, self.entropy.as_ref())?;
        let updated_at = self.clock.now().get();
        let signature = self.identity.sign(&standby_delivery_signature(actor.device_id, named, updated_at, &sealed));
        let bytes = serde_json::to_vec(&StandbyDeliveryFile {
            signer_device_id: actor.device_id,
            device_id: named,
            sealed,
            updated_at,
            signature,
        })
        .map_err(|_| PortError::new(PortErrorKind::Invalid, "standby delivery"))?;
        crate::files::write_atomically(&path, &bytes)
            .map_err(|_| PortError::new(PortErrorKind::Unavailable, "standby delivery folder"))
    }

    /// The named standby PC opens the sealed routes and addresses into its local store.
    fn collect_standby_delivery(&self) {
        let Ok(actor) = self.actor() else { return };
        if actor.role == Role::Authority {
            return;
        }
        let Ok(policy) = self.store.org_policy() else { return };
        if policy.standby_device != Some(actor.device_id) {
            self.forget_standby_delivery(actor.key_id);
            return;
        }
        let Ok(directory) = self.org.current() else { return };
        let Some(authority) = directory.authority_device() else { return };
        let Ok(bytes) = fs::read(self.workpack_dir().join(STANDBY_DELIVERY_FILE)) else { return };
        let Ok(file) = serde_json::from_slice::<StandbyDeliveryFile>(&bytes) else { return };
        if file.signer_device_id != authority || file.device_id != actor.device_id {
            return;
        }
        let Some(listed) = directory.entries().iter().find(|item| item.device.device_id == authority) else {
            return;
        };
        if listed.status != DeviceStatus::Active {
            return;
        }
        let message = standby_delivery_signature(file.signer_device_id, file.device_id, file.updated_at, &file.sealed);
        if listed.device.ed25519_public.verify(&message, &file.signature).is_err() {
            return;
        }
        let Ok(plain) = open_bytes(&self.identity, &standby_delivery_purpose(authority, actor.device_id), &file.sealed)
        else {
            return;
        };
        let Ok(mut payload) = serde_json::from_slice::<StandbyDeliveryPayload>(&plain) else { return };
        payload.settings.modem_port = None;
        let Ok(json) = serde_json::to_vec_pretty(&payload.settings) else { return };
        if crate::files::write_atomically(&self.data_dir().join(ROUTE_SETTINGS_FILE), &json).is_err() {
            return;
        }
        let Ok(secret_json) = serde_json::to_vec(&payload.secrets) else { return };
        if self.secrets.store(crate::secrets::SecretName::NotificationSecrets, &secret_json).is_err() {
            return;
        }
        // An address that the Authority's PC forgot is forgotten here too. The own one never comes from there, because the
        // Authority's copy can be older than what was saved on this PC.
        let kept = payload.addresses.iter().map(|row| row.recipient_key).chain([actor.key_id]).collect();
        let _ = self.store.keep_notification_addresses(&kept);
        for row in payload.addresses.into_iter().filter(|row| row.recipient_key != actor.key_id) {
            let Ok(updated_at) = UtcMillis::new(row.updated_at) else { continue };
            let _ = self.store.save_notification_address(&StoredNotificationAddress {
                recipient_key: row.recipient_key,
                email: row.email,
                push_endpoint: row.push_endpoint,
                sms_number: row.sms_number,
                time_zone: row.time_zone,
                bid_manager: row.bid_manager,
                updated_at,
            });
        }
    }

    /// A PC that is no longer the standby keeps neither the addresses of others nor the accounts that send.
    fn forget_standby_delivery(&self, own: KeyId) {
        let _ = self.store.keep_notification_addresses(&[own].into());
        let settings = self.data_dir().join(ROUTE_SETTINGS_FILE);
        // The file was written first and goes last, so the next pass tries again after an error.
        if settings.exists() && self.secrets.delete(crate::secrets::SecretName::NotificationSecrets).is_ok() {
            let _ = fs::remove_file(settings);
        }
    }

    fn publishes_reminder_attempts(&self) -> bool {
        self.actor().is_ok_and(|actor| {
            actor.role == Role::Authority
                || self.store.org_policy().ok().and_then(|policy| policy.standby_device) == Some(actor.device_id)
        })
    }

    fn publish_reminder_attempts(&self) -> PortResult<()> {
        let actor = self.actor()?;
        let mut attempts = Vec::new();
        for workpack_id in self.workpacks()? {
            for row in self.reminders(workpack_id)? {
                if !row.slot.channel.is_external() {
                    continue;
                }
                for logged in self.store.reminder_log(row.notification_id)? {
                    if logged.device_id.is_some_and(|device| device != actor.device_id) {
                        continue;
                    }
                    attempts.push(PublishedAttempt {
                        dedupe_key: row.dedupe_key(),
                        device_id: logged.device_id.unwrap_or(actor.device_id),
                        route: logged.route,
                        at: logged.at.get(),
                    });
                }
            }
        }
        let updated_at = self.clock.now().get();
        let attempts_json =
            serde_json::to_vec(&attempts).map_err(|_| PortError::new(PortErrorKind::Invalid, "reminder attempts"))?;
        let signature = self.identity.sign(&attempts_signature_message(actor.device_id, updated_at, &attempts_json));
        let bytes =
            serde_json::to_vec(&AttemptLogFile { signer_device_id: actor.device_id, attempts, updated_at, signature })
                .map_err(|_| PortError::new(PortErrorKind::Invalid, "reminder attempts"))?;
        crate::files::write_atomically(&reminder_attempts_path(&self.workpack_dir(), actor.device_id), &bytes)
            .map_err(|_| PortError::new(PortErrorKind::Unavailable, "reminder attempts folder"))
    }

    fn authority_attempts_for(&self, dedupe_key: &str) -> Vec<Attempt> {
        let Ok(directory) = self.org.current() else { return Vec::new() };
        let Some(authority) = directory.authority_device() else { return Vec::new() };
        let Ok(bytes) = fs::read(reminder_attempts_path(&self.workpack_dir(), authority)) else { return Vec::new() };
        let Ok(file) = serde_json::from_slice::<AttemptLogFile>(&bytes) else { return Vec::new() };
        if file.signer_device_id != authority {
            return Vec::new();
        }
        let Some(listed) = directory.entries().iter().find(|item| item.device.device_id == authority) else {
            return Vec::new();
        };
        if listed.status != DeviceStatus::Active {
            return Vec::new();
        }
        let Ok(attempts_json) = serde_json::to_vec(&file.attempts) else { return Vec::new() };
        let message = attempts_signature_message(file.signer_device_id, file.updated_at, &attempts_json);
        if listed.device.ed25519_public.verify(&message, &file.signature).is_err() {
            return Vec::new();
        }
        file.attempts
            .into_iter()
            .filter(|attempt| attempt.dedupe_key == dedupe_key && attempt.device_id == authority)
            .filter_map(|attempt| {
                let at = UtcMillis::new(attempt.at).ok()?;
                let route = attempt.route.as_deref().and_then(parse_route).unwrap_or(Route::Email);
                Some(Attempt { device_id: attempt.device_id, route, at })
            })
            .collect()
    }
}

const ATTEMPTS_SIGNATURE: &str = "KotevIQ/reminder-attempts/signature/v1";

#[derive(serde::Serialize, serde::Deserialize)]
struct PublishedAttempt {
    dedupe_key: String,
    device_id: DeviceId,
    route: Option<String>,
    at: i64,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct AttemptLogFile {
    signer_device_id: DeviceId,
    attempts: Vec<PublishedAttempt>,
    updated_at: i64,
    signature: Signature,
}

pub(crate) const REMINDER_ATTEMPTS_PREFIX: &str = "reminder-attempts-";

fn reminder_attempts_path(dir: &Path, device_id: DeviceId) -> PathBuf {
    dir.join(format!("{REMINDER_ATTEMPTS_PREFIX}{device_id}.json"))
}

fn attempts_signature_message(signer: DeviceId, updated_at: i64, attempts_json: &[u8]) -> Framed {
    let signer_bytes = signer.get().get().into_bytes();
    let updated = updated_at.to_be_bytes();
    Framed::new(ATTEMPTS_SIGNATURE, &[&signer_bytes, &updated, attempts_json])
}

fn parse_route(name: &str) -> Option<Route> {
    serde_json::from_value(serde_json::Value::String(name.to_owned())).ok()
}

fn addresses_from_rows(rows: &[StoredNotificationAddress]) -> Addresses {
    let mut out = Addresses::new();
    for row in rows {
        if let Some(email) = row.email.as_deref().filter(|v| !v.trim().is_empty()) {
            out.insert((row.recipient_key, Channel::Email), email.to_owned());
        }
        if let Some(push) = row.push_endpoint.as_deref().filter(|v| !v.trim().is_empty()) {
            out.insert((row.recipient_key, Channel::Push), push.to_owned());
        }
        if let Some(sms) = row.sms_number.as_deref().filter(|v| !v.trim().is_empty()) {
            out.insert((row.recipient_key, Channel::Sms), sms.to_owned());
        }
    }
    out
}

pub fn build_routes_from_env() -> Routes {
    let mut routes: Routes = Vec::new();
    let timeout = Duration::from_secs(15);

    if let (Ok(host), Ok(username), Ok(password), Ok(from)) = (
        std::env::var("KOTEV_SMTP_HOST"),
        std::env::var("KOTEV_SMTP_USER"),
        std::env::var("KOTEV_SMTP_PASS"),
        std::env::var("KOTEV_SMTP_FROM"),
    ) {
        let security = match std::env::var("KOTEV_SMTP_SECURITY").as_deref() {
            Ok("implicit_tls") => SmtpSecurity::ImplicitTls,
            Ok("loopback_plaintext") => SmtpSecurity::LoopbackPlaintext,
            _ => SmtpSecurity::StartTls,
        };
        let default_port = match security {
            SmtpSecurity::ImplicitTls => 465,
            SmtpSecurity::StartTls => 587,
            SmtpSecurity::LoopbackPlaintext => 1025,
        };
        let port = std::env::var("KOTEV_SMTP_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(default_port);
        if let Ok(smtp) = SmtpRoute::new(SmtpConfig { host, port, security, username, password, from, timeout }) {
            routes.push((Route::Email, Arc::new(smtp)));
        }
    }

    if let Ok(ntfy_url) = std::env::var("KOTEV_NTFY_URL") {
        let token = std::env::var("KOTEV_NTFY_TOKEN").ok().filter(|t| !t.trim().is_empty());
        if let Ok(ntfy) = NtfyRoute::new(&ntfy_url, token, timeout) {
            routes.push((Route::Push, Arc::new(ntfy)));
        }
    }

    if let (Ok(sms_url), Ok(username), Ok(password)) = (
        std::env::var("KOTEV_SMS_GATEWAY_URL"),
        std::env::var("KOTEV_SMS_GATEWAY_USER"),
        std::env::var("KOTEV_SMS_GATEWAY_PASS"),
    ) && let Ok(sms) = SmsGatewayRoute::new(&sms_url, username, password, timeout)
    {
        routes.push((Route::SmsAndroid, Arc::new(sms)));
    }

    if let Ok(modem_port) = std::env::var("KOTEV_SMS_MODEM_PORT")
        && let Some(path) = non_empty_secret(Some(&modem_port))
    {
        routes.push((Route::SmsModem, Arc::new(ManagedModemRoute { path, timeout })));
    }

    routes
}

/// The `--deliver-due` run. It exits with failure when the app cannot start, which is always
/// in a build with no secret store.
pub(crate) fn run_headless() -> ExitCode {
    let started = default_data_dir()
        .ok_or(StartError::Port(DATA_DIR_UNAVAILABLE))
        .and_then(|dir| Config::load(&dir).map_err(StartError::from))
        .and_then(|config| App::start_headless(&config));
    let app = match started {
        Ok(app) => app,
        // The window is open and runs the same pass, so this is no failure to note.
        Err(StartError::DataFolderInUse) => return ExitCode::from(DATA_FOLDER_IN_USE),
        Err(_) => return ExitCode::FAILURE,
    };
    app.diagnostics().record(Event::ReminderRunStarted);
    let routes = app.configured_notification_routes();
    let route_refs: Vec<(Route, &dyn NotificationRoute)> =
        routes.iter().map(|(route, sender)| (*route, sender.as_ref())).collect();
    match app.pass(&route_refs, &Addresses::new()).failure {
        None => ExitCode::SUCCESS,
        Some(_) => ExitCode::FAILURE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn n_06_a_band_that_another_formula_moved_is_no_news() {
        let point = |band, model| TenderReadinessPoint {
            score_bp: 8_300,
            band,
            blocked: false,
            others_bp: Some(8_300),
            open_gates: Some(0),
            model,
            counts: None,
            change: None,
            computed_at: UtcMillis::new(0).unwrap(),
        };
        let moved = |points: &[TenderReadinessPoint]| last_verdict_change(points).is_some();
        assert!(moved(&[point(Band::Go, 2), point(Band::Intermediate, 2)]));
        assert!(!moved(&[point(Band::Go, 1), point(Band::Intermediate, 2)]));
        assert!(!moved(&[point(Band::Go, 2), point(Band::Go, 2)]));
        assert!(!moved(&[point(Band::Go, 2)]));
    }

    // The XDG folder is a Unix rule, and "/data/ama" is not an absolute path on Windows.
    #[cfg(unix)]
    #[test]
    fn the_xdg_data_folder_is_kotev_iq_in_xdg_data_home_or_else_in_home_local_share() {
        let dir = |data_home: Option<&str>, home: Option<&str>| {
            xdg_data_dir(data_home.map(OsString::from), home.map(OsString::from))
        };
        let under_home = Some(PathBuf::from("/home/ama/.local/share/KotevIQ"));
        assert_eq!(dir(Some("/data/ama"), Some("/home/ama")), Some(PathBuf::from("/data/ama/KotevIQ")));
        assert_eq!(dir(None, Some("/home/ama")), under_home);
        assert_eq!(dir(Some(""), Some("/home/ama")), under_home, "an empty XDG_DATA_HOME counts as unset");
        assert_eq!(dir(Some("data"), Some("/home/ama")), under_home, "the XDG spec ignores a relative path");
        assert_eq!(dir(None, None), None);
        assert_eq!(dir(None, Some("")), None);
        if cfg!(target_os = "linux") {
            assert!(default_data_dir().is_some_and(|dir| dir.ends_with("KotevIQ")), "Linux uses the XDG folder");
        }
    }
}
