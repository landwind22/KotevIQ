---
status: accepted
date: 2026-11-26
decision-makers: repository owner, delegated to the engineering lead
---

# Accept SLSA Build Level 1 for the pilot, and keep release signatures off the public log

## Context and Problem Statement

[ADR-0010](ADR-0010-supply-chain-and-release-signing.md) signs release provenance with cosign v3
and a key held as a secret of a protected release environment. That is SLSA Build Level 1,
because the build steps can reach the key. Level 2 needs a key that only the build platform can
use. GitHub's own attestations would give Level 2, but for a private repository they need
GitHub Enterprise Cloud. ADR-0010 left two questions to the owner: is Level 1 acceptable, and may
signatures go to the public Rekor transparency log?

## Considered Options

- Accept Level 1 for the pilot. Sign with a key in the protected `release` environment. Do not
  upload to the public log.
- Buy GitHub Enterprise Cloud now and use its attestations for Level 2.
- Hold the signing key in a key service (OpenBao or a cloud KMS) that only the release
  environment can call, for Level 2 without Enterprise Cloud.
- Upload signatures to the public Rekor log.

## Decision Outcome

Chosen option: accept Level 1 for the pilot and keep signatures off the public log, because the
pilot has two or three client organisations who receive `cosign.pub` directly, and neither an
Enterprise plan nor a key server is justified before a first release exists.

- Releases are signed with a cosign key pair. The private key and its password are secrets of the
  `release` environment, which requires a reviewer and accepts only `v*.*.*` tags.
- Signatures and provenance are attached to the release as bundle files. Nothing is uploaded to
  the public Rekor log, because an entry there would reveal that a private product exists, its
  artifact names and its release cadence.
- KotevIQ states the level honestly: release notes and the security specification say "SLSA
  Build Level 1".
- The cosign v3 command line in `.github/workflows/release.yml` stays behind its guard step until
  a person has checked it against cosign's v3 documentation. This decision does not remove the
  guard.

## Consequences

- Good, because the first release needs no new plan and no new server.
- Good, because nothing about a private product reaches a public log.
- Bad, because a compromise of the release job could use the key. The reviewer on the environment
  and the tag rule are the only barriers.
- Bad, because a client cannot check a signature against a public log. They rely on receiving
  `cosign.pub` through a second channel.
- Revisit when the product leaves the pilot, when a client's auditor asks for Level 2, or when the
  repository moves to a plan with private attestations. The key-service option is the planned
  route to Level 2.

## Confirmation

- `.github/workflows/release.yml` signs only in the `release` environment and only on version
  tags. `zizmor` and `actionlint` check the workflow in CI.
- [How to verify a release](../runbooks/verify-a-release.md) tells a client's IT team how to
  check a signature with `cosign.pub`.
- No release has been built yet, so no signature has been verified end to end.
