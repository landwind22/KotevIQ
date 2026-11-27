# KotevIQ

KotevIQ is a local-first desktop product for bid teams in EPC, oil and gas, and infrastructure.
It splits an Invitation to Tender (ITT) by department and searches each key holder's own PC for
proof. The most senior person then finishes the bid privately on an Authority Desk and releases
it only when they approve.

> Your files and search index never leave your PC. Only what you choose to publish goes to your
> organisation's Work Pack, encrypted so that KotevIQ cannot read it.

That sentence is the product's only privacy claim. The
[security specification](docs/security/security-specification.md) says exactly what leaves the
PC and who can read it.

## Status

KotevIQ is in its bootstrap phase. Nothing has been released, and it cannot yet be installed or
run end to end. The work lands in phases, one commit each.

| Phase | Scope | In the repository |
|---|---|---|
| 0 | Workspace, lints and the module-boundary gate | yes |
| 1 | Domain rules, the application layer and the Compliance Rail | yes |
| 2 | Adapters, feature crates and the Python parsing worker | yes |
| 3 | The interface, the desktop shell, the hosted Work Pack API and the evaluation harness | yes |
| 4 | End-to-end tests, CI workflows and supply-chain tooling | yes |

What works today, and what does not:

- **One program, tested end to end with no network.** `apps/desktop/src-tauri` composes the real
  crates into one application object per PC. A test walks a tender across four PCs: enrolment by
  fingerprint, sectionalising, publishing, readiness with the mandatory gate, approval, review,
  shredding, and a restart that loses nothing. `scripts/verify.sh` runs it inside a network
  namespace that has only loopback.
- **Key management with the real crates.** A tender's key reaches each PC as a signed grant. A
  replaced PC's successor reads the whole history while the old PC is cut off. Two shares of the
  recovery kit restore a tender after the Authority's PC is lost.
- **The Tauri layer is written and has never been compiled.** It sits behind the cargo feature
  `shell`, which is off, because Tauri cannot be built on the machines this was developed on
  ([ADR-0023](docs/adr/ADR-0023-desktop-composition-root-is-plain-rust-with-tauri-behind-a-feature.md)).
  The Windows and macOS secret stores type-check for their targets and have never run. No window
  has been opened, and no installer exists.
- **The interface runs against sample data.** `pnpm --dir apps/desktop dev` shows the Authority
  Desk and the section workspace on a fictional tender. The other screens are placeholders.
- **Six finished crates are not wired into the desktop program yet.** Local and cloud generation
  (`kotev-ai`), Heritage Search (`kotev-heritage`), Final Polish (`kotev-polish`), reminder
  delivery (`kotev-notify`), licensing (`kotev-licensing`) and the worker client
  (`kotev-worker-client`) pass their own tests as libraries. `apps/desktop/src-tauri` does not
  depend on them, so the end-to-end test does not exercise them.
- **The evaluation harness misses two of its four targets.** On three synthetic tenders the
  rule-based engine answers 58% of questions correctly (the target is 90%) and recalls 88% of
  mandatory requirements (the target is 95%). Every decoy is answered "not found" and no wrong
  "met" is confident. `eval/README.md` lists each miss. No real tender and no model has run.
- **The hosted Work Pack API** stores ciphertext only and passes its tests, including the real
  client against the real server. It is off in pilot builds.
- **Not built:** the file walker that indexes a PC, Windows scheduled toasts and tasks, the
  Docling, OCR and Presidio back ends of the worker, the app lock, the disk-encryption check,
  and the fuzz targets.
- **Not verified anywhere:** a Windows or macOS build, TLS paths, a real llama-server, a real
  phone or modem for SMS.
- **Decided:** the repository owner adopted the specification's recommendation for each of the
  nine founder decisions on 2026-11-26
  ([ADR-0022](docs/adr/ADR-0022-adopt-the-defaults-for-the-nine-founder-decisions.md)). Three of
  them are gated: the default model on the three-laptop benchmark, Mode B on counsel's opinion,
  and the pilot countries on the start of Phase 3.
- **Not decided:** the items listed in the
  [security specification](docs/security/security-specification.md#open-items).

`node scripts/requirements-report.mjs` lists which requirements have tests.

## Repository map

A path from a later phase is not in the repository until that phase lands.

| Path | What it holds |
|---|---|
| `crates/kotev-domain` | Business rules, state machines and domain events. No I/O. |
| `crates/kotev-app` | Use cases, ports (traits) and the in-process event bus |
| `crates/kotev-{sectionalizer,heritage,readiness,polish,deadline}` | Feature crates |
| `crates/kotev-{store,sync,crypto,audit,notify,ai,worker-client,licensing}` | Adapters |
| `crates/kotev-testkit` | Fakes for every port, fixtures and a scripted multi-PC world |
| `apps/desktop` | The React and TypeScript interface. The Tauri shell will live in `src-tauri`. |
| `worker` | The Python parsing worker, a uv project, reached over stdio |
| `services/workpack-api` | The Phase 3 hosted Work Pack API, which stores ciphertext only |
| `eval` | The evaluation harness for the plan's blind protocol on golden tenders |
| `scripts` | The local merge gate, the module-boundary check and the requirement report |
| `docs` | Architecture, decisions, security, runbooks and the model card ([map](docs/README.md)) |
| `governance` | The AI risk register and the AI bill of materials |
| `.github` | CI, nightly and release workflows |
| `.opengrep` | KotevIQ's own static-analysis rules and their test fixtures |

## Run the checks

You need the Rust toolchain that `rust-toolchain.toml` pins, Node 24 with pnpm 11, and uv.

```sh
scripts/verify.sh
```

The script runs the boundary check and its tests, rustfmt, clippy with warnings as errors, the
workspace tests, and, when present, the worker's and the interface's checks. It stops at the
first failure and prints `verify: all gates passed` at the end. The first run compiles SQLCipher
and OpenSSL from source, which takes a few minutes.

To see which requirements have tests, run `node scripts/requirements-report.mjs`. It writes
Markdown and JSON to `target/requirements-report/`.

## Contributing and security

- [CONTRIBUTING.md](CONTRIBUTING.md): commits, the merge gate, test names and dependencies.
- [SECURITY.md](SECURITY.md): how to report a vulnerability and verify a release.

The product is proprietary and confidential.
