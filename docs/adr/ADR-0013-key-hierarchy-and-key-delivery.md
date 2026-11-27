---
status: accepted
date: 2026-11-26
decision-makers: repository owner, delegated to the engineering lead
---

# Use one content key per tender and epoch, deliver it in signed grants, and remove a PC in the event stream

## Context and Problem Statement

Five to seven PCs write to one tender offline and sync through a host that stores only
ciphertext. Three claims have to hold together. Every PC reaches the same state from the same
events. The host cannot read anything. The organisation can remove a PC and can recover when the
Authority's PC is lost.

The specification fixes the outline: a recovery key split two-of-three, one content key per
tender shared to each authorised device, and one key pair per device (the key hierarchy row
of its technology stack). [ADR-0022](ADR-0022-adopt-the-defaults-for-the-nine-founder-decisions.md) adopts one
content key per tender (its decision 3). The specification leaves the constructions open, and
the crates had been built separately. Which constructions does the product use, how does a key
reach a PC, and what exactly happens when a PC is removed?

## Considered Options

For wrapping a content key to a device:

- HPKE base mode (RFC 9180) with DHKEM(X25519, HKDF-SHA256), HKDF-SHA256 and ChaCha20-Poly1305,
  from the `hpke` crate.
- A libsodium sealed box, from the `crypto_box` crate.

For delivering a key:

- Key grants only: one signed object per recipient, stored beside the event stream.
- Wrapped keys inside the `KeyEpochRotated` event, with grants only for the first key and for
  late joiners.

For removing a PC:

- By device, in the tender's own event stream.
- By key, from the list of devices that are active now.

For keeping content keys on a PC:

- A table in the SQLCipher store.
- The operating system's keystore, through the `keyring` crate.

## Decision Outcome

Chosen: HPKE base mode, grants as the only delivery path, removal by device in the stream, and
a vault table in the encrypted store.

**The keys.**

- Each PC has a device identity: an Ed25519 key that signs and an X25519 key that receives
  content keys (`kotev_crypto::DeviceIdentity`).
- Each tender has one content key per key epoch (`ContentKey`). Epochs start at 1.
- Events and section files are sealed with XChaCha20-Poly1305 under the content key. An event
  travels in an envelope whose clear fields are also the associated data. The author's device
  signs the envelope with Ed25519 over framed bytes (`kotev_crypto::Framed`), never over JSON.
- The organisation has a recovery key. `RecoveryKey::split` cuts it into three printed shares
  with Shamir's scheme over GF(256), from `vsss-rs`. Any two rebuild it, and the rebuilt key is
  checked against a stored fingerprint. An X25519 key pair derived from the recovery key is the
  recovery slot.

**Wrapping.** A content key is sealed to a recipient with HPKE. The `info` input binds the Work
Pack, the epoch and the recipient, so a sealed key moved elsewhere does not open. HPKE was chosen
over sealed boxes because it is an IETF standard with published test vectors, which the tests
reproduce, and because `hpke` 0.15 builds on the same curve and cipher crates as the rest of the
workspace. Neither `hpke` nor `vsss-rs` states a paid audit of the release in use. Their audit
status is unverified.

**Delivery.** A key travels only in a key grant (`kotev_crypto::grant`): the key sealed to one
recipient, signed by the granting device, stored as `keys/<epoch>-<device>.json` or
`keys/<epoch>-recovery.json`. No event carries a key. `KeyEpochRotated.wrapped_keys` is removed,
so there is one path to check.

- Opening a Work Pack makes the first key. The next push grants it to every active device and
  to the recovery slot before the first event is uploaded (`WorkPackSync::open_work_pack`,
  `deliver_keys`).
- A pull takes directories first, then grants, then events. A key goes into the vault only when
  `grant::may_grant` allows the granter. The key of epoch 1 may come from any active device,
  because any key holder may create a tender. The key of any later epoch comes only from the
  Authority's device.
- The recipients of every grant come from the directory the Authority signed, never from a
  list the host supplies.

**The directory and the roster.** The Authority signs a device directory with a serial that only
grows (`kotev_crypto::directory`). It lists every PC ever registered, active or inactive. The
roster the event fold uses is that full list, so what a PC wrote while it was a member still
replays after the PC is removed. How a PC comes to trust the Authority's key is
[ADR-0015](ADR-0015-enrol-a-pc-by-fingerprint.md). How a new directory reaches the other PCs is
[ADR-0016](ADR-0016-distribute-the-device-directory-through-the-work-pack.md).

