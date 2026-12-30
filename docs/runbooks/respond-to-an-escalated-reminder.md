# How to respond when a deadline reminder is escalated

Use this guide when the Authority Desk shows a reminder as escalated. An escalated reminder is
one that the app could not deliver. The goal is that a person learns of the deadline in time
anyway, and that the cause is fixed before the next reminder is due.

The Authority performs these steps. Anyone with the Authority Desk open can read the escalation.

**Status.** The reminder rows, the claim and the attempt log are built and tested end to end
(ADR-0029). Each key holder saves their own alert addresses on **Alerts and reminders**. The Authority PC
opens those addresses from the shared Work Pack folder and sends the external reminders
(`n_01_the_authority_pc_sends_the_bid_manager_reminder_after_both_pcs_save_addresses`).
A Bid Manager PC does not send a due email at its scheduled time
(`standby_a_bid_manager_pc_does_not_send_a_due_email_at_its_scheduled_time`). The
Authority names a second PC as the standby sender on **Alerts and reminders**
(`standby_the_authority_names_a_second_pc`). The named PC sends a due external
reminder 15 minutes after its time when the Authority PC made no attempt
(`standby_the_named_pc_sends_a_due_email_after_15_minutes_with_no_authority_attempt`).
The named PC stays silent when the Authority already tried
(`standby_the_named_pc_does_not_send_after_15_minutes_when_the_authority_already_tried`,
`standby_a_failed_authority_attempt_stops_the_named_pc`).
On the production pass the named PC sends with the routes and addresses the
Authority sealed to it
(`standby_the_named_pc_sends_a_due_push_on_the_production_pass_after_15_minutes`).
The delivery table on **Alerts and reminders** lists each attempt. The Authority saves reminder routes on
**Alerts and reminders**. Saved routes take effect on the next window pass. Environment variables still
supply a route when nothing is saved. A due email, push or SMS reminder still escalates when
the Authority PC has no route or no address for that recipient.

While the app's window is open, it sends reminders itself: it syncs and checks for due
reminders when it opens and every minute after
([ADR-0047](../adr/ADR-0047-the-app-names-what-a-take-over-removes-the-window-sends-due-reminders-and-a-failed-start-says-why.md)).
While the app is closed, the headless run, `KotevIQ.exe --deliver-due`, sends them. The run
needs the data folder to itself. While the window is open on the same PC, the run sends nothing
and exits with code 75, which means try again later; the window sends the reminder instead.
On Windows a tick writes the per-user task `KotevIQ-deliver-due` for the next due time. On
Linux no Task Scheduler starts the headless run, so a reminder that comes due while the app is
closed waits until the window next opens. If the deadline passes first, that reminder is never
sent
([ADR-0045](../adr/ADR-0045-one-process-per-data-folder-and-a-sync-folds-only-work-packs-it-does-not-remember.md)).
After each tick the Authority PC also stages future push copies on the ntfy server and writes
the calendar file. A moved deadline withdraws those ntfy copies.

## Why a reminder is escalated

The app escalates a reminder in four cases:

- No route is set up for its channel: no mail server for email, no ntfy topic for push, no SMS
  gateway or modem for SMS.
- No address is stored for the recipient on that channel.
- Every route for the channel failed, and no retry can run before the deadline.
- The deadline passed after the app had tried to send it.

An escalated reminder is never sent again by itself. It stays on the Authority Desk until the
tender closes.

When a push or SMS reminder fails every try, the Authority PC also emails the Authority
(`adr_0029_a_failed_push_escalation_emails_the_authority`). A push reminder with no route
also emails the Authority
(`adr_0029_a_push_reminder_with_no_route_emails_the_authority`). That email carries the
tender title, the deadline and the days remaining. An email reminder that fails every try
does not send a second email
(`adr_0029_a_failed_email_escalation_does_not_email_the_authority_again`). An email reminder
with no route does not send that email
(`adr_0029_an_email_reminder_with_no_route_does_not_email_the_authority`). If no email route
or Authority email address is saved, the escalation stays on the Authority Desk.

## Make sure the deadline is not missed

1. Read the tender's title and deadline on the Authority Desk.
2. If a push or SMS reminder failed, read the Authority email as well.
3. Tell the people who own the open sections, by phone or in person. Do not wait for the app.
4. If the deadline is today, open the tender's readiness view and check the mandatory items.

## Find the cause

1. Open **Alerts and reminders** for the tender and read the delivery table. It shows each attempt's time,
   channel, recipient, outcome and error code. It never shows the message or the address. An
   attempt marked late was sent more than two minutes after its time, for example because the
   app was closed or the PC was asleep when the reminder came due.
2. If no route was tried, a route or an address is missing. Ask the recipient to save their
   address on **Alerts and reminders**. On the Authority PC, open **Alerts and reminders** and save the reminder routes.
   Use **Send a test email**, **Send a test push**, or **Send a test SMS** after the
   Authority has saved its own address
   (`n_01_the_authority_test_send_reaches_the_saved_push_route`). If no route is saved, the
   window still reads
   `KOTEV_SMTP_HOST`, `KOTEV_SMTP_USER`, `KOTEV_SMTP_PASS`, `KOTEV_SMTP_FROM`,
   `KOTEV_NTFY_URL`, `KOTEV_SMS_GATEWAY_URL`, `KOTEV_SMS_GATEWAY_USER`,
   `KOTEV_SMS_GATEWAY_PASS` and `KOTEV_SMS_MODEM_PORT`.
3. If a route was tried and failed, check that route: the mail server's sign-in, the ntfy
   server, the SMS gateway and its balance, or the USB modem.

## Check that it worked

The next reminder for the same tender is sent on its route, and the attempt log shows it as sent
with a provider reference. If the next reminder is also escalated, the cause is still there.
