# Architecture overview

This page explains how the KotevIQ repository is put together and why. The specification is
`KotevIQ Requirements, System Analysis and Technology Stack.pdf`. Section 9 of it fixes the
layout this page describes. Decisions that go beyond the specification are recorded in
[`docs/adr/`](../adr/README.md).

## What the system is

KotevIQ is a local-first desktop product for bid teams. Each key holder runs the same app
on their own PC. A tender is shared through one Work Pack: a log of signed, encrypted events
plus encrypted section files, the key grants that let each PC read them, and the Authority's
signed device directory. The Work Pack host stores ciphertext only, so search, readiness
and AI all run on the PCs.

## Layers

Dependencies point inward. `scripts/check-boundaries.mjs` reads `cargo metadata` and fails the
build on a forbidden edge.

| Layer | Crates | May depend on |
|---|---|---|
| Domain | `kotev-domain` | `serde`, `uuid`, `jiff`, `thiserror` only |
| Application | `kotev-app` | the domain |
| Features | `kotev-sectionalizer`, `kotev-heritage`, `kotev-readiness`, `kotev-polish`, `kotev-deadline` | the domain and the application ports. Never each other. |
| Adapters | `kotev-store`, `kotev-sync`, `kotev-crypto`, `kotev-audit`, `kotev-notify`, `kotev-ai`, `kotev-worker-client`, `kotev-licensing` | the application, the domain and `kotev-crypto`. Never a feature crate. |
| Test support | `kotev-testkit` | the domain and the application |
| Composition roots | `apps/desktop/src-tauri`, `services/workpack-api`, `eval` | whatever they wire together |

Two more rules are checked by the same script:

- Only `kotev-ai`, `kotev-sync`, `kotev-notify`, the hosted API and the shell may link a
  network client or server. A crate that cannot open a socket cannot leak a file.
- Every crate inherits the workspace lints, which forbid `unsafe`. `kotev-store` is the one
  exception, because it loads the `sqlite-vec` extension.

## The core idea: state is a function of events

The state of a tender is a pure function of its set of events
(`kotev_domain::state::Fold::of`). Events are sorted by hybrid logical clock, then device,
then event ID. Duplicates are ignored. An event waits as pending until the events it names
as parents have arrived.

The fold reads each author from a roster: every PC the organisation has ever registered, with
its key. A PC that was revoked or replaced stays on the roster, so what it wrote while it was a
member still replays. A PC stops writing when a `KeyEpochRotated` event in the tender's own
stream names it as removed. Events from it that sort after that event are refused by every PC.

One function, `TenderState::apply`, holds every tender rule. A local command is checked by
applying it to a copy of the state. A synced event from another PC is applied or refused by
the same code. So five to seven PCs that write offline reach the same state from the same
events, whatever order the events arrive in, and a PC cannot accept locally what its peers
would refuse.

`apply` validates an event completely before it changes anything. A property test checks
that a refused event leaves the state untouched and that the tender invariants (C-04, C-06,
C-08, C-11, C-15, C-17) hold after any sequence of events.

## How a command runs

1. The interface calls a command through `apps/desktop/src/bindings/`. In the shell, Tauri
   checks that the window's capability grants the command, and the isolation hook checks that
   the arguments are only identifiers and page numbers. The shell parses them and runs the
   plain-Rust command on `kotev_desktop::App` on a blocking thread. A command that writes calls
   `WorkPackService::execute`.
2. The service loads the Work Pack's events and folds them. The domain allows or refuses the
   new event.
3. The service calls `WorkPackStore::commit` once. The store appends the event, adds an
   outbox row, rewrites the tender's read models and appends the audit entry in a single
   SQLite transaction.
4. The service publishes a notice on the in-process bus. Notices carry identifiers, never
   content.
5. The sync adapter drains the outbox. It encrypts and signs each event into an envelope and
   uploads it. Before an event that brings a key into use, it uploads the key grants. A retry
   is safe because every store skips an event ID it already holds.

## Keys, devices and trust

`WorkPackSync` in `kotev-sync` holds the operations that have to reach the other PCs in a fixed
order. [ADR-0013](../adr/ADR-0013-key-hierarchy-and-key-delivery.md) records the design.

- A PC pins the Authority's key once (`OrgDirectory::enrol`). It then takes each newer device
  directory from the Work Pack, under that key only.
