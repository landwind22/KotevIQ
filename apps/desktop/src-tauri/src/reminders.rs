//! Reminder layer 3: the headless `--deliver-due` run that a per-user scheduled task starts
//! while the app is closed, and the same pass on a timer while the window is open. Each pass
//! syncs, ticks each Work Pack, sends what is due through the configured routes and records each
//! attempt.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use kotev_app::ports::{LocalPolicy as _, NotificationRoute, PortError, PortErrorKind, PortResult};
use kotev_deadline::delivery::{Attempt, Route, after_failure, next_route};
use kotev_deadline::plan::{
    Audience, NotificationRow, Recipient, Reminder, Slot, deadline_reminder_times, milestone_reminder_times,
};
use kotev_deadline::schedule::{LATE_AFTER_MS, Tick, tick};
use kotev_domain::ids::{KeyId, NotificationId, WorkpackId};
use kotev_domain::notification::{ExternalPayload, NotificationStatus};
use kotev_domain::org::Role;
use kotev_domain::tender::Channel;
use kotev_domain::time::{TzName, UtcMillis};
use kotev_notify::email::{SmtpConfig, SmtpRoute, SmtpSecurity};
use kotev_notify::ics::{CalendarRequest, MilestoneEntry, calendar as render_ics};
use kotev_notify::ntfy::NtfyRoute;
use kotev_notify::sms_gateway::SmsGatewayRoute;
use kotev_store::{
    InAppAlert, LoggedAttempt, NewReminder, ReminderAttempt, ReminderRow, ReminderSlot, StoredNotificationAddress,
};

use crate::app::{App, Config, DATA_DIR_UNAVAILABLE, StartError};
use crate::error::CommandError;
use crate::views::PassView;

/// The argument the scheduled task passes.
pub const DELIVER_DUE_FLAG: &str = "--deliver-due";

/// The exit code of a run that found the data folder in use, by the app's window or another run:
/// sysexits' `EX_TEMPFAIL`, try again later. That run synced and sent nothing (ADR-0045).
pub const DATA_FOLDER_IN_USE: u8 = 75;

/// No route is configured for the row's channel, or no address for its recipient.
pub const NO_ROUTE: PortError = PortError::new(PortErrorKind::NotFound, "no route or address for this channel");

/// Where each key holder receives each external channel. The organisation keeps it; it is
/// never synced.
pub type Addresses = BTreeMap<(KeyId, Channel), String>;

/// The routes a pass sends through, in the order each channel tries them.
pub type Routes = Vec<(Route, Arc<dyn NotificationRoute>)>;

