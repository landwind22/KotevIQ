---
status: accepted
date: 2026-12-19
decision-makers: engineering lead (an AI agent), requested by repository owner. Not yet reviewed by counsel or a second technical founder.
---

# Place Sia decentralized blob storage behind the hosted Work Pack API's `Store` seam, not directly in the desktop client

## Context and Problem Statement

KotevIQ's Work Pack carries only ciphertext and opaque object identifiers ([ADR-0014](ADR-0014-hosted-work-pack-api.md)).
Phase 2 stores it in a shared folder (`FolderTransport`) and Phase 3 places it behind the hosted
Work Pack API (`services/workpack-api`), whose `Store` trait is explicitly designed as a seam for
object storage (`SeaweedFS` or Garage) paired with a metadata index.

By December 2026, the Sia Foundation published its Rust SDK (`SiaFoundation/sia-sdk-rs`, crate
`sia_storage 0.13.6`, MIT license, Rust Edition 2024) communicating with `indexd` (hosted
`sia.storage` or self-hosted `indexd` + PostgreSQL) with client-side encryption, Reed-Solomon
erasure coding, `PackedUpload` (`upload_packed`) for small objects below Sia's 4 MiB sector
granularity, and `S3d` (an S3-compatible gateway to `indexd`).

Should KotevIQ integrate Sia SDK directly as a desktop `Transport` in `kotev-sync`, place it
behind `services/workpack-api`'s `Store` seam, or reject it altogether?

## Considered Options

- **Option 1: Direct `SiaTransport` in `crates/kotev-sync`.** Each desktop PC links `sia_storage`
  and syncs directly with `indexd`.
