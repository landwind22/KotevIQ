---
status: accepted
date: 2026-12-29
decision-makers: engineering lead (an AI agent), requested by the repository owner, who has not reviewed this record.
---

# A new recovery kit vouches for what the earlier ones attested

## Context and Problem Statement

A take-over and an early deletion count only when the recovery kit attests them
([ADR-0034](ADR-0034-attest-take-overs-and-early-deletions-with-the-recovery-key.md)). A PC checks that attestation when it
first opens the event, and only against the kit in force at that moment. After a change of the kit, a PC that opens the
event for the first time sees an attestation of a kit that is no longer in force, and counts the event for nothing. A test
on 29 December 2026 showed what follows:

- **A PC that joins after a take-over and a change of the kit sees another tender than the team.** It keeps what the thief
  wrote on the lost PC, such as an earlier deadline. The runbook for a lost Authority PC itself recommends the change of
  the kit as its last step.
- **A PC that was away during an early deletion and a change of the kit never deletes the tender.** If it created the
  tender, it also seals the tender's keys again.

## Considered Options

- The new kit signs the list of the events that the earlier kits attested.
- An attestation of any earlier kit counts for ever.
- An attestation of an earlier kit counts when the event looks older than the change.
- Every PC has to sync before anybody changes the kit.

## Decision Outcome

Chosen option: the new kit signs the list.

1. **The directory carries the list** (`earlier_attested`): the names of the events, and the signature of the kit in
   force over the organisation and those names. An event on the list counts as attested, whatever its envelope carries: its
   author can sign it again without the attestation, and the author can be a stolen PC. An attestation of an earlier kit
   counts for no other event. A directory whose list the kit in force did not sign is refused. So is one that names a change of the kit and has no
   list: a new kit signs a list also when there is no event, so nobody can leave it out. Under the same kit, no later
   directory changes the list or the kits that it is about. A new kit adds the one that it replaces to those kits, and
   takes none away. So a thief who signs directories on the Authority's PC cannot take an event off the list of a PC
   that has it. A PC that joins has only the Authority's word, for the list as for the rest of the directory.
2. **The list is made when the new kit takes over.** Two of its shares are typed then, so that is the one moment at which
   its key is there ([ADR-0085](ADR-0085-a-new-recovery-kit-counts-only-once-it-is-on-paper-and-an-interrupted-key-change-ends-itself.md)).
   The Authority's PC syncs first. The change goes on when the Work Pack is out of reach, because an exposed kit cannot
   wait. The new list takes in the one before it. No take-over and no early deletion is written on that PC meanwhile, and
   no pull is under way: a pull can have checked an event and not yet noted it.
3. **Each PC notes the take-overs and early deletions that a kit attested** (`attested_event`), if a PC of the Authority
   wrote them. Whoever has two sheets of an earlier kit can attest other events by the hundred, and those must not take the
   places on the list. A deleted tender leaves its note, because the deletion is such an event. The Authority's PC also
   notes the attested events that it cannot open, because it has no key of the tender or another one: the name of an event
   stands for its content, so the check needs no key. It notes such an event at once, before it reads anything more,
   because the folder can go out of reach at any time. When its store refuses the note, it tries again before the next
   change of the kit, and while the store still refuses, the old kit stays in force.
4. **A list has at most 500 events.** Two people type their shares for each one, so an organisation is not expected to get
   there. If it does, the events that this PC opened come first, the newest before the others. Then come the events of
   the list before, and last the ones that this PC could not open. A list of 500 takes half of the largest directory.

5. **A PC decides again when its directory changes.** It checks the envelope of each take-over and each deletion that it
   holds without an attestation once more at every pull. This needs no key either, because the key that opened the event
   can be gone by then: a take-over can put another key in its place. The event can arrive before the directory that
   names the kit: a sync client keeps no order, and whoever can write to the folder can hold a file back. The PC that
   writes an attested event also puts the directory in the Work Pack first, because the folder can have been out of
   reach during the change of the kit.

An old kit that counts for ever was rejected, because people change a kit when somebody may have seen two of its sheets.
That person could then attest a take-over of their own. The age of an event was rejected, because its writer sets it. A
rule for people was rejected, because nobody knows which PC will join next year.

## Consequences

- Good, because every PC of the team counts the same events, whenever it joins and whatever it missed, as long as they fit
  in the list.
- Good, because two sheets of an earlier kit attest nothing new for a PC that has the new directory.
- Bad, because somebody who also has the stolen PC of the Authority and can write to the folder can hide the new directory
  from a PC. What they attest with the earlier kit counts there. Such a person could have done the same before the change,
  and only the hosted service refuses to take a stored object out.
- Bad, because a list takes 500 events. After more take-overs and early deletions than that, a PC that joins later, or that
  missed one of the oldest, does not count it. A PC that missed a deletion in this way keeps the tender, until somebody
  deletes the local data of that PC and sets it up again.
- Bad, because a change of the kit does not undo what the exposed kit attested before it. Each PC that synced has counted
  those events already, so a new list without them would only divide the team. The Authority can answer a take-over that
  was not the team's own with another one under the new kit. Nothing brings back a deleted tender.
- Bad, because an event that the Authority's PC has not heard of by then is not on the list. Only an Authority PC writes
  such events, so this means those of a lost one that its replacement did not sync. On the hosted service, that is the case
  for an early deletion by a lost Authority PC, in a tender that its replacement does not know. A PC that reads it only
  after the change keeps the tender, until somebody deletes the local data of that PC and sets it up again. The same goes
  for an event that the store of the Authority's PC refused, if the app started again and did not reach the folder since.
- Bad, because a PC refuses a directory of a development build that names a change of the kit and has no list. No release
  has written one.
- Neutral, because the directory names the take-overs and early deletions to whoever can read the Work Pack. The sealed
  events have always shown their attestation there. Neither names a tender or a person.

## Confirmation

- `uc_13_a_pc_that_joins_after_a_take_over_and_a_change_of_the_kit_sees_the_same_tender`.
- `fr_88_a_pc_that_missed_an_early_deletion_and_a_change_of_the_kit_still_deletes`, also with an Authority PC that was
  replaced after the deletion.
- `adr_0091_an_attestation_of_an_earlier_kit_counts_only_for_the_events_the_kit_in_force_lists` and
  `adr_0091_a_later_directory_never_changes_the_list_of_earlier_attestations_under_the_same_kit`.
- `fr_88_a_deletion_with_a_kit_that_no_other_pc_knows_yet_deletes_on_every_pc` and
  `fr_88_a_pc_that_reads_the_deletion_before_the_new_kit_deletes_once_it_knows_the_kit`.
- `adr_0091_a_deletion_goes_out_although_the_directory_cannot_be_put_first`.
- `adr_0091_a_second_change_of_the_kit_keeps_what_only_the_list_before_names` and
  `adr_0091_a_pc_that_could_not_join_a_deleted_tender_still_hands_its_deletion_on`.
- `adr_0091_a_change_of_the_kit_waits_for_a_pull_that_is_under_way`,
  `adr_0091_a_change_of_the_kit_waits_for_the_second_pull_of_a_proposal` and
  `adr_0091_an_attested_event_is_noted_whichever_key_this_pc_lacks`.
- `adr_0091_no_kit_takes_over_before_the_store_noted_every_attested_event` and
  `adr_0091_an_attested_event_that_the_store_refused_is_noted_later`.
- `adr_0091_only_a_take_over_or_a_deletion_of_the_authoritys_pc_is_noted_as_attested`.
- `adr_0091_an_attested_event_outlives_its_tender_and_counts_as_opened_once_this_pc_opened_it`.
