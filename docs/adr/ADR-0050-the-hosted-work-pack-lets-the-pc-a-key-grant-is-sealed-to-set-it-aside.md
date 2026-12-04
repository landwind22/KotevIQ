---
status: accepted
date: 2026-12-04
decision-makers: engineering lead (an AI agent). The repository owner has not reviewed this record.
---

# The hosted Work Pack lets the PC a key grant is sealed to set it aside

## Context and Problem Statement

[ADR-0048](ADR-0048-a-granted-key-is-kept-only-when-its-epochs-first-event-commits-to-it-a-team-pc-proposes-the-take-over-and-the-succession-report-is-capped.md)
made a PC keep a granted key only when the event that starts its epoch commits to it: the
creation for epoch 1, the rotation the fold counts for a later epoch. A device allowed to grant can
still seal a key of its own making. On the shared folder the PC it is sealed to refuses that key
(`KEY_NOT_COMMITTED`), sets the grant aside, and the Authority's PC grants the slot again
([ADR-0042](ADR-0042-a-sync-reads-what-it-needs-repairs-the-folder-and-judges-clocks-by-what-absence-cannot-explain.md)).
The hosted Work Pack ([ADR-0046](ADR-0046-the-hosted-work-pack-takes-a-key-grant-only-from-a-device-that-may-grant-it-and-a-directory-from-any-member.md))
keeps the first bytes put under a name and removes nothing, so ADR-0048 left two cases open there:

1. The creating PC, or a thief holding its device key, stores a first-epoch grant of a key the
   creation does not commit to. The PC it is sealed to refuses it, the slot stays filled, and that
   PC never gets its first key.
2. The creating PC uploads a copy of its creation sealed under a key of its own making before the
   honest copy, so a first key the creation commits to does not open it (`CREATION_DOES_NOT_OPEN`).

The same holds for a later epoch. A grant the registry's Authority device signed, of a key the
counted rotation does not commit to, fills the slot for good. A thief holding that device's key can
put one until the operator updates the registry after a take-over.

How does the hosted Work Pack let the honest grant land, without letting any member destroy an
honest object, and without the server reading content?

## Considered Options

- **The PC a grant is sealed to sets it aside.** The hosted transport gets the `set_aside` the
  folder has. The server takes a key grant out of a slot when the device the slot names asks, and
  only while the slot holds the bytes that device saw. The Authority's PC then grants the slot
  again, as on the folder.
- **The registry's Authority device replaces a stored grant.** Any grant, or only first-epoch
  grants the creating PC stored, or only grants another device signed.
- **The server checks the commitment.** It stores the commitment the creation or rotation carries
  and refuses a grant whose clear commitment field does not match.
- **Versioned grant slots.** Every grant is kept, and a PC takes the newest one whose key the
  commitment names.
- For case 2: the server refuses a second creation envelope for a stored name, as it does now; or
  the Authority's PC may replace the stored creation with the copy it holds, as `keep_creation` does
  on the folder.

## Decision Outcome

Chosen: the PC a grant is sealed to sets it aside, on the hosted Work Pack as on the folder. For
case 2 the server keeps refusing a second creation envelope, and nothing replaces or sets aside an
event.

- **Who may set a grant aside.** Only the device a key grant is sealed to, and only the grant in
  its own slot, `keys/{epoch}/{its device ID}`. It is the only device that can open the grant and
  check its key against the commitment of the event that starts the epoch, so it is the only one
  that can tell a key of someone's own making from the real one. The grant is of use to nobody
  else: no other PC can open it. The request names the SHA-256 of the bytes the PC fetched, and the
  server takes the grant out only while the slot still holds exactly those bytes, so a set-aside
  that arrives late, or is replayed, never takes out a grant stored since.
- **Who fills the slot again.** Nobody new. The rules of ADR-0046 stand: once the creation is
  stored, only the registry's Authority device may grant epoch 1, and only it may grant a later
  epoch. The Authority's PC grants every slot the listing lacks on its next sync
  (`grant_again`), so the honest key lands. The creating PC, or a thief holding its key, cannot
  fill the slot again. A thief holding the old Authority device's key can, until the operator
  updates the registry after a take-over; the PC sets each one aside, and after the update only the
  successor's grant is stored.
- **No change to the sync rounds.** `WorkPackSync` already sets aside every grant in its own slot
  that it refuses as unusable (`DAMAGED_GRANT`, `KEY_NOT_COMMITTED` among them), and already ignores
  a transport that cannot. The hosted transport now can.
- **Case 2: the first creation envelope stays.** On the hosted Work Pack an event name takes only
  bytes its author signed (ADR-0046), and every PC learns the creation from the server. So a stored
  creation that does not open with the committed key was sealed by the creation's own writer, and no
  other PC can hold a copy that opens: the Authority's PC can only have opened the copy the server
  holds. The folder's repair (`keep_creation`) has nothing to put back here, unless the Authority's
  PC wrote the creation itself, and then the copy was sealed with its own device key, whose holder
  can delete the whole Work Pack anyway. Replacing an event would make the server choose between two
  copies its author signed without reading either. Such a tender is unreadable from its first event
  on every PC but the creating PC, which could equally cause that by not sharing the tender.
- **What the server reads.** For a set-aside it reads the path, which names the slot, the
  requesting device from the signed request, and `seen`, the SHA-256 the PC sends. It hashes the
  bytes it stores under the slot and compares the two. It learns that this device set aside a grant
  in its own slot, and when, and logs that. It never parses the grant, never opens a sealed key,
  holds no private key, and never decrypts content. Nothing else it reads changed.
