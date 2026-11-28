//! The RFC 5545 calendar file (FR-30): the submission deadline and the internal milestones,
//! with an alarm at each reminder time. It is the primary channel, because the calendar app
//! fires its alarms even when the PC that wrote the file is off.
//!
//! Each entry has a stable UID, so importing a newer file replaces the entry instead of adding
//! one. Every text field carries only the tender title, the deadline, the days remaining and
//! the phrase "Action needed in KotevIQ" (C-12). A milestone's name stays in the app.
//!
//! Written by hand rather than with the `icalendar` crate. Version 0.17.17 escapes and folds
//! correctly, but it stamps DTSTAMP from the system clock and gives every alarm a random UID, so
//! the same reminders produce a different file each time. Here the file is a pure function of
//! its input, and the rules (CRLF, folding at 75 octets on a character boundary, TEXT escaping,
//! UTC times, absolute alarm triggers) fit in a page.

use jiff::Timestamp;
use jiff::fmt::strtime;
use kotev_domain::ids::{MilestoneId, WorkpackId};
use kotev_domain::notification::{ACTION_NEEDED, ExternalPayload};
use kotev_domain::time::UtcMillis;

use crate::{at_instant, sentence, when};

/// A milestone entry: when it is due and when its alarms fire. The alarm times come from
/// `kotev_deadline::plan::milestone_reminder_times`, so the calendar and the scheduler agree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MilestoneEntry {
    pub milestone_id: MilestoneId,
    pub due_at: UtcMillis,
    pub alarms: Vec<UtcMillis>,
}

/// Everything one calendar file holds.
#[derive(Debug, Clone, Copy)]
pub struct CalendarRequest<'a> {
    pub tender_id: WorkpackId,
    pub payload: &'a ExternalPayload,
    /// The N-01 times, from `kotev_deadline::plan::deadline_reminder_times`.
    pub deadline_alarms: &'a [UtcMillis],
    pub milestones: &'a [MilestoneEntry],
    /// Must grow every time the file is written again, for example after a moved deadline
    /// (handler E-02), so calendar apps take the new file over the old one.
    pub sequence: u32,
    /// When the file is written.
    pub stamped_at: UtcMillis,
}

/// The `.ics` file, with CRLF line ends and lines folded at 75 octets.
pub fn calendar(request: &CalendarRequest<'_>) -> String {
    let payload = request.payload;
    let mut lines = vec![
        "BEGIN:VCALENDAR".to_owned(),
        "VERSION:2.0".to_owned(),
        "PRODID:-//KotevIQ//Deadline reminders//EN".to_owned(),
        "CALSCALE:GREGORIAN".to_owned(),
        "METHOD:PUBLISH".to_owned(),
    ];
    let title = &payload.tender_title;
    let event = Event {
        uid: format!("{}-deadline@kotev-iq", request.tender_id),
        at: payload.deadline.at,
        summary: format!("{title} closes {}", when(&payload.deadline)),
        description: format!("{title} closes {}. {ACTION_NEEDED}.", when(&payload.deadline)),
        alarms: request.deadline_alarms,
    };
    event.write(&mut lines, request, payload);
    for milestone in request.milestones {
        let event = Event {
            uid: format!("{}-{}@kotev-iq", request.tender_id, milestone.milestone_id),
            at: milestone.due_at,
            summary: format!("{title}: {ACTION_NEEDED}"),
            description: sentence(title, &at_instant(payload, milestone.due_at)),
            alarms: &milestone.alarms,
        };
        event.write(&mut lines, request, payload);
    }
    lines.push("END:VCALENDAR".to_owned());
    lines.iter().fold(String::new(), |mut file, line| {
        file.push_str(&fold(line));
        file.push_str("\r\n");
        file
    })
}

struct Event<'a> {
    uid: String,
    at: UtcMillis,
    summary: String,
    description: String,
    alarms: &'a [UtcMillis],
}

impl Event<'_> {
    fn write(&self, lines: &mut Vec<String>, request: &CalendarRequest<'_>, payload: &ExternalPayload) {
        lines.extend([
            "BEGIN:VEVENT".to_owned(),
            format!("UID:{}", self.uid),
            format!("SEQUENCE:{}", request.sequence),
            format!("DTSTAMP:{}", utc(request.stamped_at)),
            format!("DTSTART:{}", utc(self.at)),
            format!("SUMMARY:{}", escape(&self.summary)),
            format!("DESCRIPTION:{}", escape(&self.description)),
            "TRANSP:TRANSPARENT".to_owned(),
        ]);
        for alarm in self.alarms {
            lines.extend([
                "BEGIN:VALARM".to_owned(),
                "ACTION:DISPLAY".to_owned(),
                format!("TRIGGER;VALUE=DATE-TIME:{}", utc(*alarm)),
                // The days remaining are counted from the moment the alarm fires.
                format!("DESCRIPTION:{}", escape(&sentence(&payload.tender_title, &at_instant(payload, *alarm)))),
                "END:VALARM".to_owned(),
            ]);
        }
        lines.push("END:VEVENT".to_owned());
    }
}

/// A UTC DATE-TIME value: `20270310T150000Z`.
fn utc(at: UtcMillis) -> String {
    // `UtcMillis` was validated on construction; the fallback is unreachable.
    let at = Timestamp::from_millisecond(at.get()).unwrap_or(Timestamp::UNIX_EPOCH);
    strtime::format("%Y%m%dT%H%M%SZ", at).unwrap_or_default()
}

/// A TEXT value (RFC 5545 section 3.3.11): backslash, semicolon and comma are escaped, a line
/// break becomes `\n`, and any other control character, which TEXT does not allow, a space.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\r' => {
                chars.next_if_eq(&'\n');
                out.push_str("\\n");
            }
            '\n' => out.push_str("\\n"),
            '\t' => out.push('\t'),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// Folds a content line so no physical line exceeds 75 octets (RFC 5545 section 3.1). Each
/// continuation starts with one space, and a multi-octet character is never split.
fn fold(line: &str) -> String {
    const LIMIT: usize = 75;
    let mut out = String::with_capacity(line.len() + line.len() / LIMIT * 3);
    let mut used = 0;
    for c in line.chars() {
        if used + c.len_utf8() > LIMIT {
            out.push_str("\r\n ");
            used = 1;
        }
        out.push(c);
        used += c.len_utf8();
    }
    out
}
