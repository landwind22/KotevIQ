---
status: accepted
date: 2026-11-26
decision-makers: repository owner
---

# Sign release provenance with cosign v3, ship CycloneDX 1.7 SBOMs, and pin every action

## Context and Problem Statement

Client IT teams approve a KotevIQ release before it reaches their laptops. They need to check
who built it, from which commit, and what is inside. The specification asks for SLSA build
provenance, CycloneDX bills of materials, VEX statements for accepted vulnerabilities, GitHub
Actions pinned by commit SHA, and monthly dependency updates (section 9, "Auditability and
supply chain").

The repository is private. GitHub artifact attestations, which would give SLSA Build Level 2 with
no key to manage, still work in private repositories only on GitHub Enterprise Cloud, as of
2026-11-26. The specification's fallback is cosign with a key held in CI, and its command line
uses `--tlog-upload=false` to keep signatures off the public Rekor log. cosign is now at v3
(3.1.6). `--tlog-upload` was deprecated in v3.0.3 and is absent from the v3.1.6 `attest-blob`
documentation. One third-party source says to pass a signing configuration that names no
transparency log instead. That is not confirmed against cosign's own documentation. How do we
sign releases, and what do we claim about them?

## Considered Options

- cosign v3 with a key held outside the repository, signing in a separate job in a protected
  `release` environment that needs a reviewer and runs only on version tags.
- GitHub artifact attestations, which need GitHub Enterprise Cloud for a private repository.
- No provenance until the company can pay for Enterprise Cloud.

## Decision Outcome

Chosen option: cosign v3 with a key, in a protected environment, because it works on any GitHub
plan and the signing step is isolated from pull requests.

- `.github/workflows/release.yml` runs only on tags `v*.*.*`. Its build calls a reusable
  workflow, `release-build.yml`, which builds the installers on Windows and the CycloneDX 1.7
  SBOMs. The signing job runs in the `release` environment, which must require a reviewer and
  allow only version tags. Pull-request workflows have no access to it.
- SBOMs: `cargo cyclonedx --spec-version 1.7` for the Cargo tree, `cyclonedx-py --sv 1.7` over
  `uv export` for the worker, and `pnpm sbom --sbom-spec-version 1.7` for the interface. Each
  release ships all three.
- An accepted vulnerability needs a VEX statement in `docs/security/vex/` and an `ignore` entry
  in `deny.toml` that cites it.
- Every action is pinned by full commit SHA with its version in a comment. Every workflow and
  job declares least-privilege `permissions:`. No workflow uses `pull_request_target`, and no
  pull-request job sees a secret.
- Renovate proposes updates once a month, grouped, with lock-file maintenance. A dependency
  update merges only after the merge gate passes, which will include the evaluation smoke set
  once the harness in `eval/` runs.
- No source code goes to a hosted analysis service. Reports stay as CI artifacts.

What we claim: **SLSA Build Level 1.** The specification counts key-based cosign signing as L1,
because the build steps can reach the key. Level 2 needs a key only the build platform can use.
The paths to L2 are GitHub Enterprise Cloud attestations, or a key in a key service (OpenBao or a
cloud KMS) that only the release environment can call.

The cosign invocation in `release.yml` is not yet confirmed against cosign's v3 documentation.
The signing step fails on purpose until a person confirms it and removes the guard. In
particular, it must be settled whether the signature goes to the public Rekor log. Rekor would
publish the installer's SHA-256, the signature and the public key, not the installer.

## Consequences

- Good, because a client can verify an installer offline with `cosign.pub`
  ([how to verify a release](../runbooks/verify-a-release.md)).
- Good, because the SBOMs answer the security questionnaire without sending source code anywhere.
- Bad, because L1 is the honest level, below the specification's target of L2 for the pilot.
- Bad, because the cosign key is a long-lived secret. If it leaks, every past signature is
  suspect. Keeping it in OpenBao with signing only in the protected environment limits who can
  use it.
- Bad, because no release has been built yet. The workflow depends on the desktop shell, the
  worker's PyInstaller build and the Authenticode certificate, none of which exists today.

## Confirmation

- zizmor and actionlint check every workflow on every pull request, including unpinned actions,
  excessive permissions and template injection.
- `cargo deny --locked check` and OSV-Scanner over `Cargo.lock`, `worker/uv.lock` and
  `pnpm-lock.yaml` run on every pull request.
- The `release` environment's reviewer rule and tag rule are repository settings. A founder
  checks them in **Settings > Environments** before the first release. No file can enforce them.