- `open_work_pack` makes a tender's first content key. `rotate_key` makes the next one and
  writes the event that removes a PC. The keys travel in signed grants, to the active devices
  of the directory and to the recovery slot.
- A pull takes directories first, then grants, then events, then section files.
- `recover_keys` takes every key back with two shares of the recovery kit. `shred` destroys a
  tender's keys on this PC, and a pull does the same on every other PC.
- The content keys and the pinned Authority key live in the encrypted local store.

Read models are projections. `WorkPackService::rebuild` rewrites them from the stored events
alone, and a test checks the rebuilt models equal the live ones.

## The desktop composition root

`apps/desktop/src-tauri` (`kotev-desktop`) wires one PC together once, as
[ADR-0023](../adr/ADR-0023-desktop-composition-root-is-plain-rust-with-tauri-behind-a-feature.md)
records. Everything in it is plain Rust except one module behind the `shell` feature, so the whole
product builds and runs in tests on a machine that cannot build a web view.

- `App` owns the encrypted store, the device identity, the `OrgDirectory`, the Work Pack service,
  the sync adapter and the section files. The `OrgDirectory` is both the roster the service folds
  with and the directory the sync adapter trusts.
- The store key and the device identity come from the operating system's secret store: DPAPI on
  Windows, the login Keychain on macOS. Where there is none, the app does not start.
- The five commands the interface calls (`session`, `sync_status`, `authority_desk`,
  `my_section`, `open_source`) are plain functions that return view types. The views carry
  display strings and identifiers, never a path, and readiness arrives as basis points with its
  band and thresholds. A failed command returns a code and a fixed sentence.
- The replies are committed as JSON fixtures that a Rust test and a Vitest test both check.
- `KotevIQ.exe --deliver-due` is the headless reminder run (layer 3).
- `tests/end_to_end.rs` walks one tender across four PCs on real stores and the folder
  transport. ADR-0023 gives the command that runs it in a network namespace with no interface
  but loopback.

The shell module is the Tauri window around the same functions: command wrappers, the CSP, the
isolation pattern, one capability per window, the navigation lock, the two named sidecars and the
updater. It is built only by the Windows CI job.

## Synchronous core, asynchronous edge

Ports are synchronous traits. A command runs inside one SQLite transaction on one writer, so
an async core would add a runtime to every test and buy nothing. The shell moves slow calls
onto blocking threads. `tokio` appears in the application layer only as the broadcast channel
behind the bus.

## Rules that are enforced by types

| Rule | How the type system holds it |
|---|---|
| C-12, external alerts carry three fields | `NotificationRoute::send` takes an `ExternalPayload`, which has exactly those fields |
| C-13, Mode B conditions | `CloudGenerator::generate_json` needs a `SendPermit`, and only `OrgPolicy::permit_mode_b` makes one |
| C-19, no path or file name in a synced event | events carry `Sha256Hex` and IDs; `ObjectName` is built only from IDs and numbers |
| C-20, IDs are UUIDv7 and times are UTC milliseconds | `Uuid7` and `UtcMillis` validate on construction and on deserialisation |
| C-05, weight above zero and score 0, 0.5 or 1 | `Weight` wraps a non-zero integer and `Score` is a three-value enum |
| C-03, pages start at 1 | `PageNo` is `NonZeroU32` |
| Errors never carry content | `PortError` holds a kind and a `&'static str` |

## Conventions

- Test names carry the requirement or rule they prove, for example
  `fr_41_blocks_go_when_gate_unmet` and `c_11_a_team_key_publishes_only_into_its_own_section`.
- Library code never calls `unwrap`, `expect`, `panic!`, `println!` or `dbg!`. The workspace
  lints deny them. Tests may.
- Tender content, file names and paths never go to a log. Use `tracing` with identifiers.
- Timestamps end in `_at` and are UTC epoch milliseconds. Dates inside documents are plain
  dates.
- A threshold in a quality gate is lowered only through an ADR.

## Where to read next

- [`docs/adr/`](../adr/README.md) for each decision and its trade-offs.
- [`docs/architecture/data-model.md`](data-model.md) for the tables, the triggers and where the
  physical schema departs from the specification.
- [`docs/architecture/threat-model.md`](threat-model.md) for STRIDE and the OWASP LLM risks.
- [`docs/security/security-specification.md`](../security/security-specification.md) for the
  encryption standard and where keys are generated and stored.
