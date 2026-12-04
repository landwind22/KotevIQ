---
status: accepted
date: 2026-12-04
decision-makers: engineering lead (an AI agent). The repository owner has not reviewed this record.
---

# The hosted Work Pack takes a key grant only from a device that may grant it, and a directory from any member

## Context and Problem Statement

[ADR-0042](ADR-0042-a-sync-reads-what-it-needs-repairs-the-folder-and-judges-clocks-by-what-absence-cannot-explain.md)
made the shared folder repair itself. A PC that fetches bytes no registered device signed for
their name sets them aside, the PCs that hold the right bytes put them back, every PC puts back
the directory it holds, and the Authority's PC grants again every key slot the listing lacks.
[ADR-0044](ADR-0044-only-the-creators-pc-confirms-a-retention-shred-a-take-over-names-further-pcs-and-no-key-epoch-is-used-twice.md)
made a rotation skip every epoch a grant file uses. The hosted Work Pack
([ADR-0014](ADR-0014-hosted-work-pack-api.md),
[ADR-0016](ADR-0016-distribute-the-device-directory-through-the-work-pack.md)) has no such
repair. `HostedTransport` cannot set anything aside, and the server keeps the first bytes put
under a name.

Before this change, a member could put these bytes under each kind of name:

- **Events.** Nothing a PC refuses. The server stores an envelope only when the uploading device
  signed it, and the name is the hash of the envelope's clear fields, the author device among
  them. A member cannot fill another device's event name.
- **Section files.** Nothing. The name is the hash of the bytes.
- **Key grants.** A grant of a key of its own making. The server stored a grant whenever any
  device the registry lists for the Work Pack signed it for exactly its slot. Every PC refuses
  such a key (`grant::GRANTER_NOT_ALLOWED`). The honest grant then meets `409` and counts as
  delivered. The Authority's PC sees the slot listed and grants nothing. So the PC is locked out
  of the tender for good. A member could also fill slots of epochs nobody had used, so the next
  rotation skipped them.
- **Directories.** Nothing. Only the registry's Authority device stored one. That rule also
  refused the put-back that ADR-0042 asks of every PC. A team PC that pulled a Work Pack before
  the Authority's PC had synced it got `403` and reported the directory as refused, which raises
  N-17. A PC behind the directory in force could not learn it from that Work Pack.

How does the hosted Work Pack resist these attacks the way the folder does, without letting any
member destroy an honest object, and without the server reading content?

## Considered Options

- **At the door.** The server refuses a grant from a device that may not grant its epoch. It
  applies the rule every PC applies before a key goes into its vault (`grant::may_grant`), with
  the registry's Authority device in place of the directory's.
- **A set-aside endpoint the server checks.** The server takes a name out of the listing only
  when its own check of the stored bytes fails.
- **A set-aside endpoint for the recipient.** The PC a grant is for may set aside a grant in its
  own slot that the Authority's device did not sign. The Authority's PC then grants the slot again.
- **Both**: the check at the door, and one of the endpoints.
- For the Authority device the server checks against: the registry, or the newest directory the
  Work Pack holds.
- For directories: keep the Authority's device as the only uploader, or store a directory from
  any member when the Authority's device signed it.

## Decision Outcome

Chosen: the check at the door, against the registry, with the creating PC's proof accepted only
until its creation event is stored. No set-aside endpoint. A directory is stored from any member
when the registry's Authority device signed it.

- **The rule for grants.** The server stores a grant of epoch 1 in two cases. The registry's
  Authority device signed it. Or the PC that created the Work Pack signed it with the creation
  event's hash, and the Work Pack does not hold that event yet. The server stores a grant of a
  later epoch only when the registry's Authority device signed it, and never stores a grant of
  epoch 0. Any other grant gets `403` and is not stored. As before, any member may carry a grant
  that a device allowed to grant signed, and the grant must name its own slot. A test holds the
  server's answer equal to `grant::may_grant` for every granter, epoch and proof.
- **The creating PC's window.** `may_grant` accepts the creating PC's first key at any time, so
  that a PC that takes it up late still accepts it. On the folder, a grant from that PC that does
  not open is set aside and granted again. But a grant of a key of its own making does open, and
  it passes `may_grant`, so no PC can tell it from the real key. Without the window, a thief
  holding the creating PC's device key could fill the first slot of every PC the Authority adds
  later, before the Authority's PC grants it. That PC would keep the wrong key. The creating PC
  grants its first keys in the push that uploads its creation event, before the event. Once that
  event is stored, only the Authority's PC grants the first key, as it already grants every
  later one.
- **The registry, not the directory.** The server already trusts the registry for the Authority
  role. Only the registry's Authority device deletes the Work Pack, and its key verifies every
  directory. A Work Pack that a team PC created holds no directory until a PC stores one, and the
  creating PC's grants arrive first.
- **No server-checked set-aside.** With the check at the door, nothing the server stores fails
  its own check later, so the endpoint would never set anything aside. It would only add a route
  that removes objects.
