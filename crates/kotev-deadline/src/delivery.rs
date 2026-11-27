//! After a failed attempt: retry, move to the next route, or escalate (delivery rules). And
//! the standby sender rule, which lets a second PC cover for the Authority's.

use kotev_domain::DomainError;
use kotev_domain::ids::DeviceId;
use kotev_domain::notification::{DeliveryStep, MAX_RETRY_WAIT_MS, NotificationStatus, max_attempts};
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
// A longer interval would be cut short by `NotificationStatus::as_of`.
const _: () = assert!(EMAIL_RETRY_AFTER_MS <= MAX_RETRY_WAIT_MS && SMS_RETRY_AFTER_MS <= MAX_RETRY_WAIT_MS);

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
    /// The row's new status: `failed` with the retry time while a retry is pending, `escalated`
    /// once none is left. Storing it is what lets whichever process looks next make the retry.
    pub status: NotificationStatus,
    pub next: NextStep,
}

/// The route the row's next attempt takes, worked out from its log alone, so a process that
/// starts after a crash picks the same route the stopped one would have.
///
/// `routes` is the configured order for the row's channel and `attempts` the row's log, oldest
/// first. A row never tried takes the first route. A route is tried up to [`max_attempts`]
/// times for the channel; then the first route in `routes` that has not been tried takes over.
/// `None` when every route is spent, which means the row is escalated.
pub fn next_route(channel: Channel, routes: &[Route], attempts: &[Attempt]) -> Option<Route> {
    let Some(last) = attempts.last() else { return routes.first().copied() };
    let tries = u32::try_from(attempts.iter().filter(|a| a.route == last.route).count()).unwrap_or(u32::MAX);
    if tries < max_attempts(channel) {
        return Some(last.route);
    }
    routes.iter().copied().find(|route| !attempts.iter().any(|a| a.route == *route))
}

/// What follows a failed attempt on a row that was `sending`.
///
/// `attempts` is the row's log, oldest first, ending with the attempt that just failed. The
/// next route is [`next_route`]'s. The same route is tried again after the channel's retry
/// interval; a route that takes over goes at once; when none is left the row is escalated.
/// Record the attempt and the returned status in one transaction, so a crash leaves either the
/// claim, which lapses, or the failure with its retry time.
///
/// Fails with `WrongNotificationState` when the row is not `sending`, or when `attempts` is
/// empty, since then there is no failure to act on.
pub fn after_failure(
    status: NotificationStatus,
    channel: Channel,
    routes: &[Route],
    attempts: &[Attempt],
) -> Result<AfterFailure, DomainError> {
    let (NotificationStatus::Sending { .. }, Some(last)) = (status, attempts.last()) else {
        return Err(DomainError::WrongNotificationState);
    };
    let Some(route) = next_route(channel, routes, attempts) else {
        return Ok(AfterFailure {
            status: status.after(DeliveryStep::Escalate)?,
            next: NextStep::Escalate { email_the_authority: channel != Channel::Email },
        });
    };
    let at = if route == last.route {
        // Only email and SMS are tried more than once.
        let delay = if channel == Channel::Email { EMAIL_RETRY_AFTER_MS } else { SMS_RETRY_AFTER_MS };
        UtcMillis::new(last.at.get().saturating_add(delay)).unwrap_or(last.at)
    } else {
        last.at
    };
    Ok(AfterFailure {
        status: status.after(DeliveryStep::Failed { retry_at: at })?,
        next: NextStep::Retry { route, at },
    })
}

/// Whether a standby PC sends `row`, one of the rows [`tick`](crate::schedule::tick) sends on
/// that PC: an external reminder at least fifteen minutes past its time, with no attempt from
/// the Authority's PC in the synced log, that the standby has not already sent or claimed. A
/// standby whose own claim lapsed, or whose own try failed, sends again. A rare duplicate, when
/// the Authority's attempt has not synced yet, is better than a missed deadline.
pub fn standby_may_send(row: &NotificationRow, log: &[Attempt], authority_device: DeviceId, now: UtcMillis) -> bool {
    row.slot.channel.is_external()
        && matches!(row.status.as_of(now), NotificationStatus::Scheduled | NotificationStatus::Failed { .. })
        && now.get() - row.slot.scheduled_at.get() >= STANDBY_WAIT_MS
        && !log.iter().any(|a| a.device_id == authority_device)
}
