# Contributing to KotevIQ

This page lists the rules every change follows and the checks that enforce them. The
architecture is in [`docs/architecture/overview.md`](docs/architecture/overview.md), and the
reasons behind it are in [`docs/adr/`](docs/adr/README.md).

## Set up once

1. Install the Rust toolchain that `rust-toolchain.toml` pins. In the repository, run
   `rustup toolchain install`.
2. Install Node 24, pnpm 11 and uv for the interface and the worker.
   On Windows, also install Strawberry Perl and NASM. The store builds SQLCipher with a vendored
   OpenSSL, and OpenSSL's build needs a full Perl. In Git Bash, `perl` is Git's own and fails,
   so set `OPENSSL_SRC_PERL` to Strawberry's `perl.exe`.
3. Install lefthook 2, gitleaks 8 and typos, then run `lefthook install`. The pre-commit hook runs
   rustfmt, clippy, Biome, ruff, gitleaks and typos on what you stage. The commit-msg hook
   checks the Conventional Commits format.

## Run the gate locally

Run `scripts/verify.sh`. It runs what CI's `verify` job runs: the boundary script, the
documentation pointer check and their tests, rustfmt, clippy with warnings as errors, the workspace tests, the worker's ruff, mypy and pytest,
and the interface checks. CI adds the desktop shell's clippy and tests on Linux, coverage,
cargo-deny, OSV-Scanner, gitleaks, typos, zizmor, actionlint, Opengrep, jscpd and the
requirement-to-test report ([`.github/workflows/ci.yml`](.github/workflows/ci.yml)).

In `apps/desktop`, `pnpm run build` builds the interface the app ships, which talks to the Rust
core and carries no sample data. `pnpm dev` and `pnpm run build:sample` use the sample data, for
a browser.

## Commits and history

- Write commit messages in Conventional Commits form:
  `type(scope): subject`, for example `fix(store): keep the outbox row on retry`. The types are
  `feat`, `fix`, `docs`, `style`, `refactor`, `perf`, `test`, `build`, `ci`, `chore` and `revert`.
  A breaking change adds `!` after the type.
- Sign every commit. Branch protection on `main` rejects unsigned commits.
- Keep history linear. Rebase on `main`. Do not push merge commits.
- release-please is meant to write `CHANGELOG.md` from the commit messages. Its workflow is not
  added yet.

## The merge gate

A pull request merges into `main` only when all of these pass:

- formatting, and clippy with warnings as errors;
- strict TypeScript and lint;
- tests, and coverage of at least 90% of lines and regions in `kotev-domain` and
  `kotev-readiness`;
- the module-boundary script (and, once the shell exists, the bindings drift check);
- cargo-deny (and, once the harness in `eval/` runs, the evaluation smoke set);
- two approvals on any path in [`CODEOWNERS`](CODEOWNERS).

The specification asks for 90% branch coverage. Branch coverage needs a nightly compiler, so CI
gates line and region coverage on the pinned stable toolchain instead. On 2026-11-26 those were
95.15% of lines and 95.14% of regions.

## Thresholds only tighten

A threshold in a gate (coverage, duplication, a lint level, a licence, a severity) can be raised
in any pull request. Lowering one needs an ADR in the same pull request that says why.
Suppressing a finding (`#[allow]`, an `ignore` in `deny.toml`, an inline `zizmor: ignore`) needs a
comment on the same line that says why.

## Name tests after the rule they prove

A test name starts with the requirement or rule ID it proves, in lower case with an underscore:
`fr_41_blocks_go_when_gate_unmet`, `c_14_editing_any_field_breaks_the_chain_at_that_record`,
`uc_10_a_rejected_review_reopens_the_tender_for_a_new_round`. Python tests add the `test_` prefix
that pytest needs. Interface tests start their name string the same way.

`node scripts/requirements-report.mjs` lists every ID from
[`docs/reference/requirement-ids.txt`](docs/reference/requirement-ids.txt) with the tests that
name it, and the IDs with no test yet. CI keeps the report as an artifact. The script fails if a
test names an ID the specification does not have.

Every rule needs a test that fails when the rule is removed. Assert the specific error, not only
that an error happened. Tests touch only temporary directories and 127.0.0.1, and they inject the
clock, the IDs and the randomness.

## Dependencies

- Each new dependency must earn its place. Prefer the standard library and what the workspace
  already has.
- Add a short note to an ADR for each new dependency, or write a new ADR for a large one.
- Licences must pass the allow-list in [`deny.toml`](deny.toml): MIT, Apache-2.0, BSD-2-Clause,
  BSD-3-Clause, ISC, Zlib, MPL-2.0, Unicode-3.0 and 0BSD. Widening it needs an ADR.
- Model and dataset licences are tracked separately, in
  [`governance/ai_risk_manifest.yaml`](governance/ai_risk_manifest.yaml).
- Only `kotev-ai`, `kotev-sync`, `kotev-notify`, the hosted API and the desktop shell may link a
  network client ([ADR-0003](docs/adr/ADR-0003-enforce-layers-with-a-tested-script.md)).
- Renovate proposes updates once a month. Review them like any other change.

## No hosted code analysis

Source code never goes to an outside scanning service. Every check runs on the team's own
runners, and reports stay as CI artifacts. Do not add a workflow step that uploads code or
results to a third-party service.

## Keep the documentation in the same pull request

Update every document your change makes wrong, in the same pull request:

- a decision, a model route, a protocol or a security control: a new ADR in `docs/adr/`;
- a model, a provider, a quota or a guardrail: [`docs/MODEL_CARD.md`](docs/MODEL_CARD.md) and
  [`governance/ai_risk_manifest.yaml`](governance/ai_risk_manifest.yaml)
  ([how to keep it current](governance/README.md));
- a threat or a control: [`docs/architecture/threat-model.md`](docs/architecture/threat-model.md);
- a process, a file a PC keeps, an object in the Work Pack or a build variant:
  [`docs/architecture/setup.md`](docs/architecture/setup.md);
- the order of an operation, or what a sync does:
  [`docs/architecture/sequences.md`](docs/architecture/sequences.md) and
  [`docs/architecture/flows.md`](docs/architecture/flows.md), diagram included;
- what leaves the PC, a key, or a processor:
  [`docs/security/security-specification.md`](docs/security/security-specification.md).

`scripts/check-doc-pointers.mjs` fails the gate when a page links to a missing file, names a path
that does not exist, or names a test that no source file holds
([ADR-0052](docs/adr/ADR-0052-describe-the-architecture-in-five-pages-with-diagrams-and-check-every-pointer-in-the-gate.md)).
It cannot tell whether a sentence is true.

## Security-sensitive changes

Changes to crypto, sync, Tauri capabilities, licensing, the updater, the gates and the governance
files need both technical founders' approval ([`CODEOWNERS`](CODEOWNERS)). Report a vulnerability
privately, as [`SECURITY.md`](SECURITY.md) describes.
