---
status: accepted
date: 2026-11-26
decision-makers: repository owner
---

# Enforce the layers and the network rule with a tested script over `cargo metadata`

## Context and Problem Statement

Section 9 of the specification fixes clean architecture: the domain depends on nothing that
performs I/O, the application layer depends only on the domain, feature crates never depend on
each other, and adapters never depend on a feature. It also says a CI script reads
`cargo metadata` and fails the build on a forbidden edge.

The same section says there are "no network calls outside kotev-ai and kotev-sync". Section 6
and the crate list also give kotev-notify the jobs of sending email (SMTP, Microsoft Graph,
Gmail API), ntfy push and SMS gateway calls, all of which need a network client. The hosted
Work Pack API and the desktop shell need one too. The two statements cannot both hold. How do
we enforce the layers, and which crates may open a connection?

## Considered Options

- A Node script over `cargo metadata`, with its own unit tests, run in the local gate and in CI.
- `cargo-deny`'s `[bans]` with per-crate `wrappers` lists.
- Rely on code review.

## Decision Outcome

Chosen option: `scripts/check-boundaries.mjs`, because a layer rule is a table, and a table in a
small script with tests is easier to read and to change than ban lists spread through
`deny.toml`. The script also checks that every crate inherits the workspace lints, which forbid
`unsafe` code, with `kotev-store` as the one exception for loading sqlite-vec.

The network rule follows the crate responsibilities, not the sentence. Only `kotev-ai`,
`kotev-sync`, `kotev-notify`, `kotev-workpack-api` and `kotev-desktop` may depend on `reqwest`,
`lettre`, `hyper`, `ureq`, `axum` or `tokio-tungstenite`. A crate that cannot link a network
client cannot send a file anywhere.

A dependency check cannot see `std::net`, which every crate can reach. The Opengrep rule
`kotev-network-outside-allowed-crates` in `.opengrep/rules/network.yaml` covers that at source
level, for the same list of crates.

## Consequences

- Good, because a forbidden edge fails `scripts/verify.sh` before review, with a message that
  names the rule.
- Good, because kotev-notify can send reminders without a special case.
- Bad, because the specification's sentence about network calls is now narrower than the code.
  This record is the reference until the specification is revised.
- Bad, because a new crate must be added to the script's layer table before the build passes.
  That is deliberate. Nobody adds a crate without choosing its layer.

## Confirmation

- `node --test scripts/check-boundaries.test.mjs` proves each rule fails on a planted edge,
  including `only the named crates may link a network client`.
- `node scripts/check-boundaries.mjs` runs in `scripts/verify.sh` and in CI.
- `opengrep test --config .opengrep/rules .opengrep/fixtures` proves the source-level rule, and
  CI scans the repository with it.