- **The Authority replaces a grant: not taken.** The Authority's PC cannot open a grant sealed to
  another PC, so it cannot tell which grants are wrong. It would have to replace every grant it did
  not sign, which needs a change to the sync round, and it still could not see a wrong key it
  signed itself, such as the thief's before the registry names the successor. Limiting it to grants
  another device signed leaves exactly that later-epoch case blocked.
- **The server checks the commitment: not taken.** Neither a grant nor an event carries the
  commitment in the clear. The creation and each rotation carry it in their payload, inside the
  ciphertext, and a grant carries none. A clear commitment field added to a grant would be the
  granter's own claim: a granter that seals a key of its own making writes the real commitment
  beside it, and the server cannot check the sealed key against it without opening it. It would
  stop nothing, and it would change the grant format.
- **Versioned grant slots: not taken.** Every granter could add versions without end, the server
  would keep them all, each PC would fetch every version, and the object names, the folder and the
  sync round would all change. The set-aside gives the same outcome with one slot.

## Consequences

- Good, because a creating PC, or a thief holding its device key, can no longer keep a PC from the
  tender's first key on the hosted Work Pack, and a grant of a key the counted rotation does not
  commit to no longer fills its slot until the next rotation. The hosted Work Pack repairs a key
  slot the way the shared folder does, through the same sync round.
- Good, because no member, the Authority's device included, can take out or replace another PC's
  grant, an event, a section file, a directory or a recovery grant, and a set-aside that arrives
  after the slot was granted again takes out nothing.
- Good, because the server still reads no content and no key.
- Bad, because the server now removes an object. A thief holding a PC's device key can set that
  PC's grants aside again and again, so the honest PC waits for the Authority's next sync each
  time. The thief can already open those grants, and removing the device ends it.
- Bad, because until the operator updates the registry after a take-over, a thief holding the old
  Authority device's key can fill a slot again after each set-aside. Each PC sets each one aside,
  and the successor's grant lands once the registry names it.
- Bad, because when a PC sets aside its first-epoch grant, the creating PC's next pull grants the
  slot again, gets `403` and reports the slot refused, which raises N-17, until the Authority's PC
  has granted it. ADR-0046 already admits this for a PC added after the creation.
- Bad, because a set-aside grant is gone from the server. The log keeps the device, the slot and
  the time; the folder keeps the bytes in a set-aside file.
- Kept: a creating PC that uploads its creation sealed under a key of its own making first leaves
  its tender unreadable on every other PC. A recovery grant of a key no counted rotation commits
  to stays in its slot, as on the folder: no PC can open it before the recovery ceremony, which
  refuses it (ADR-0048).
- Open: a directory that the old Authority device stored under the serial the successor's
  directory takes, before the registry update, fills that serial for good. A re-pinned PC cannot
  set it aside on the hosted Work Pack, so it reports the serial refused on each sync. The PCs
  re-pin from the ceremony's directory, not from the Work Pack, so no PC adopts the wrong one. This
  is read from the code and not tested.

## Confirmation

- Red on 53b053f with the new tests applied, green after b9c5d7f, through the scripted team's real
  PCs, the real hosted client and the real server, in `services/workpack-api/tests/sync.rs`:
  `adr_0050_a_first_key_the_creating_pc_sealed_wrong_is_set_aside_by_its_recipient_and_granted_again`
  and `adr_0050_a_later_key_the_counted_rotation_does_not_commit_to_does_not_block_the_honest_grant`
  (red: after the Authority's PC synced, the slot was still refused `KEY_NOT_COMMITTED` and the PC
  held no key of the epoch), and
  `adr_0050_only_the_pc_a_grant_is_sealed_to_sets_it_aside_and_only_the_bytes_it_saw`, which has
  each of the four PCs try to set aside every stored object but its own grant, and a set-aside of
  bytes the slot no longer holds.
- Also red then green:
  `adr_0050_a_device_sets_aside_only_a_grant_in_its_own_slot_and_only_the_bytes_it_saw`
  (`services/workpack-api/tests/api.rs`, red: `405`), which also checks that the creating PC cannot
  fill the slot again once its creation is stored and the Authority's device can; and
  `fr_103_the_desktop_clients_hosted_transport_speaks_this_servers_contract`
  (`client_contract.rs`, red: the client could not set anything aside).
- Changed expectations: `adr_0046_a_member_can_neither_set_aside_nor_replace_a_grant_or_an_event_a_pc_holds`
  now expects `403` for a `DELETE` by the Authority's device of another PC's grant or an event,
  where it expected `405`. `a_path_with_dot_dot_or_a_segment_that_is_not_a_name_never_reaches_storage`
  sends `DELETE` as well as `PUT` and `GET`. The store contract
  (`the_memory_store_keeps_the_store_contract`, `the_filesystem_store_keeps_the_store_contract`)
  sets a grant aside only with the bytes it holds, and the name then takes bytes again.
- Green before and after: `adr_0046_a_member_cannot_lock_a_pc_out_by_filling_its_key_grant_or_an_event_name_first`,
  `adr_0046_a_team_pc_puts_back_the_directory_it_holds_before_the_authoritys_pc_syncs` and every
  other test of the server and of the hosted client.
- Each of seven mutations makes a test fail: any member, or any object, may be set aside; the server
  ignores `seen`; either store ignores the bytes; the client sends no request, or the wrong hash.
- The red and green runs, the test diff the red run used, and the mutation record are kept locally
  in `.audit/evidence/wk/`.
