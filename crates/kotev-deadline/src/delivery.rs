//! After a failed attempt: retry, move to the next route, or escalate (delivery rules). And
//! the standby sender rule, which lets a second PC cover for the Authority's.

use kotev_domain::DomainError;
use kotev_domain::ids::DeviceId;
use kotev_domain::notification::{DeliveryStep, NotificationStatus, max_attempts};
use kotev_domain::tender::Channel;
use kotev_domain::time::UtcMillis;
use serde::{Deserialize, Serialize};

use crate::MINUTE_MS;
use crate::plan::NotificationRow;

/// The way one attempt left the PC, as `reminder_log.route` records it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Route {
    InApp,
    OsToast,
    OsTask,
    Email,
    Push,
    /// Route A: SMS Gateway for Android on the office phone.
    SmsAndroid,
    /// Route B: a USB modem on the Authority's PC.
    SmsModem,
    /// Route C: a paid aggregator.
    SmsAggregator,
}

/// The default SMS route order: A, then B, then C. The Authority can change it.
pub const DEFAULT_SMS_ROUTES: [Route; 3] = [Route::SmsAndroid, Route::SmsModem, Route::SmsAggregator];

/// Email is tried three times over thirty minutes.
pub const EMAIL_RETRY_AFTER_MS: i64 = 15 * MINUTE_MS;
/// The specification gives no SMS interval. Five minutes leaves time for both tries and the
/// next route while the reminder still matters.
pub const SMS_RETRY_AFTER_MS: i64 = 5 * MINUTE_MS;

/// The standby PC waits this long after `scheduled_at` for the Authority's PC to try.
pub const STANDBY_WAIT_MS: i64 = 15 * MINUTE_MS;

/// One entry of the synced reminder log for a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attempt {
    /// The PC that made the attempt.
    pub device_id: DeviceId,
    pub route: Route,
    pub at: UtcMillis,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NextStep {
    /// Claim the row again at `at` and send it through `route`. A retry of an SMS whose first
    /// try was allowed is part of the same send, so quiet hours do not hold it back.
    Retry { route: Route, at: UtcMillis },
    /// Every try on every route failed. The Authority Desk shows the failure and, unless the
    /// failed channel was email itself, an email goes to the Authority.
    Escalate { email_the_authority: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AfterFailure {
    /// The row's new status: `failed` while a retry is pending, `escalated` once none is left.
    pub status: NotificationStatus,
    pub next: NextStep,
}

/// What follows a failed attempt on a row that was `sending`.
///
/// `routes` is the configured order for the row's channel. `attempts` is the row's log,
/// oldest first, ending with the attempt that just failed. A route is tried up to
/// [`max_attempts`] times for the channel; then the first route in `routes` that has not been
/// tried takes over at once; when none is left the row is escalated.
///
/// Fails with `WrongNotificationState` when the row is not `sending`, or when `attempts` is
/// empty, since then there is no failure to act on.
pub fn after_failure(
    status: NotificationStatus,
    channel: Channel,
    routes: &[Route],
    attempts: &[Attempt],
) -> Result<AfterFailure, DomainError> {
    let failed = status.after(DeliveryStep::Failed)?;
    let last = attempts.last().ok_or(DomainError::WrongNotificationState)?;
    let tries = u32::try_from(attempts.iter().filter(|a| a.route == last.route).count()).unwrap_or(u32::MAX);
    if tries < max_attempts(channel) {
        // Only email and SMS are tried more than once.
        let delay = if channel == Channel::Email { EMAIL_RETRY_AFTER_MS } else { SMS_RETRY_AFTER_MS };
        let at = UtcMillis::new(last.at.get().saturating_add(delay)).unwrap_or(last.at);
        return Ok(AfterFailure { status: failed, next: NextStep::Retry { route: last.route, at } });
    }
    if let Some(route) = routes.iter().find(|r| !attempts.iter().any(|a| a.route == **r)) {
        return Ok(AfterFailure { status: failed, next: NextStep::Retry { route: *route, at: last.at } });
    }
    Ok(AfterFailure {
        status: failed.after(DeliveryStep::Escalate)?,
        next: NextStep::Escalate { email_the_authority: channel != Channel::Email },
    })
}

/// Whether a standby PC sends `row` now: an external reminder that is still scheduled, at
/// least fifteen minutes past its time, with no attempt from the Authority's PC in the synced
/// log. A rare duplicate, when the Authority's attempt has not synced yet, is better than a
/// missed deadline.
pub fn standby_may_send(row: &NotificationRow, log: &[Attempt], authority_device: DeviceId, now: UtcMillis) -> bool {
    row.slot.channel.is_external()
        && row.status == NotificationStatus::Scheduled
        && now.get() - row.slot.scheduled_at.get() >= STANDBY_WAIT_MS
        && !log.iter().any(|a| a.device_id == authority_device)
}
