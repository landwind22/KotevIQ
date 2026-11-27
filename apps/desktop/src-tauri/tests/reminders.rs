//! Reminder layer 3, `--deliver-due`, against the `NotificationRoute` port with a route that
//! records what it is given.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::sync::Mutex;

use common::{Team, deadline, open_tender, tender_id};
use kotev_app::ports::{NotificationRoute, PortResult};
use kotev_deadline::plan::{NotificationRow, Reminder, Slot};
use kotev_desktop::reminders::{Addresses, NO_ROUTE};
use kotev_domain::notification::{ExternalPayload, NotificationStatus};
use kotev_domain::tender::Channel;
use kotev_testkit::fixtures::{id, ts};

#[derive(Default)]
struct RecordingEmail(Mutex<Vec<(String, ExternalPayload)>>);

impl NotificationRoute for RecordingEmail {
    fn channel(&self) -> Channel {
        Channel::Email
    }

    fn send(&self, recipient: &str, payload: &ExternalPayload) -> PortResult<String> {
        self.0.lock().unwrap().push((recipient.to_owned(), payload.clone()));
        Ok("provider-ref-1".into())
    }
}

fn row(n: u64, at: &str, channel: Channel, recipient: u64) -> NotificationRow {
    NotificationRow {
        notification_id: id(n),
        slot: Slot {
            scheduled_at: ts(at),
            tender_id: tender_id(),
            deadline_at: deadline().at,
            reminder: Reminder::Deadline,
            channel,
            recipient: id(recipient),
        },
        generation: 0,
        status: NotificationStatus::Scheduled,
    }
}

#[test]
fn layer_3_sends_each_due_external_reminder_through_its_route_with_only_the_c_12_fields() {
    let team = Team::enrolled();
    open_tender(&team);
    let authority = team.authority.key_id;
    let rows = [
        row(601, "2027-03-03T15:00:00Z", Channel::Email, 1),
        row(602, "2027-03-03T15:00:00Z", Channel::Push, 1),
        row(603, "2027-03-03T15:00:00Z", Channel::InApp, 1),
        row(604, "2027-03-09T15:00:00Z", Channel::Email, 1),
        row(605, "2027-03-03T15:00:00Z", Channel::Email, 3),
    ];
    let email = RecordingEmail::default();
    let addresses = Addresses::from([((authority, Channel::Email), "authority@example.org".to_owned())]);
    let now = ts("2027-03-03T15:01:00Z");

    let sent = team.authority.app().deliver_due(&rows, &[&email], &addresses, now).unwrap();

    let outcomes: Vec<_> = sent.iter().map(|d| (d.notification_id, d.channel, d.outcome.clone())).collect();
    assert_eq!(
        outcomes,
        vec![(id(601), Channel::Email, Ok("provider-ref-1".into())), (id(602), Channel::Push, Err(NO_ROUTE))],
        "in-app, future and other recipients' rows are not sent"
    );
    let payload =
        ExternalPayload { tender_title: "Gas Pipeline EPC, Lot 2".into(), deadline: deadline(), days_remaining: 7 };
    assert_eq!(*email.0.lock().unwrap(), vec![("authority@example.org".to_owned(), payload)]);
}

#[test]
fn layer_3_sends_nothing_once_the_deadline_has_passed() {
    let team = Team::enrolled();
    open_tender(&team);
    let email = RecordingEmail::default();
    let rows = [row(601, "2027-03-03T15:00:00Z", Channel::Email, 1)];
    let addresses = Addresses::from([((team.authority.key_id, Channel::Email), "a@example.org".to_owned())]);
    let sent = team.authority.app().deliver_due(&rows, &[&email], &addresses, ts("2027-03-10T15:00:00Z")).unwrap();
    assert!(sent.is_empty() && email.0.lock().unwrap().is_empty());
}
