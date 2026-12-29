---
status: accepted; the nightly without a schedule is replaced by ADR-0088
date: 2026-11-27
decision-makers: repository owner, delegated to the engineering lead
---

# Run CI on GitHub-hosted runners for now, with the nightly mutation run started by hand

## Context and Problem Statement

The specification runs CI on self-hosted Linux and Windows runners, so builds cost nothing per
minute and source never leaves the team's machines. No self-hosted runner exists yet. The
workflows in `.github/workflows/` need somewhere to run, and the repository is private, so
GitHub-hosted minutes are limited and Windows minutes count double. Where does CI run today, and
what runs on a schedule?

## Considered Options

- GitHub-hosted runners for the merge gate now. The nightly mutation run is started by hand.
- No CI until self-hosted runners exist.
- GitHub-hosted runners for everything, including a nightly schedule.

## Decision Outcome

Chosen option: GitHub-hosted runners for the merge gate, and a manual nightly, because the gate
is what keeps a defect out of `main`, and a mutation run every night would spend the month's
minutes on a codebase that is not changing every day.

- `ci.yml` runs on every push to `main` and every pull request, on `ubuntu-24.04` and
  `windows-2025`. The Windows job is the first place the Windows secret store and the SQLCipher
  build are compiled.
- On Linux the job switches off the restriction on unprivileged user namespaces and sets
  `KOTEV_REQUIRE_NETNS=1`, so the no-network end-to-end run cannot be skipped there.
- `cargo deny` runs twice: for the desktop targets with every feature, and for the Linux host
  with default features. The desktop shell never ships on Linux, so Tauri's Linux-only GTK
  crates are left out of the audit.
- OSV-Scanner reads the whole lockfile whatever the target. It reports four crates that are
  locked but not shipped: `paste` (a build-time macro), `chrono` (never compiled), and `glib`
  and `proc-macro-error` (the Linux GTK tree). Each has a VEX statement in
  `docs/security/vex/` and an entry in `osv-scanner.toml`. Three of the four are
  "unmaintained" notices with no vulnerability.
- `nightly.yml` has no schedule. Someone starts it from the Actions page.
- `release.yml` runs only on version tags, as [ADR-0010](ADR-0010-supply-chain-and-release-signing.md)
  and [ADR-0017](ADR-0017-accept-slsa-build-level-1-for-the-pilot.md) say.

## Consequences

- Good, because every push is checked on Linux and Windows without a server to maintain.
- Bad, because source code is checked out on GitHub's runners. The specification's rule that
  source never goes to an outside service is about hosted analysis products, and no such
  product is used, but the code does leave the team's machines for the length of a build.
- Bad, because surviving mutants are no longer reviewed every morning. They are reviewed when
  someone runs the workflow.
- Bad, because the Tauri layer still has no build anywhere. The Windows job builds the workspace
  with default features, and the shell is behind a feature that is off.
- Revisit when a self-hosted Linux and Windows runner exist: move the jobs there, restore the
  nightly schedule, and add a Windows job that builds with `--features shell`.

## Confirmation

- `actionlint` and `zizmor` check the workflows in the `static-analysis` job.
- Run on a Linux PC on 2026-11-27 with the versions the workflow pins: `typos`, `actionlint`,
  `zizmor` (offline), the Opengrep rule tests and scan, `gitleaks` over the history, both
  `cargo deny` runs, `cargo machete`, OSV-Scanner and `jscpd` all passed.
- The first run of `ci.yml` on GitHub is the check that these workflows work at all. Until it
  has passed, every job in them is unverified.
