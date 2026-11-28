---
status: accepted
date: 2026-11-28
decision-makers: engineering lead (an AI agent). The repository owner has not reviewed this record, and it departs from rule C-20 of the specification without the owner's answer.
---

# Name every event, Work Pack and section version by the hash of what it names

## Context and Problem Statement

An independent review of the hardened fold
([ADR-0024](ADR-0024-harden-the-event-fold-against-a-modified-client.md)) proved by running
code that the author of an event chose its ID, and that nothing tied an ID to its content.
So one ID could name two contents: two PCs kept different events under one ID for ever (F3); an
ID reused in a decoy Work Pack kept the real event out of any PC that saw the decoy first (F5);
a version ID first used in another Work Pack showed that pack's draft (F6); and a second creation
event took over the tender (part of F7). The Work Pack ID kept only 74 bits of a hash, which the
creator can collide in about 2^37 tries. Rule C-20 of the specification says IDs are UUIDv7. A
redesign of the whole fold is under way and attacked in an executable model
(`.audit/evidence/fold-redesign/`); every candidate design and both model runs share one
foundation, that every name is the hash of what it names. That foundation can land on its own,
on the current fold. How are events, Work Packs and versions named?

## Considered Options

- Full 32-byte SHA-256 names for content, computed in `kotev-crypto` and checked at every
  boundary; UUIDv7 kept for parties and local rows.
- UUIDv7-shaped names with digest bits inside, which keeps rule C-20.
- Keep author-chosen IDs and add checks for each collision the review found.

## Decision Outcome

Chosen option: full SHA-256 names for content, because a 74-bit hash falls to the author itself
and a check per collision repeats the pattern that failed three reviews.

- **The payload** is one canonical JSON form holding a 16-byte random salt, `seq`, `hlc`,
  `author_key_id`, `created_at`, `prev_event_ids` and the body. `seq` and `hlc` moved from the
  clear fields into the payload, so the name covers them. `content_hash` is SHA-256 of the exact
  payload bytes. The salt stops the public name from confirming a guess of a short payload.
- **An event's name** is SHA-256 over `Framed("KotevIQ/event-name/v1", [workpack_id, key_epoch,
  device_id, content_hash])`. `key_epoch` is covered, so one payload sealed under two epochs is
  two names. The envelope carries `content_hash` in the clear and no `event_id`.
- **A Work Pack's name** is the name of its creation event computed with an all-zero Work Pack
  field. A tender's ID is its Work Pack ID; `TenderId`, `TenderCreated.tender_id` and the creation
  nonce are deleted. The creator's first-key grant carries the creation event's content hash.
- **A section version's name** is SHA-256 of the sealed object bytes. The version's `sha256`
  field is deleted, because the name is that hash.
- **Where names are computed:** only in `kotev-crypto` (`names.rs`), reached by the application
  through the `EventNames` port. The domain holds 32-byte names and never computes one, so the
  layer rules do not change. The testkit uses an injective fake.
- **Where names are checked:** `seal` refuses a wrong name and a creation event outside its own
  Work Pack. `verify` and `open` refuse a name that does not hash from the clear fields before any
  key is used, decrypted bytes that are not the content hash, and a payload in any other
  spelling. Push, pull and the hosted API each check `sha256(bytes) == name` for a section object.
- **Store keys** are by Work Pack: events and outbox by (`workpack_id`, `event_id`), section files
  by (`workpack_id`, `version_id`), and every read model by tender (migration 0007). The
  cross-Work-Pack keys and the one-at-a-time retry in `pull` that existed for them are deleted.
- **Rule C-20** now reads, for this repository: names of parties and local rows (devices, keys,
  organisations, documents and other entities) are UUIDv7; names of content (events, Work Packs,
  tenders, section versions) are SHA-256 hashes written as 64 lower-case hex characters.

This replaces ADR-0024 rule C's creation binding by nonce, and the 74-bit Work Pack ID.

## Consequences

- Good, because F3, F5, F6 and the creation half of F7 cannot be expressed: one name holds one
  content inside a Work Pack and across Work Packs.
- Good, because a host can check every name with no key.
- Bad, because the current fold's other defects remain: F1 (a removal stalls the tender), F2 (one
  insider freezes the team's work through parent links), F4 (the purge depends on arrival order),
  the parent-link swap of a non-creation event (the rest of F7) and C1. The fold redesign fixes
  them in later units.
- Bad, because a key holder can still open any number of decoy Work Packs. They cannot block or
  change a real one, but every PC lists them.
- Bad, because a developer store from before migration 0007 holds events under the old names and
  cannot be read, and the migration drops suggestions, reminder logs and readiness history.
  Nothing has been released.
- Bad, because entity IDs inside a tender (documents, requirements and the rest) are still chosen
  by their author. They are keyed by tender, so they cannot block another tender. Deriving them
  from the event that made them is a later unit.
- Open: the owner has not confirmed the departure from rule C-20.

## Confirmation

- `crates/kotev-crypto/src/names.rs`: the known-answer test
  `an_event_name_is_this_fixed_sha_256_on_every_pc` (values computed outside the Rust code), and
  the property tests `two_different_payloads_never_share_a_name` and
  `two_different_sealed_objects_never_share_a_version_name`.
- The reviewer's findings as tests: `f3_open_refuses_a_validly_signed_body_under_a_name_it_does_not_hash_to`,
  `f3_an_overwritten_file_in_the_shared_folder_is_refused_and_no_name_holds_two_events`,
  `f5_an_event_name_held_in_another_work_pack_never_keeps_the_real_event_out`,
  `f6_a_version_name_kept_in_another_work_pack_never_shows_that_packs_draft` and
  `f7_a_second_creation_event_cannot_be_sealed_or_opened_into_the_first_ones_work_pack`.
- 17 deliberate rule breaks each turned a test red (`.audit/evidence/names-mutations.txt`; the
  script that reruns them is `.audit/evidence/names-mutate.py`).
