---
status: accepted
date: 2026-12-30
decision-makers: AI agent, for the repository owner to review
---

# The hosted Work Pack names a wrong clock, and no PC corrects it by itself

## Context and Problem Statement

The hosted Work Pack refuses a request that was signed more than five minutes from its own clock
([ADR-0014](ADR-0014-hosted-work-pack-api.md)). It answered `401`, the same as for a device that it does not know. The
PC then showed three things that were wrong:

- Alert N-17, "Part of the last sync failed a check. Tell the Authority", although nothing had failed a check.
- A new time under **Last synced**, when nothing waited to be sent, although no tender had come in.
- "Everything passed its checks" on the Alerts screen for a sync that had stopped for another reason.

Alert N-19 did not help. It compares this PC's clock with the events of other PCs
([ADR-0042](ADR-0042-a-sync-reads-what-it-needs-repairs-the-folder-and-judges-clocks-by-what-absence-cannot-explain.md)),
and those no longer arrive. How does the person at that PC learn that the clock is the reason?

## Considered Options

- Correct the signing time from the server's clock and send the request again, as the
  [SDKs of a large cloud provider](https://aws.amazon.com/blogs/developer/clock-skew-correction/) do (read on
  30 December 2026). The sync would then work, and the wrong clock would stay. KotevIQ writes that clock into every
  event, counts deadlines and reminders with it, and asks people to rely on both.
- Send the server's time with the refusal, and show how far the clock is off. Any clock shows that to the person.
- Accept a larger difference. A replayed request does no harm, but the clock would be further off before anybody hears
  of it.
- Name the reason in the refusal, and tell the person.

## Decision Outcome

Chosen option: name the reason, and tell the person.

1. The server answers `401` with the challenge `KotevSignature error="clock_skew"` and the body
   `{"error":"clock_skew"}`. It checks the time before it looks the device up, so the answer is the same for a device
   that it does not know, and tells nobody which devices are listed.
2. The PC raises N-19 and not N-17, and says what to do: set the clock right, or tell the IT administrator if it is right
   already, because then the server's clock is wrong. Joining a tender says the same.
3. A round in which no tender could be read does not count as a sync, and neither does one that was refused for the clock in
   the middle of a pull. **Last synced** then keeps its time.
4. A wrong clock blocks no write by itself, as in the [fold contract](../architecture/fold-contract.md). A PC pulls once after
   its start before the first write, and goes on when that pull is refused for the clock, as it does when the place is out of
   reach. The one exception is the same as for an outage: the Authority's PC that orders the tender may not write before it
   has pulled. That write is refused, and names the clock.
5. Each pass keeps how its sync ended: finished, stopped or out of reach. The Alerts screen says "Everything passed its
   checks" only for a sync that finished and got every object in reach. The banner says that a place is out of reach where it
   used to say that something failed a check. A failed check of the reminders has a field and a message of its own. A clock
   that no other PC can be compared with is no longer called right.

A PC with this version still works with an older server, which gives no reason. It then shows the general refusal. An older
PC reads the new answer as the same refusal as before.

## Consequences

- Good, because the person at the PC can repair it without the operator of the server.
- Good, because a time under **Last synced** now means that this PC read at least one tender, or that it takes part in
  none.
- Bad, because somebody without a listed device can learn how far the server's clock is from their own. The `Date` header
  of each answer says that already.

### Confirmation

`adr_0098_a_refusal_for_the_clock_says_so_and_does_not_tell_which_device_is_listed` for the server,
`fr_103_the_desktop_clients_hosted_transport_speaks_this_servers_contract` for each kind of request over a socket,
`n_19_a_pc_that_the_hosted_service_refuses_for_its_clock_is_told_so`,
`n_19_a_pull_that_the_hosted_service_cuts_short_for_the_clock_is_no_sync_and_no_failed_check` and
`n_17_a_place_that_is_out_of_reach_is_told_apart_from_something_left_out` for the app, and in the window
`n_19_a_pc_that_the_hosted_place_refuses_for_its_clock_is_told_to_set_it_right`,
`n_19_a_tender_that_was_not_joined_for_the_clock_of_this_pc_names_the_clock`,
`n_19_a_clock_that_no_other_pc_can_be_compared_with_is_not_called_right`
and `n_17_after_%s_the_window_says_so_and_nothing_else`.
