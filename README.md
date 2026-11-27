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
| 3 | The interface, the desktop shell, the hosted Work Pack API and the evaluation harness | not yet |
| 4 | End-to-end tests, CI workflows and supply-chain tooling | not yet |

What Phase 2 gives:

- **Tested together with the real crates:** PCs that write offline reach the same state through a
  shared folder; a PC that holds only its identity and a signed device directory receives a
  tender's key by grant; a replaced PC's successor reads the whole history while the old PC is
  cut off; two shares of the recovery kit restore a tender after the Authority's PC is lost; a
  shredded tender cannot be decrypted. `cargo test --workspace` runs these.
- **Rule-based only:** sectionalising, local search and Final Polish run on rules and a scripted
  model in tests. No real model has run, and every model hash is unset, so no model loads
  ([ADR-0019](docs/adr/ADR-0019-keyword-search-until-a-permissive-embedding-model-is-pinned.md)).
- **Not built:** the desktop shell, the file walker that indexes a PC, Windows scheduled toasts
  and tasks, the OS-protected secret store
  ([ADR-0020](docs/adr/ADR-0020-protect-local-secrets-with-the-os-data-protection-apis.md)), the
  Docling, OCR and Presidio back ends of the worker, and the fuzz targets. No installer exists.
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
