---
status: accepted
date: 2026-11-26
decision-makers: repository owner, delegated to the engineering lead
---

# Pin the Authority's key on each PC by a code two people compare

## Context and Problem Statement

Every tender key is sealed to the devices of a directory the Authority signed
([ADR-0013](ADR-0013-key-hierarchy-and-key-delivery.md)). A PC checks that signature against the
Authority's public key. If a PC took that key from the Work Pack host, the host could present a
directory of its own, with a device of its own in it, and the next key would be sealed to the
host. How does the Authority's public key first reach a team PC, and how does a PC learn of a
new Authority key after the Authority's PC is replaced?

## Considered Options

- An out-of-band check. The Authority's PC shows a short code for its key, and each key holder
  confirms that code on their own PC when they import the signed directory.
- Trust on first use: pin whatever key signed the first directory the PC sees.
- A succession statement signed with the recovery key, so that a new Authority key is accepted
  without a ceremony.
- Ship the Authority's key inside the signed licence file.

## Decision Outcome

Chosen option: the out-of-band check, because an organisation has five to seven keys, the check
needs no new key type, and it leaves the host no moment at which it is trusted.

- The Authority's PC shows `VerifyingKey::fingerprint_code()`: 32 characters in groups of five,
  with a checksum, for the first 128 bits of a tagged SHA-256 of the key.
- The key holder imports the signed directory and types the code. `kotev_crypto::enrolment::enrol`
  reads the Authority entry of the directory, requires that key to have exactly that code,
  verifies the directory under it, and requires the directory to list this PC as active. Then
  the PC pins the key (`kotev_sync::OrgDirectory::enrol`).
- The code is read as a person types it. Case, dashes, spaces and the letters `O`, `I` and `L`
  are tolerated. Any other slip fails the code's checksum and is reported as a typing error.
- The pin is one row in the `pinned_directory` table of the encrypted store: the Authority key,
  the organisation ID, the highest directory serial accepted and the signed directory.
- When another key is already pinned, enrolment is refused. The key holder can confirm the
  replacement (`RePin::Confirmed`), and that confirmation is written to the audit log as
  `AuthorityKeyRePinned` before the pin changes. Confirmation does not replace the code.
- After enrolment a PC accepts a directory only when it verifies under the pinned key, belongs
  to the same organisation and has a serial not below the stored one.
- Replacing the Authority's PC is the same ceremony again on each PC.

The succession statement was deferred. The recovery kit restores access to data. It does not
vouch for a new Authority key, and it stays that way until pilots show that the ceremony is a
burden. Trust on first use was rejected because the first directory comes through the host. The
licence file was rejected because KotevIQ signs it, and KotevIQ must not be able to name an
organisation's Authority.

## Consequences

- Good, because a host that swaps the directory is refused on the code, before anything is
  pinned.
- Good, because a rolled-back directory is refused twice: by the rule, and by a trigger on the
  table that stops the stored serial going back under one key.
- Good, because a replaced pin leaves a record in the hash-chained audit log.
- Bad, because the ceremony costs each key holder a minute and a phone call, at enrolment and
  again when the Authority's PC is replaced.
- Bad, because the screens for it are not built. The operations exist and are tested.
- Bad, because between the replacement of the Authority's PC and the re-pinning on a team PC,
  that PC refuses the new Authority's directory and reports it. It keeps working with the old
  one.
- Neutral, because a 128-bit code makes a second key with the same code out of reach, and the
  checksum catches a slip before the comparison.

Revisit when a pilot reports the ceremony as a burden, or when an organisation needs more than
seven keys.

## Confirmation

- `crates/kotev-crypto/src/enrolment.rs` holds the rule as pure functions with tests named
  `adr_0015_*`: a matching code, a typed code, another key's code, a second key without and with
  confirmation, a rollback under the same key, and a directory that does not list the PC.
- `crates/kotev-sync/tests/key_management.rs`:
  `adr_0015_enrolment_with_a_wrong_fingerprint_refuses_and_pins_nothing` and
  `adr_0015_re_enrolment_without_the_explicit_confirmation_refuses_and_with_it_is_written_to_the_audit_log`.
- `crates/kotev-store/tests/keys.rs`:
  `adr_0015_the_pinned_authority_key_and_directory_survive_a_restart`.
