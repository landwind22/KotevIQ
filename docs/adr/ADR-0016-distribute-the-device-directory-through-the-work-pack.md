---
status: accepted
date: 2026-11-26
decision-makers: repository owner, delegated to the engineering lead
---

# Send the signed device directory through the Work Pack, one immutable object per serial

## Context and Problem Statement

When the Authority adds a successor's PC or revokes one, it signs a new device directory
([ADR-0013](ADR-0013-key-hierarchy-and-key-delivery.md)). Every other PC needs that directory
before it can verify the successor's events or stop granting keys to the revoked PC. A PC already
trusts the Authority's key ([ADR-0015](ADR-0015-enrol-a-pc-by-fingerprint.md)). How does a new
directory reach the other PCs?

## Considered Options

- Through the same transport as everything else, as an immutable object per serial inside each
  Work Pack.
- By hand: the Authority exports a file and each key holder imports it.
- Inside the event stream, as an event.

## Decision Outcome

Chosen option: through the transport, because a PC then learns of a successor's PC on its next
pull with no manual step, and the directory needs no secrecy and carries its own signature.

- `ObjectKind::Directory { serial }` names the object `directory/<serial>.json`. The serial is
  a decimal `u64` in its one canonical spelling.
- The Authority's PC puts the directory in force into a Work Pack when it opens one, when it
  rotates a key, and on any pull that finds it missing (`WorkPackSync::deliver_keys`, `pull`).
- A pull fetches the directories above the stored serial first, lowest first, before grants and
  events. Each is accepted only under the pinned key and never below the stored serial. The PC
  stores the highest and uses it as the source of devices for that round.
- A directory that fails is listed in `PullReport::refused`, which raises alert N-17, and is
  never adopted. The rest of the pull goes on with the directory the PC trusts.
- The name only says where to look. The serial that counts is the one the Authority signed.
- The hosted API serves `PUT` and `GET /v1/workpacks/{workpack_id}/directory/{serial}`, with a
  64 KiB limit. Only the Work Pack's Authority device may `PUT`. The server verifies the
  directory with `directory::verify` against that device's registered key, and requires the
  signed serial to equal the serial in the path.

The event stream was rejected because a PC cannot open an event before it trusts the device that
wrote it, and the directory is what tells it which devices to trust. Export by hand was rejected
as the default because a missed import leaves a PC refusing a colleague's work.

## Consequences

- Good, because adding a successor's PC needs one ceremony, on the successor's PC only.
- Good, because a host that stores a directory signed with another key, or serves an older one
  under a newer name, is refused and reported.
- Good, because a revoked PC also learns that it is inactive, from the same object.
- Bad, because a refused directory stays in the Work Pack and is reported on every pull until
  someone removes it. A shared folder lets anyone with access write one.
- Bad, because the host can withhold a new directory. A PC then keeps the old one, cannot verify
  a successor's events, and reports them as waiting. The host gains nothing readable.
- Neutral, because the directory lists device IDs, public keys, key IDs and roles in the clear.
  The host already sees device IDs on every envelope. It holds no names.

Revisit when the hosted API gets registry management, so that the server's registry and the
signed directory are fed from one source.

## Confirmation

- `crates/kotev-app/src/ports.rs`: the two `ObjectName` tests cover the directory name and its
  hostile spellings.
- `crates/kotev-sync/tests/key_management.rs`:
  `adr_0016_a_team_pc_pinned_at_serial_1_learns_of_a_successors_pc_through_a_pull_and_can_then_open_its_events`,
  `adr_0016_a_directory_signed_by_any_other_key_is_refused_and_reported_while_the_rest_of_the_pull_proceeds`
  and `adr_0016_an_older_directory_served_again_is_refused_and_the_revoked_pc_stays_out`.
- `services/workpack-api/tests/api.rs`:
  `adr_0016_only_the_authority_device_stores_a_directory_it_signed_under_the_serial_it_signed`.
- `crates/kotev-store/tests/keys.rs`:
  `adr_0016_under_one_authority_key_the_stored_serial_never_goes_back`.