**Removal.** A rotation (`WorkPackSync::rotate_key`) does two things. It makes the next epoch's
key and grants it to the active devices of the directory. It writes a `KeyEpochRotated` event,
sealed under the old epoch, that names the removed PCs in `removed_device_ids`.

- The fold keeps `removed_devices`. An event from a removed PC that sorts after the rotation is
  refused by every PC. Everything that PC wrote before stays applied.
- Removal is by device. A successor's PC on the same key is a different device, so it keeps
  writing (UC-16).
- The rotation is refused while the directory still lists a removed PC as active, because that
  PC would be granted the new key.
- The Authority cannot remove its own PC in a rotation. A lost Authority PC is replaced with
  the recovery kit (UC-13, `WorkPackSync::recover_keys`).

**The vault and shredding.** A PC keeps its content keys in the `content_key` table of the
SQLCipher store (`kotev_store::Store` implements `KeyVault`), so they survive a restart.
Destroying a tender's keys destroys the tender. After a shred no page of the store file and no
frame of its write-ahead log holds the key, because `secure_delete` zeroes the deleted row and a
`TRUNCATE` checkpoint empties the log. A pull of a shredded tender takes nothing, so a grant
still stored in the Work Pack does not bring the key back. The store key and the device identity
are protected by the operating system's own APIs, as
[ADR-0020](ADR-0020-protect-local-secrets-with-the-os-data-protection-apis.md) records. The
`keyring` crate was not used, because its dependency tree fails the advisory gate.

## Consequences

- Good, because a replay accepts what a removed PC wrote before its removal. The earlier design
  listed only active devices and refused those events.
- Good, because a PC that holds nothing but its identity and a verified directory can join a
  tender from the Work Pack alone.
- Good, because a host that adds a device of its own, or serves an old directory again, is
  granted nothing.
- Good, because two consequences that
  [ADR-0014](ADR-0014-hosted-work-pack-api.md) listed as open are closed. The request message
  exists once, in `kotev_crypto::request`. The server verifies a grant before it stores it.
- Bad, because there is no forward secrecy and no post-compromise security. A PC that leaves
  keeps every key it was granted, and can read what was published under them. The specification
  accepts this for five to seven keys and names MLS (RFC 9420) for larger groups.
- Bad, because a removed PC that still holds an old key can write an event with a clock value
  before the rotation, as long as it is later than the PC's own last event. Every PC then
  applies it, and all PCs still agree. An offline writer and a backdating one cannot be told
  apart in a system that accepts offline work.
- Bad, because names in a Work Pack are immutable. An active member, or the host, can fill a
  grant slot with other bytes first. The recipient refuses them and reports it, and cannot be
  granted that epoch until the name is freed. This denies access. It discloses nothing.
- Bad, because an inactive PC that no rotation has removed can still write under a key it
  holds. Suspending a key takes effect for writing only when a rotation removes the PC, and a
  removed PC does not come back under the same device ID.
- Bad, because after the Authority's PC is replaced, a grant of a rotated epoch that the old
  Authority's PC signed is no longer accepted by a PC that takes it up late. The new Authority
  rotates each tender, which grants a fresh epoch under its own name.
- Neutral, because shredding leaves what is outside the store file: disk blocks the file system
  freed without overwriting, and earlier copies or backups of the file. Those are ciphertext
  under the store key. The decrypted section files a PC keeps are the shell's to delete.

Revisit when a pilot organisation needs more than seven keys, or when an audit of `hpke` or
`vsss-rs` is published or found missing for the release in use.

## Confirmation

- `crates/kotev-domain/tests/fold_properties.rs`:
  `uc_16_a_handover_replays_in_full_in_any_arrival_order` and
  `uc_16_everything_a_pc_wrote_before_its_removal_stays_applied_and_its_later_event_is_refused`.
- `crates/kotev-crypto/src/grant.rs`:
  `the_first_key_may_come_from_any_active_device_and_a_later_key_only_from_the_authority`.
- `crates/kotev-crypto/src/wrap.rs` reproduces the RFC 9180 appendix A.2.1 vector.
- `crates/kotev-store/tests/keys.rs`:
  `fr_23_after_a_shred_no_page_of_the_store_file_and_no_log_frame_holds_the_key` reads every
  decrypted page of the file after a shred.
- `crates/kotev-sync/tests/key_management.rs` runs the real store, the real cryptography and a
  shared folder together: a first key taken by grant, the hand-over to a successor's PC
  (UC-16), recovery with two shares (UC-13), a host that injects a device or replays a
  directory, and a pull after a shred.
- Each rule was broken on purpose in a private copy of the workspace, and the test named for it
  went red.