/// How often the window runs a pass: the deadline engine's own one-minute tick.
pub const WINDOW_TICK: Duration = Duration::from_secs(60);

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
            let routes: Vec<(Route, &dyn NotificationRoute)> =
                routes.iter().map(|(route, sender)| (*route, sender.as_ref())).collect();
            loop {
                if app.check_unlocked().is_ok() {
                    app.pass(&routes, &addresses);
                }
                if stopped.recv_timeout(every) != Err(RecvTimeoutError::Timeout) {
                    break;
                }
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
    /// come due (FR-23). What the pass found stays for [`Self::sync_status`] until the next pass.
    pub(crate) fn pass(&self, routes: &[(Route, &dyn NotificationRoute)], addresses: &Addresses) -> PassView {
        let at = self.clock.now();
        let synced = self.sync().map_err(CommandError::from);
        let clock_offset = synced.as_ref().ok().and_then(|report| report.clock_offset_ms);
        let offline = synced.as_ref().map_or_else(
            |err| err.code == crate::error::ErrorCode::Unavailable,
            |report| report.offline || report.pushed.stopped.is_some_and(|e| e.kind == PortErrorKind::Unavailable),
        );
        let delivered = self.deliver_due(routes, addresses, self.clock.now());
        let found = PassView::of(at, &synced, &delivered);
        if !self.store_is_sealed() {
            *self.lock_last_clock_offset() = clock_offset;
            *self.lock_last_sync_offline() = offline;
            *self.lock_last_pass() = Some(found);
        }
        found
    }

    /// Ticks every Work Pack at `now` and sends each external reminder that is due.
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
        let bid_manager =
            stored_addrs.iter().find(|a| a.bid_manager && a.recipient_key != authority).map(|a| Recipient {
                key_id: a.recipient_key,
                tz: TzName::parse(&a.time_zone).unwrap_or_else(|_| payload.deadline.tz.clone()),
            });
        let audience = Audience { authority: Recipient { key_id: authority, tz: authority_tz }, bid_manager };
        let mut deliveries = Vec::new();
        let mut rows = self.reminders(workpack_id)?;
        let mut decided = tick(&rows, &state, &audience, sms_enabled, now);
        self.apply(&decided, now)?;
        if !decided.create.is_empty() {
            rows = self.reminders(workpack_id)?;
            decided = tick(&rows, &state, &audience, sms_enabled, now);
            self.apply(&decided, now)?;
        }
        for due in decided.send {
            let Some(row) = rows.iter().find(|r| r.notification_id == due.notification_id) else { continue };
            let channel = row.slot.channel;
            if !channel.is_external() {
                continue;
            }
            let Some(claim) = self.store.claim_reminder(row.notification_id, now)? else { continue };
            let mut attempts = self.attempts(row.notification_id)?;
            let order: Vec<Route> =
                routes.iter().filter(|(_, sender)| sender.channel() == channel).map(|(route, _)| *route).collect();
            let target = next_route(channel, &order, &attempts)
                .and_then(|next| routes.iter().find(|(route, _)| *route == next))
                .zip(effective_addresses.get(&(row.slot.recipient, channel)));
            let (route, outcome) = match target {
                Some(((route, sender), address)) => (Some(*route), sender.send(address, &payload)),
                None => (None, Err(NO_ROUTE)),
            };
            // shortcut: an escalation does not email the Authority (`NextStep::Escalate`), because
            // no route for that email is configured; send it once the routes' settings exist.
            let status = match (&outcome, route) {
                (Ok(_), _) => NotificationStatus::Sent,
                (Err(_), Some(route)) => {
                    attempts.push(Attempt { device_id: self.device_id(), route, at: now });
                    after_failure(NotificationStatus::Sending { claimed_at: now }, channel, &order, &attempts)?.status
                }
                // Nothing can carry it, so the Authority Desk has to show it now.
                (Err(_), None) => NotificationStatus::Escalated,
            };
            let route = route.and_then(route_name);
            let outcome_ref = outcome.as_deref().map_err(|error| *error);
            let attempt = ReminderAttempt { route: route.as_deref(), late: due.late, outcome: outcome_ref };
            self.store.record_reminder_attempt_by_device(claim, &attempt, status, Some(self.device_id()))?;
            deliveries.push(Delivery { notification_id: row.notification_id, channel, late: due.late, outcome });
        }
        let _ = self.evaluate_in_app_alerts(workpack_id, now);
        Ok(deliveries)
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

    /// Evaluates overdue missing items (E-09/N-09), expiring evidence within 30 days (N-20),
    /// and upcoming shred windows within 7 days (N-18), persisting deduplicated in-app alerts.
    pub fn evaluate_in_app_alerts(&self, workpack_id: WorkpackId, now: UtcMillis) -> PortResult<usize> {
        let state = self.service.view(workpack_id).map_err(|_| DATA_DIR_UNAVAILABLE)?.state;
        let today = now.date_in(&self.time_zone);
        let mut added = 0usize;
        for item in state.missing_items.values() {
            if item.status.is_open()
                && let Some(due) = item.due_date
                && today > due
            {
                let alert = InAppAlert {
                    alert_id: self.ids.next(),
                    tender_id: Some(workpack_id),
                    code: "N-09".to_owned(),
                    recipient_key: Some(item.owner_key_id),
                    summary: format!("Missing item overdue since {due}: {}", item.brief),
                    created_at: now,
                    acknowledged_at: None,
                    dedupe_key: format!("N-09/{}/{}", item.item_id, due),
                };
                if self.store.record_in_app_alert(&alert)? {
                    added += 1;
                }
            }
        }
        let thirty_days_later =
            UtcMillis::new(now.get().saturating_add(30 * 86_400_000)).map_or(today, |ts| ts.date_in(&self.time_zone));
        for req in state.requirements.values() {
            if !req.is_live() {
                continue;
            }
            for ev in &req.evidence {
                if let Some(exp) = ev.expires_on
                    && exp >= today
                    && exp <= thirty_days_later
                {
                    let alert = InAppAlert {
                        alert_id: self.ids.next(),
                        tender_id: Some(workpack_id),
                        code: "N-20".to_owned(),
                        recipient_key: None,
                        summary: format!(
                            "Evidence for {} expires on {exp}",
                            req.clause_ref.as_deref().unwrap_or("requirement")
                        ),
                        created_at: now,
                        acknowledged_at: None,
                        dedupe_key: format!("N-20/{}/{exp}", req.req_id),
                    };
                    if self.store.record_in_app_alert(&alert)? {
                        added += 1;
                    }
                }
            }
        }
        if let Some(tender) = state.tender.as_ref()
            && let Some(until) = tender.retention_until
        {
            let seven_days = 7 * 86_400_000_i64;
            if until.get().saturating_sub(now.get()) <= seven_days && until.get() > now.get() {
                let alert = InAppAlert {
                    alert_id: self.ids.next(),
                    tender_id: Some(workpack_id),
                    code: "N-18".to_owned(),
                    recipient_key: None,
                    summary: format!("Scheduled retention shred approaches for {}", tender.title),
                    created_at: now,
                    acknowledged_at: None,
                    dedupe_key: format!("N-18/{workpack_id}/{}", until.get()),
                };
                if self.store.record_in_app_alert(&alert)? {
                    added += 1;
                }
            }
        }
        Ok(added)
    }

    /// The reminder rows of one Work Pack, cancelled ones included, as the engine reads them.
    pub fn reminders(&self, workpack_id: WorkpackId) -> PortResult<Vec<NotificationRow>> {
        Ok(self.store.reminders(workpack_id)?.iter().map(engine_row).collect())
    }

    /// The attempts logged for one reminder, oldest first.
    pub fn reminder_log(&self, notification_id: NotificationId) -> PortResult<Vec<LoggedAttempt>> {
        self.store.reminder_log(notification_id)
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

    /// Builds configured external delivery routes (`kotev-notify` SMTP, ntfy push, SMS Gateway)
    /// from local runtime configuration. Unconfigured channels fall through cleanly to escalation.
    pub fn configured_notification_routes(&self) -> Routes {
        build_routes_from_env()
    }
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
        Err(StartError::DataFolderInUse) => return ExitCode::from(DATA_FOLDER_IN_USE),
        Err(_) => return ExitCode::FAILURE,
    };
    let routes = app.configured_notification_routes();
    let route_refs: Vec<(Route, &dyn NotificationRoute)> =
        routes.iter().map(|(route, sender)| (*route, sender.as_ref())).collect();
    match app.pass(&route_refs, &Addresses::new()).failure {
        None => ExitCode::SUCCESS,
        Some(_) => ExitCode::FAILURE,
    }
}

// The XDG folder is a Unix rule, and "/data/ama" is not an absolute path on Windows.
#[cfg(all(test, unix))]
mod tests {
    use super::*;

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