- **Option 2: `SiaStore` behind `services/workpack-api`'s `Store` trait.** `workpack-api` owns
  per-device Ed25519 request auth, immutability (`409 Conflict`), epoch-aware key-grant rules
  ([ADR-0046](ADR-0046-the-hosted-work-pack-takes-a-key-grant-only-from-a-device-that-may-grant-it-and-a-directory-from-any-member.md)),
  recipient-only `set_aside`
  ([ADR-0050](ADR-0050-the-hosted-work-pack-lets-the-pc-a-key-grant-is-sealed-to-set-it-aside.md)),
  and the monotonic `stored_at` index, while delegating encrypted blob durability to a
  `SiaBlobClient` seam (or Sia's `S3d` S3-compatible gateway in production).
- **Option 3: Do not consider Sia storage.**

## Decision Outcome

Chosen option: **Option 2 (`SiaStore` behind `services/workpack-api`'s `Store` trait)**, with
the direct `sia_storage` crate dependency **deferred** until its upstream supply-chain blockers
resolve (or accessed out-of-process via Sia's `S3d` gateway).

### Why behind `workpack-api` instead of direct desktop `kotev-sync`

1. **Device revocation and insider DoS.** `sia_storage` authenticates to `indexd` with an
   `AppKey` derived from a single recovery phrase. Sharing one `AppKey` across 5–7 desktop PCs
   lets a stolen or revoked PC unpin or overwrite indexer records until every remaining PC
   rotates its `AppKey`. Placing `SiaStore` behind `workpack-api` keeps the `AppKey` exclusively
   on the organisation's server while preserving per-device Ed25519 authentication and
   immutability.
2. **Small-object packing and ordered paging.** KotevIQ emits hundreds of 1–2 KiB JSON events and
   key grants, whereas Sia erasure-codes into 4 MiB sectors. `workpack-api` serves instant
   `stored_at`-ordered index pages from its metadata store while `SiaBlobClient` batches small
   blobs via packed uploads (`upload_packed`).
3. **EPC data residency (critical constraint).** KotevIQ's
   [security specification](../security/security-specification.md) forbids cross-border data
   flows without counsel sign-off. The public Sia network distributes erasure-coded shards
   globally across independent `hostd` nodes. Production EPC deployments using Sia **must** run a
   self-hosted `indexd` configured with geo-pinned/jurisdiction-restricted storage hosts (or
   private enterprise `hostd` nodes) and obtain counsel sign-off for the target country.
4. **Crypto-shredding alignment (C-15 / FR-88).** KotevIQ shreds closed tenders by destroying
   tender content keys and purging local SQLCipher stores. `SiaStore::delete` writes a durable
   tombstone first and then calls `SiaBlobClient::delete` to unpin every blob from `indexd`,
   combining cryptographic erasure with storage reclamation.
5. **Air-gapped and Phase 2 defaults stay untouched.** `kotev-desktop` links zero Sia code and
   continues to pass its loopback-only network-namespace privacy check (`unshare -rn`).

### Supply-chain gate audit of `sia_storage 0.13.6` (measured 2026-12-19)

Running `cargo deny check` against KotevIQ's `deny.toml` on `sia_storage 0.13.6` (`sia_core
0.6.1`) produced two hard gate failures (zero CVEs, zero unsoundness advisories):

| Finding | Crate path | Reason `deny.toml` rejects it |
|---|---|---|
| `RUSTSEC-2026-0543` (`unmaintained`) | `sia_storage 0.13.6` -> `sia_core 0.6.1` -> `chrono 0.4.46` | `deny.toml` sets `unmaintained = "all"` (`chrono` is unmaintained; recommends `jiff` or `time`). |
| Rejected licence `CC0-1.0` | `sia_core 0.6.1` -> `bip39 3.0.0`, `bitcoin_hashes 0.14.101`, `hex-conservative 0.2.3` | `CC0-1.0` is not in `deny.toml`'s allow-list (`CONTRIBUTING.md`: thresholds only tighten without founder ADR + VEX). |

Accordingly, `services/workpack-api/src/sia_store.rs` ships **without adding `sia_storage` to
`Cargo.lock`**:

- Defines `SiaBlobClient` (`upload_and_pin`, `download`, `delete`), `SiaObjectRef`, `SiaConfig`
  and `SiaStore<C>` implementing `Store` with an atomic on-disk metadata index, SHA-256
  integrity checks on download, racing-writer orphan-pin cleanup, and durable tombstones.
- Provides `InMemorySiaClient` (a deterministic offline `indexd` + packed-slab simulator) for
  unit, integration, fault-injection and multi-PC `HostedTransport` simulation tests.
- Once upstream `sia-sdk-rs` drops `chrono` (e.g. for `jiff`) and founders approve `CC0-1.0`
  (or via Sia's out-of-process `S3d` S3-compatible gateway), a production `SiaSdkClient` wraps
  `sia_storage::Sdk` (`Builder::new` -> `connected(&AppKey)` -> `upload` / `upload_packed` +
  `pin_object`, `download`, `delete_object`) behind the exact `SiaBlobClient` trait with zero
  changes to `SiaStore` or `workpack-api`'s HTTP surface.

## Consequences

- Good, because `workpack-api` can target decentralized Sia storage with full immutability,
  per-device revocation, tamper detection on download, and multi-PC simulation coverage while
  adding zero external crates and keeping `cargo deny --all-features` 100% green.
- Good, because no desktop crate gains a network dependency or Sia credential surface.
- Bad, because live Sia mainnet/testnet I/O requires either a future `sia_storage` feature crate
  (once `RUSTSEC-2026-0543` and `CC0-1.0` are resolved) or bridging through `S3d` once the S3
  `Store` adapter lands.
- Neutral, because `SiaStore` keeps its own index file on disk (a stand-in for PostgreSQL, like
  `FsStore`'s directory scan).

## Confirmation

- `services/workpack-api/tests/sia_store.rs` proves the `Store` contract, restart persistence,
  upload failure rollback, download tamper rejection, concurrent writer pin cleanup, and a full
  multi-PC `HostedTransport` tender sync backed by `SiaStore`.
- `cargo deny --locked --all-features check` continues to pass across Linux, Windows and macOS
  targets with zero lowered thresholds.
- `scripts/check-boundaries.mjs` confirms `kotev-workpack-api` keeps its allowed dependency set.
