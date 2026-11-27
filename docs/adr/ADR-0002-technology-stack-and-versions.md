---
status: accepted
date: 2026-11-26
decision-makers: repository owner
---

# Use the specification's stack, with versions resolved on 2026-11-26

## Context and Problem Statement

Section 6 of the specification recommends a stack: a Tauri 2 desktop app with a Rust core and a
React interface, a bundled Python worker for parsing, SQLite with SQLCipher, FTS5 and
sqlite-vec as the one local store, llama.cpp for local models, and RustCrypto for encryption.
Its version table was written earlier in 2026 and some of it is out of date. Two Tauri security
advisories were published after it, and several crates moved a major version. Which versions do
we build on, and what do we do where the specification's facts are wrong?

## Considered Options

- Take the specification's stack and resolve every version from the live registries on the day
  the repository starts, correcting the table where the facts changed.
- Take the specification's version table as written.
- Re-open the stack choice itself.

## Decision Outcome

Chosen option: the specification's stack with versions resolved from the live registries on
2026-11-26, because the stack's reasons still hold and the table's versions do not. The
lockfiles (`Cargo.lock`, `worker/uv.lock`, `pnpm-lock.yaml`) are the source of truth from now
on. The table below records what was resolved on the day and where it differs from the
specification.

| Part | Version on 2026-11-26 | Difference from the specification |
|---|---|---|
| Rust | 1.100.0, edition 2024, pinned in `rust-toolchain.toml` | none |
| Tauri | 2.12.7 is current. Pin 2.11.6 or later. | The specification says 2.11. GHSA-7gmj-67g7-phm9 (CVE-2026-42184) is fixed only in 2.11.1 and GHSA-w28w-mhc8-qvjv (High) only in 2.11.6. Tauri 3 is an alpha and is not used. |
| Tauri isolation pattern | on | Still recommended. ES modules do not load in the isolation frame, so the isolation script is a classic script. |
| tauri-specta | 2.0.0-rc.29, pinned exactly | Still a release candidate. A bindings drift check guards it. |
| rusqlite | 0.43.0 with `bundled-sqlcipher-vendored-openssl` | The specification says 0.40. 0.43 bundles SQLCipher 4.20 on SQLite 3.54.1. |
| sqlite-vec | 0.1.9, pinned exactly (`=0.1.9`) | Pre-1.0 with no commits since May 2026. If it breaks, search falls back to FTS5 only. |
| chacha20poly1305, x25519-dalek, ed25519-dalek | 0.11.0, 3.0.0, 3.0.0 | No open RustSec advisories on 2026-11-26. |
| hpke | 0.15.2 | Implements RFC 9180. No paid audit. The key-wrapping choice is ADR-0013. |
| crypto_box | not used | Stable is 0.9.1 from 2023. The audit covered 0.7.1. |
| vsss-rs | 6.0.1 for the 2-of-3 recovery kit | Audit coverage of this version is unverified. The `sharks` crate has RUSTSEC-2024-0398 and `deny.toml` bans it. |
| keyring | 4.2.0 | OS keystore access. |
| reqwest, lettre, rustls | 0.13.5, 0.11.24, 0.23.46 | Linked only by the crates ADR-0003 names. |
| tokio | 1.54.1 | Broadcast channel and edges only (ADR-0005). |
| jiff | 1.0.3 | The specification says "current". |
| Python | 3.12 or later | none |
| Docling | 2.153.0, MIT | The specification says 2.138.0. |
| presidio-analyzer, rapidocr | 2.2.366, 3.10.0 | Optional extras of the worker. |
| React, TypeScript, Vite | 19.3.1, 5.9.3, 8.3.8 | none |
| Biome, Vitest, Zod | 2.6.9, 5.1.2, 4.6.7 | none |
| Hosted Work Pack object store | SeaweedFS (Apache-2.0) or Garage (AGPL-3.0) | MinIO's community edition is archived. `deny.toml` bans the `minio` crate. |
| Tooling | Opengrep 2.1.0, OSV-Scanner 2.7.1, zizmor 1.33.1, actionlint 1.7.12, gitleaks 8.30.1, typos 1.52.2, cargo-deny 0.22.1, lefthook 2.x, Renovate 44, release-please 17 | None of these is deprecated. |

The specification's licence allow-list is MIT, Apache-2.0, BSD, ISC, Zlib and MPL-2.0. The
resolved tree needs two more, and [`deny.toml`](../../deny.toml) widens the list by exactly these:

- `Unicode-3.0`, for `unicode-ident` and for the `idna` and ICU4X crates that `reqwest` and
  `lettre` pull in to handle international domain names. It is a permissive data licence.
- `0BSD`, for `quoted_printable` under `lettre`. It is BSD without the attribution clause.

Two crates get a per-crate exception instead of a wider list. `sqlcipher-src` 420.0.0 declares
`MIT AND BSD-3-Clause AND blessing AND WTFPL`: SQLite's public-domain blessing and the bundled
libtomcrypt's WTFPL. The store builds SQLCipher with the vendored OpenSSL, and whether any
libtomcrypt code is linked has not been checked. `borrow-or-share` (MIT-0, under `jsonschema`)
is MIT without the attribution clause. `webpki-roots` (CDLA-Permissive-2.0) stays denied:
`kotev-notify` uses `ring` and the operating system's certificate store instead of a bundled
CA list.

The model choices and their licences are in
[ADR-0011](ADR-0011-model-and-data-licences.md). The standards these versions are measured
against are in [ADR-0012](ADR-0012-standards-baseline-november-2026.md).

## Consequences

- Good, because the two Tauri advisories cannot ship. The pin starts at the fixed release.
- Good, because the versions are the ones the lockfiles hold, so this record and the build agree
  on the day it was written.
- Bad, because three security-relevant crates are pre-1.0 or a release candidate
  (sqlite-vec, tauri-specta, hpke). Each is pinned exactly, and updating one needs the
  evaluation suite and a reviewer from both technical founders.
- Bad, because the table goes stale. Renovate proposes updates monthly
  ([ADR-0010](ADR-0010-supply-chain-and-release-signing.md)), and the lockfiles, not this table,
  say what is current.

## Confirmation

- `cargo deny --locked check` fails on a banned crate, an advisory or a licence outside the list.
- OSV-Scanner reads all three lockfiles on every pull request.
- The desktop shell's `Cargo.toml` must declare `tauri = "2.11.6"` or a later 2.x version.
  Cargo reads that as 2.11.6 up to, but not including, 3.0. The shell does not exist yet, so no
  check enforces this today.
