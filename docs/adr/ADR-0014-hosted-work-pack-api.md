---
status: accepted
date: 2026-11-26
decision-makers: repository owner
---

# Authenticate the hosted Work Pack API with device signatures, and store ciphertext only

## Context and Problem Statement

Phase 3 lets a client keep its Work Pack on a server in a region it chooses instead of a shared
folder (FR-103). The product's claim is that KotevIQ cannot read what is published. The server
must make that claim true by construction: it holds no content key, never decrypts, and learns
only sizes, times and identifiers. How does a PC prove who it is to that server, and what may the
server check and store?

## Considered Options

- Device-signed requests: each request carries an Ed25519 signature made with the key the device
  already holds for sync envelopes. No passwords and no sessions.
- Accounts with passwords and session tokens, as the specification's word "sign-in" suggests.
- Mutual TLS with a client certificate per device.

## Decision Outcome

Chosen option: device-signed requests, because a device already has a signing key that the
organisation controls, and a password or session would give the server a secret worth stealing.

- Every request except `GET /healthz` carries `X-Kotev-Device`, `X-Kotev-Timestamp` and
  `X-Kotev-Signature`. The signature covers a framed message tagged `kotev-api-v1`: the method,
  the path with its query, the SHA-256 of the body, the timestamp and the device ID. The server
  refuses a timestamp more than 5 minutes from its clock.
- The server knows which devices belong to which Work Pack, each device's public key, and which
  device is the Authority's. It reads this registry from a file at start. It holds no names.
- Objects are immutable. A `PUT` of a name that exists succeeds with identical bytes and fails
  with `409` for different bytes. A `PUT` into a deleted Work Pack fails with `410`.
- On an event upload the server verifies the envelope with `kotev_crypto::envelope::verify`,
  which needs no key: the envelope's signature, its Work Pack and its author device must match
  the request. A device cannot upload an envelope another device wrote.
- A device that is not a member gets the same `403` whether or not the Work Pack exists.
- Only the Authority's device may delete a Work Pack (FR-88).
- Storage sits behind a `Store` trait. The filesystem implementation writes a temporary file,
  syncs it and hard-links it into place, so it never replaces a file.

The client is `kotev_sync::hosted::HostedTransport`, behind the cargo feature `hosted`.

## Consequences

- Good, because the server stores nothing that reads a bid: a test seals an event, stores it and
  scans every file and log line for a plaintext marker.
- Good, because there is no password database and no session store to protect.
- Good, because a replayed request is harmless: every operation is idempotent.
- Bad, because the message construction exists twice, once in the client and once in the server.
  A known-answer test and an end-to-end test hold them together. Moving it into `kotev-crypto` is
  open work.
- Bad, because the registry has no reload, no rotation and no management API yet. Adding or
  revoking a device needs a restart.
- Bad, because the server does not verify a key grant's inner signature yet. A member device
  could store a malformed grant under a free name. Clients verify every grant before use.
- Neutral, because TLS is the reverse proxy's job. The proxy must not rewrite the path or the
  query, because the signature covers them.

Not built: S3-compatible storage (SeaweedFS or Garage) and PostgreSQL metadata, which are the
production targets behind the `Store` trait, and WebSocket notifications. Clients poll the index.

## Confirmation

- `services/workpack-api/tests/api.rs` holds the rule tests: membership, immutability, stale
  timestamps, an altered body, a signature for another path, an envelope from another device,
  the Authority-only delete and the size limits.
- `services/workpack-api/tests/ciphertext_only.rs` scans the data folder and the log for
  plaintext.
- `services/workpack-api/tests/client_contract.rs` runs the real client against the real server
  over a socket on 127.0.0.1.
- `scripts/check-boundaries.mjs` allows this crate to depend only on `kotev-domain` and
  `kotev-crypto`.
