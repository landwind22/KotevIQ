---
status: accepted; what it says of the Reference Library is replaced by ADR-0093
date: 2026-12-28
decision-makers: the client, in "Proposed Refinements and Clarifications", items 1, 2 and 5. The details are by the engineering lead (an AI agent), and the client has not reviewed them.
---

# Every open item is due on the submission deadline, and both who run the bid see the same tools

## Context and Problem Statement

A lead who reported a missing item could type a target date for it. The date was optional. So one item in the
Action Bucket was due on 1 March, the next on 3 March, and most had no date. Alert N-09 came only for an item with
a date, and only after that date had passed. An item without a date was never late.

The client asks for one date for everybody, "since everyone is ultimately working towards the same client submission
deadline". The client also asks that the Bid Manager and the Authority get broadly the same functions, because the
Bid Manager may hold the better document. And "Blocks the bid" is to become "Stopper" or "Blockade".

## Decision Outcome

1. **An open item has no date of its own.** It is due at the confirmed deadline of the tender, with its time and
   its time zone. The Action Bucket and My section say so once, above the list. Before the Authority confirms the
   deadline, they say that nobody has confirmed it. Once it has passed, or the bid has gone out, they say that instead.
2. **The Action Bucket stands in the order of what stops the bid, then of what gains the most.** A date can no longer
   order it, because it is the same for every item. My section keeps the order of the tender: its owner answers clause by
   clause, and a list that sorts itself again after each answer loses the place.
3. **N-09 comes a week before the deadline, for each item that is still open.** It comes while there is time to
   act, and it names the time of the deadline. It leaves the list as soon as it is no longer true: the item is
   closed, an addendum withdrew its clause, or the deadline has passed. When the section gets a new owner, or the client moves the deadline, a new alert replaces the old one.
4. **The event keeps its field.** Work Packs that exist hold events with a date. The app still reads them, and
   nothing uses the date. A new event leaves it empty. A change of the event itself would make an older app
   report the Work Pack as damaged.
5. **Days are counted on the calendar of the tender** for this alert and for a certificate that expires, as the
   countdown does.
6. **The Bid Manager gets what helps with the bid:** draft win themes, the check of the layout rules, the Alerts
   screen with the planned reminders, and an own address for alerts. Both search past bids without a section of
   their own. A PC says what it does not know. Only the Authority's PC sends reminders, so only it shows what was
   sent. The plan on the Bid Manager's PC is worked out there. That PC does not know whether the Authority switched SMS
   off, who else gets the reminders, or the quiet hours in the time zone of the Authority, and the screen says so.
   Every Bid Manager who asked for the reminders gets them, for as long as the signed directory lists them as one, and
   in the ways for which they left an address. When an address goes, what was planned for it is cancelled, and a push
   that waits on the server is taken back from the topic it was sent to. A key that passes to someone else, or is
   withdrawn, loses the address of the person who had it. Every pass of the Authority's PC checks the addresses
   against the signed directory, so none stays behind when the app stops in the middle of a ceremony. A PC that is no
   longer the standby keeps only its own address, and it deletes the accounts that send the reminders. Its holder
   could have copied them before, so the Authority changes those passwords. Only a PC that holds the text of every page of the tender can check all its layout rules,
   so another PC never calls a draft clean. The rules of the Reference Library are on the Authority's PC alone, and
   the Bid Manager's PC says so.
7. **What the Authority alone decides stays with the Authority** (C-10): the deadline, milestones, waivers,
   overrides, the release, the outcome, keys and people, the reminder routes of the Authority PC, the Reference
   Library, and what leads see.
8. **The word is "Stopper"**, in French "Point bloquant". It names the item. BLOCKED stays the state of the whole
   tender while a stopper is open.

Milestones keep dates of their own. The Authority sets them for the whole team. N-03 reminds the Authority, and the
calendar file carries them.

### Consequences

- Good: `e_09_an_item_that_is_still_missing_a_week_before_the_deadline_notifies_the_owner_and_the_authority`
  covers the minutes around the first and the last day of the alert.
- Good: `e_09_the_alert_follows_the_owner_and_the_deadline_and_goes_once_nothing_is_missing` moves the section,
  the deadline and the item, and `e_09_a_missing_item_goes_with_the_clause_that_an_addendum_withdraws` withdraws
  the clause.
- Good: `n_01_every_bid_manager_who_wants_the_reminders_gets_them_until_they_leave` has two Bid Managers.
- Good: `n_01_the_pushes_of_a_bid_manager_go_with_the_address_and_with_the_key` changes the address, removes it, and
  withdraws the key, and the server is asked to delete each push that waits.
- Good: `n_09_every_open_item_is_due_on_the_deadline_whatever_date_its_owner_once_typed` reads an event from
  before this decision.
- Good: when the client moves the deadline, every item moves with it. Nobody has to edit a list.
- Bad: a lead can no longer note that a certificate must arrive by an earlier day. A milestone can say it.
- Bad: a document that only the Bid Manager holds still cannot feed Final Polish. Its index stays on that PC, and
  suggestions are drafted from the files of the Authority
  ([ADR-0070](ADR-0070-final-polish-drafts-one-suggestion-at-a-time-from-the-authoritys-own-files.md)). Since
  [ADR-0078](ADR-0078-the-bid-manager-can-offer-a-passage-from-the-own-files-and-a-draft-rests-on-it-first.md)
  the Bid Manager can offer single passages from it.

## Considered Options

- A default date that the lead can still change. Rejected. The client asks for one date for everybody, and a list
  with some changed dates is the state of today.
- An internal date some days before the deadline. Rejected for items. It is what a milestone is for.
- "Blockade". Rejected. It names a siege, and "Stopper" says in one word what the item does.
