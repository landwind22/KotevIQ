# How to respond when a deadline reminder is escalated

Use this guide when the Authority Desk shows a reminder as escalated. An escalated reminder is
one that the app could not deliver. The goal is that a person learns of the deadline in time
anyway, and that the cause is fixed before the next reminder is due.

The Authority performs these steps. Anyone with the Authority Desk open can read the escalation.

**Status.** The reminder rows, the claim and the attempt log are built and tested end to end
(ADR-0029). No route settings and no key holders' addresses can be stored yet. Until they can,
every due email, push or SMS reminder is escalated on its first run. The screens are not built.
A step that needs a screen says **not available in the app yet** and names the function that
does the work.

While the app's window is open, it sends reminders itself: it syncs and checks for due
reminders when it opens and every minute after
([ADR-0047](../adr/ADR-0047-the-app-names-what-a-take-over-removes-the-window-sends-due-reminders-and-a-failed-start-says-why.md)).
While the app is closed, the headless run, `KotevIQ.exe --deliver-due`, sends them. The run
needs the data folder to itself. While the window is open on the same PC, the run sends nothing
and exits with code 75, which means try again later; the window sends the reminder instead. No
scheduled task starts the headless run yet, so a reminder that comes due while the app is closed
waits until the window next opens. If the deadline passes first, that reminder is never sent
([ADR-0045](../adr/ADR-0045-one-process-per-data-folder-and-a-sync-folds-only-work-packs-it-does-not-remember.md)).

## Why a reminder is escalated

The app escalates a reminder in four cases:

- No route is set up for its channel: no mail server for email, no ntfy topic for push, no SMS
  gateway or modem for SMS.
- No address is stored for the recipient on that channel.
- Every route for the channel failed, and no retry can run before the deadline.
- The deadline passed after the app had tried to send it.

An escalated reminder is never sent again by itself. It stays on the Authority Desk until the
tender closes.

## Make sure the deadline is not missed

1. Read the tender's title and deadline on the Authority Desk.
2. Tell the people who own the open sections, by phone or in person. Do not wait for the app.
3. If the deadline is today, open the tender's readiness view and check the mandatory items.

## Find the cause

1. Read the attempt log for the reminder. It shows each attempt's time, the route tried and a
   fixed error text. It never shows the message or the address. **Not available in the app
   yet:** `App::reminder_log(notification_id)`. An attempt marked late was sent more than two
   minutes after its time, for example because the app was closed or the PC was asleep when the
   reminder came due.
2. If no route was tried, a route or an address is missing. Set it up in the organisation's
   settings. **Not available in the app yet.**
3. If a route was tried and failed, check that route: the mail server's sign-in, the ntfy
   server, or the SMS gateway and its balance.

## Check that it worked

The next reminder for the same tender is sent on its route, and the attempt log shows it as sent
with a provider reference. If the next reminder is also escalated, the cause is still there.
