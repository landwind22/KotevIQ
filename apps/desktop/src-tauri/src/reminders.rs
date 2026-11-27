//! Reminder layer 3: the headless `--deliver-due` run that a per-user scheduled task starts
//! while the app is closed. It opens the store with the user's own keys, sends what is due
//! through the configured routes, and exits.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;

use kotev_app::ports::{LocalPolicy as _, NotificationRoute, PortError, PortErrorKind};
use kotev_deadline::plan::{Audience, NotificationRow, Recipient};
use kotev_deadline::schedule::tick;
use kotev_domain::ids::{KeyId, NotificationId};
use kotev_domain::notification::ExternalPayload;
use kotev_domain::org::Role;
use kotev_domain::tender::Channel;
use kotev_domain::time::UtcMillis;

use crate::app::{App, Config, DATA_DIR_UNAVAILABLE, StartError};
use crate::error::CommandError;

/// The argument the scheduled task passes.
pub const DELIVER_DUE_FLAG: &str = "--deliver-due";

/// No route is configured for the row's channel, or no address for its recipient.
pub const NO_ROUTE: PortError = PortError::new(PortErrorKind::NotFound, "no route or address for this channel");

/// Where each key holder receives each external channel. The organisation keeps it; it is
/// never synced.
pub type Addresses = BTreeMap<(KeyId, Channel), String>;

/// One send attempt, for the caller to record in the reminder log.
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
    /// Sends every external reminder row due at `now` through the route for its channel.
    ///
    /// Which rows are due is `kotev_deadline::schedule::tick`: only for a confirmed deadline
    /// that has not passed, only to a recipient the audience still includes, and never an SMS
    /// in quiet hours. Each message carries only the three fields C-12 allows. Nothing is
    /// recorded here; the caller writes each [`Delivery`] to the reminder log.
    pub fn deliver_due(
        &self,
        rows: &[NotificationRow],
        routes: &[&dyn NotificationRoute],
        addresses: &Addresses,
        now: UtcMillis,
    ) -> Result<Vec<Delivery>, CommandError> {
        let directory = self.org.current()?;
        let sms_enabled = self.store.org_policy()?.sms_enabled;
        let mut deliveries = Vec::new();
        for workpack_id in self.workpacks()? {
            let state = self.service.view(workpack_id)?.state;
            let (Some(tender), Some(authority)) = (
                state.tender.as_ref(),
                directory.entries().iter().find(|e| e.role == Role::Authority).map(|e| e.key_id),
            ) else {
                continue;
            };
            let Some(payload) = ExternalPayload::for_tender(tender, now) else { continue };
            // shortcut: recipients' own zones and the Bid Manager's opt-in are not stored yet, so
            // the Authority alone receives reminders in the deadline's zone; read both from the
            // organisation's settings once they exist.
            let audience = Audience {
                authority: Recipient { key_id: authority, tz: payload.deadline.tz.clone() },
                bid_manager: None,
            };
            // shortcut: the tick's cancel, escalate and create lists are dropped, because kotev-store
            // has no notification API yet; apply them in one transaction before sending once it has.
            for row in tick(rows, &state, &audience, sms_enabled, now).send {
                let Some(stored) = rows.iter().find(|r| r.notification_id == row.notification_id) else { continue };
                let channel = stored.slot.channel;
                if !channel.is_external() {
                    continue;
                }
                let route = routes.iter().find(|route| route.channel() == channel);
                let outcome = match (route, addresses.get(&(stored.slot.recipient, channel))) {
                    (Some(route), Some(address)) => route.send(address, &payload),
                    _ => Err(NO_ROUTE),
                };
                deliveries.push(Delivery { notification_id: row.notification_id, channel, late: row.late, outcome });
            }
        }
        Ok(deliveries)
    }
}

/// This user's KotevIQ data folder: `%LOCALAPPDATA%\KotevIQ` on Windows, under Local and
/// never Roaming, and `~/Library/Application Support/KotevIQ` on macOS.
pub fn default_data_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("KotevIQ"))
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support/KotevIQ"))
    } else {
        None
    }
}

/// The `--deliver-due` run. It exits with failure when the app cannot start, which on Linux
/// is always, because there is no secret store.
pub(crate) fn run_headless() -> ExitCode {
    let started = default_data_dir()
        .ok_or(StartError::Port(DATA_DIR_UNAVAILABLE))
        .and_then(|dir| Config::load(&dir).map_err(StartError::from))
        .and_then(|config| App::start(&config));
    let Ok(app) = started else { return ExitCode::FAILURE };
    // shortcut: kotev-store has no API for the notification table and the routes' settings are
    // not stored yet, so this run has no rows and no routes. Read the rows, build the routes
    // from kotev-notify, and record each Delivery once the store can list and log them.
    match app.deliver_due(&[], &[], &Addresses::new(), app.clock.now()) {
        Ok(_) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}
