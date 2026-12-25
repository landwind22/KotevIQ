//! The ways a reminder leaves the PC: the `.ics` calendar file, email over the organisation's
//! own SMTP account, phone push through its own ntfy server, and SMS through its own Android
//! phone or USB modem.
//!
//! Every message is built from an [`ExternalPayload`], so it carries the tender title, the
//! deadline and the days remaining, and nothing else but fixed wording and the phrase
//! [`ACTION_NEEDED`] (rule C-12). Errors map to a [`PortError`](kotev_app::ports::PortError)
//! kind with a fixed context, so a recipient, a password or a server reply never reaches a log.
//!
//! What runs where, by the specification's four layers:
//! - Layer 1, the app's own scheduler: the routes in [`email`], [`ntfy`], [`sms_gateway`] and
//!   [`modem`] implement `NotificationRoute`.
//! - Layer 4, the off-PC backstops: [`ics`] writes the calendar file, and
//!   [`ntfy::NtfyRoute::schedule`] stages a push on the ntfy server with a sequence ID that
//!   [`ntfy::NtfyRoute::cancel`] withdraws.
//! - Layers 2 and 3, Windows scheduled toasts and the Task Scheduler entry, live in [`windows`]
//!   behind `cfg(windows)`. The toast tag is a hash of the row's `dedupe_key`, and the task
//!   name is [`windows::TASK_NAME`]. Each staged copy is recorded in `staged_trigger` so a
//!   moved deadline withdraws it.

pub mod email;
pub mod ics;
pub mod modem;
pub mod ntfy;
pub mod sms;
pub mod sms_gateway;
#[cfg(windows)]
pub mod windows;

mod http;

use jiff::Timestamp;
use jiff::fmt::strtime;
use jiff::tz::TimeZone;
use kotev_domain::notification::{ACTION_NEEDED, ExternalPayload};
use kotev_domain::time::{Deadline, UtcMillis};

/// The deadline as every message writes it, in the tender's zone: "10 Mar 2027, 16:00 WAT".
pub(crate) fn when(deadline: &Deadline) -> String {
    // `TzName` and `UtcMillis` were validated on construction; the fallbacks are unreachable.
    let zone = TimeZone::get(deadline.tz.as_str()).unwrap_or(TimeZone::UTC);
    let at = Timestamp::from_millisecond(deadline.at.get()).unwrap_or(Timestamp::UNIX_EPOCH);
    strtime::format("%-d %b %Y, %H:%M %Z", &at.to_zoned_datetime(zone)).unwrap_or_else(|_| deadline.tz.to_string())
}

pub(crate) fn days_left(days: i32) -> String {
    if days == 1 { "1 day left".to_owned() } else { format!("{days} days left") }
}

/// "Pipeline EPC closes 10 Mar 2027, 16:00 WAT, 3 days left. Action needed in KotevIQ."
pub(crate) fn sentence(title: &str, payload: &ExternalPayload) -> String {
    format!("{title} closes {}, {}. {ACTION_NEEDED}.", when(&payload.deadline), days_left(payload.days_remaining))
}

/// The C-12 sentence every outside copy carries.
#[must_use]
pub fn external_message(payload: &ExternalPayload) -> String {
    sentence(&one_line(&payload.tender_title), payload)
}

/// A toast tag Windows will accept: the SHA-256 of `dedupe_key`, as 64 hex characters.
#[must_use]
pub fn toast_tag(dedupe_key: &str) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(dedupe_key.as_bytes()))
}

/// The payload as it reads at another instant: same title and deadline, days counted from `at`.
pub(crate) fn at_instant(payload: &ExternalPayload, at: UtcMillis) -> ExternalPayload {
    ExternalPayload { days_remaining: payload.deadline.days_remaining(at), ..payload.clone() }
}

/// The title on one line: control characters, line breaks included, become single spaces.
pub(crate) fn one_line(title: &str) -> String {
    title.split(char::is_control).filter(|part| !part.trim().is_empty()).map(str::trim).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_toast_tag_fits_the_windows_limit() {
        let tag = super::toast_tag("tender/N-01/deadline/1/os/recipient/2/0");
        assert_eq!(tag.len(), 64);
        assert!(tag.bytes().all(|b| b.is_ascii_hexdigit()));
    }
}