- **No set-aside for the recipient.** After the check at the door, a member can put only grants
  from a device allowed to grant. Such a device can seal a key of its own making that opens and
  passes every check the recipient makes, so the recipient never asks. The endpoint would help
  only against a grant that does not open, and an attacker never needs to make one. It would also
  act on a client's word alone.
- **Directories from any member.** The signature proves a directory, not the uploader, as for a
  grant. The server stores a directory when the registry's Authority device signed it under the
  serial in the path, whoever puts it. A directory signed by any other key still gets `400`. The
  PCs check it again under the key they pinned.
- **What the server reads.** For a grant, it reads the clear fields it already checked: the
  format version, the Work Pack, the epoch, the recipient, the granting device, the creation hash,
  the signature, and the length of the sealed key. New: it compares the granting device with the
  registry's Authority device. It hashes the creation hash with the granting device into a Work
  Pack ID and into the creation event's name, and asks the store whether it holds that name. For
  a directory, it verifies the signature under the registry's Authority key instead of the
  uploader's, as it did when the two were the same device. The server never opens a sealed key,
  holds no private key, and never decrypts content. Events and section files are checked as
  before.

## Consequences

- Good, because a member, or a thief holding a member's device key, can no longer fill another
  PC's key slot, a recovery slot, or the slot of an epoch nobody used. The honest grant lands. No
  PC is locked out, and no rotation skips an epoch because of a member.
- Good, because the hosted Work Pack still removes nothing and replaces nothing. No member can set
  aside or overwrite an honest object.
- Good, because a team PC no longer raises N-17 for a Work Pack the Authority's PC has not synced
  yet, and a PC behind the directory in force learns it from any PC that holds it.
- Good, because the server still reads no content and no key.
- Bad, because on the hosted Work Pack the creating PC can no longer grant the first key once its
  creation event is stored. A slot it would grant again (ADR-0042) gets `403`. Its pull then
  reports that slot as refused, which raises N-17, until the Authority's PC grants the slot on its
  next sync. This happens when the creating PC sees a newly added PC before the Authority's PC
  has granted it the first key.
- Bad, because the registry must name the Authority device of the signed directory. After a
  take-over ([ADR-0041](ADR-0041-a-take-over-cuts-back-to-the-kept-event-and-a-sequencer-can-re-anchor.md)),
  the operator updates the registry before the successor's PC can grant a key or store a new
  directory. Until then, a PC may refuse a grant the server stored, and cannot set it aside.
- Bad, because the creating PC, or a thief holding its device key during its creating push, can
  still seal a key of its own making to a PC in that push. The PC keeps it and cannot open the
  tender's first-epoch events. The folder has the same limit. Closing it needs a commitment to
  the key that a PC checks before it keeps the key.
- Bad, because the server looks up the creation event and stores the grant in two store calls.
  A creating PC's grant checked just before its creation event lands is still stored. Only that
  PC's own key can sign one, and only at creation time, before any later PC is listed. One
  conditional put closes it once the index moves to PostgreSQL.
- Kept: the Authority's device may fill any slot of any epoch, as on the folder.

## Confirmation

- Red on 0f7dc21, green after `d82fd59`:
  `adr_0046_a_member_cannot_lock_a_pc_out_by_filling_its_key_grant_or_an_event_name_first`
  (`services/workpack-api/tests/sync.rs`) runs the scripted team's real PCs through the real
  server and the real hosted client, while a member fills a slot and an event name. Also red
  then green: `adr_0046_a_key_grant_is_stored_only_from_a_device_that_may_grant_its_epoch` and
  `adr_0046_the_server_stores_a_grant_exactly_when_a_pc_would_keep_its_key`
  (`services/workpack-api/tests/api.rs`).
- Red on `d82fd59`, green after `3ea2bde`:
  `adr_0046_a_team_pc_puts_back_the_directory_it_holds_before_the_authoritys_pc_syncs`
  (`sync.rs`).
- Green before and after, as guards:
  `an_envelope_is_refused_unless_the_uploading_device_signed_it_for_this_workpack_and_name`
  (a member's bytes under an event name were already refused), and
  `adr_0046_a_member_can_neither_set_aside_nor_replace_a_grant_or_an_event_a_pc_holds`.
- Renamed: `adr_0016_only_the_authority_device_stores_a_directory_it_signed_under_the_serial_it_signed`
  is now `adr_0016_a_directory_is_stored_only_when_the_authority_device_signed_it_under_its_serial`.
  A team PC now carries the genuine directory with `201`, and a directory a team PC signed gets
  `400`.
- Changed expectations: tests that stored a grant a team PC signed for epoch 2 or 3 now have the
  Authority's device sign it, and a team PC still carries it. In
  `fr_103_the_desktop_clients_hosted_transport_speaks_this_servers_contract`, a team PC's put of
  the Authority's directory now succeeds. `every_response_carries_the_security_headers` sends its
  `403` sample from a device outside the Work Pack.
- The red and green runs are kept locally in `.audit/evidence/wh/`.
