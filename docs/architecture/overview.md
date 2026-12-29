# Architecture overview

This page explains how the KotevIQ repository is put together and why. The specification is
`KotevIQ Requirements, System Analysis and Technology Stack.pdf`. Section 9 of it fixes the
layout this page describes. Decisions that go beyond the specification are recorded in
[`docs/adr/`](../adr/README.md).

This page covers the layers, the event fold and the conventions. Four pages show the rest:
[system context](context.md) for the people, the neighbouring systems and who is trusted for
what, [setup](setup.md) for the processes and files, [flows](flows.md) for how an event, a key
and a tender move, and [sequences](sequences.md) for each operation in order.
[Traceability](traceability.md) maps each subject to its decisions, code and tests.

## What the system is

KotevIQ is a local-first desktop product for bid teams. Each key holder runs the same app
on their own PC. A tender is shared through one Work Pack: a log of signed, encrypted events
plus encrypted section files, the key grants that let each PC read them, and the Authority's
signed device directory. The Work Pack host holds no tender content in the clear, so search,
readiness and AI all run on the PCs. The directory is signed and not encrypted: it lists device
IDs, public keys and roles, and no names.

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

The state of a tender is a pure function of its set of events (`kotev_domain::fold::Fold::of`),
whatever order or batches they arrived in. A key holder with a modified client can sign any
content, so every rule reads data that the party it judges cannot steer
([ADR-0032](../adr/ADR-0032-fold-a-tender-along-the-sequencers-spine.md), with the rules ADR-0033
added after the review of the implementation):

1. **Names.** Every event is named by the hash of its content
   ([ADR-0030](../adr/ADR-0030-name-every-event-work-pack-and-version-by-its-hash.md)).
2. **The spine.** One Authority PC per tender, the sequencer, orders events. The creation event
   names it; `HandOver` passes the role on; a `TakeOver` attested by the recovery key replaces a
   lost one. Its own chain is the spine. Each spine event closes a batch and lists the batch's
   apply order. Authority acts count only on the spine.
3. **Removal.** A device removed by a spine rotation keeps exactly the events in that rotation's
   causal past. Its later events count for nothing and are not judged.
4. **Waiting.** An event waits while anything in its causal past is missing, and for nothing
   else.
5. **Tender rules.** Each event, in the spine's order, is applied or refused by
   `TenderState::apply`, exactly once. Its time is its own claim bounded by the spine events
   around it. A verdict in a batch is Final; in the tail it is Provisional.
6. **Shred.** `Fold::of` returns a `Shredded` proof when the set makes a shred final, and only the
   fold can make one. The store purges only with it.

The fold reads no roster. `envelope::open` checks each author's device, key and office against
the signed directory, and a directory entry never changes once listed. No check sits outside the
fold on clock values: an event is never held back for its time.

The fold keeps a causal-past bit set only for the events a rule reads (Authority-office events,
confirmations, creations and kept events), so memory grows with those events times the tender's
size. Measured in release on a 4-core desktop: an honest tender of 50,000 events folds in about
0.33 s with 51 MB. The service folds the whole Work Pack on every command and every receive. A
sync that brings nothing new reads no Work Pack in full
([ADR-0042](../adr/ADR-0042-a-sync-reads-what-it-needs-repairs-the-folder-and-judges-clocks-by-what-absence-cannot-explain.md)).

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
   checks that the window's capability grants the command, and the isolation hook checks the
   shape of each argument: an identifier, a page number, or for enrolment a directory file and
   a code. The shell parses them and runs the plain-Rust command on `kotev_desktop::App` on a
   blocking thread. A write command of the window calls the same `App` functions the tests call.
   Each goes through `WorkPackService`: `execute`, or `create`, `rotate`, `execute_attested` or
   `reanchor` for an event that needs a key or an attestation.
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
order. [ADR-0013](../adr/ADR-0013-key-hierarchy-and-key-delivery.md) records the design, and
ADR-0032 and ADR-0033 record the rules that hold it against a modified client.

- A PC pins the Authority's key once (`OrgDirectory::enrol`). It then takes each newer device
  directory from the Work Pack, under that key only.
- `directory::sign` takes the organisation's licence package and refuses a list with more
  active devices than the package has keys (C-01). A directory does not name its package, so
  `directory::verify` holds every directory to the largest package.
- Any key holder may create a tender. The Work Pack ID is the name the creation event has with an
  all-zero Work Pack field: a hash of the creating device and of the whole creation
  (`kotev_crypto::names`). So a second, different creation event names another Work Pack and
  cannot be written into one that exists (ADR-0030). The creation commits to the tender's first
  key, so the ID depends on that key too
  ([ADR-0048](../adr/ADR-0048-a-granted-key-is-kept-only-when-its-epochs-first-event-commits-to-it-a-team-pc-proposes-the-take-over-and-the-succession-report-is-capped.md)).
- `open_work_pack` makes a tender's first content key. `rotate_key` makes the next one and
  writes the event that removes a PC. Only the sequencer can rotate. A removed PC keeps exactly
  the events this PC held when it rotated, so pull before rotating. A rotation takes the first
  epoch above the tender's that no event this PC holds, no grant in the Work Pack and no key in
  this PC's store uses
  ([ADR-0044](../adr/ADR-0044-only-the-creators-pc-confirms-a-retention-shred-a-take-over-names-further-pcs-and-no-key-epoch-is-used-twice.md)).
  The keys travel in signed grants, to the active devices of the directory and to the recovery
  slot. A PC accepts the key of epoch 1 only from the creator's device or the Authority's
  device. It accepts a later key from the Authority's device, and from any active device when
  the grant is sealed to the Authority's own device. It keeps a granted key only when the
  event that starts the key's epoch commits to it: the creation for epoch 1, the counted
  rotation for a later epoch (ADR-0048).
- A PC keeps the key that it holds. A thief with the Authority's PC can write a second rotation
  for an epoch on a fork of the spine. While no take-over has cut that fork, a PC with no key of
  the epoch keeps none and reports the grant as `EPOCH_CONTESTED`. The take-over settles which
  rotation starts the epoch
  ([ADR-0053](../adr/ADR-0053-a-take-over-settles-a-contested-key-epoch-any-pc-grants-a-later-key-to-the-authoritys-pc-and-every-holder-puts-the-creation-back.md)).
- A pull takes directories first, then grants, then events. When the events delete the tender, it stops there, and the
  PC takes its own sealed keys out of the Work Pack (ADR-0086). Else it reads the section files. It then puts
  back each object this PC holds that the Work Pack lost, and it sets aside bytes that no listed
  device signed (ADR-0042). It grants again each key slot that the listing lacks and that this
  PC may fill. Each PC that holds the creation and the first key puts the creation back when the
  listed copy does not open with that key (ADR-0053).
  [Flows](flows.md#one-round-of-sync) shows each phase.
- A lost Authority PC is replaced by a take-over that the recovery key attests. A team PC that
  synced before the loss proposes which event of the lost PC to keep, from its own clock, and
  everything the lost PC wrote after that event counts for nothing
  ([ADR-0041](../adr/ADR-0041-a-take-over-cuts-back-to-the-kept-event-and-a-sequencer-can-re-anchor.md),
  [ADR-0049](../adr/ADR-0049-the-take-over-proposal-comes-from-a-team-pc-as-a-code-read-aloud-and-the-window-keeps-what-its-last-pass-found.md)).
  The take-over is sealed under the key of the state that it leaves. The new PC keeps that key
  only when the rotation that the take-over leaves in force commits to it, and with no such key
  it writes nothing (ADR-0053).
  [Sequences](sequences.md#replace-a-lost-authority-pc) shows the ceremony.
- `recover_keys` takes back, with two shares of the recovery kit, each key that its epoch's
  first event commits to. `shred` removes a
  shredded tender from this PC once none of its events waits in the outbox. In one store
  transaction it deletes the tender's events, outbox rows, read models, content keys and
  section files, and leaves a tombstone of the Work Pack ID, the tender ID and the shred time.
  A pull does the same on every other PC once it has applied the shred. A tombstoned Work Pack
  takes no event, key or file again.
- The content keys, the pinned Authority key and the section files live in the encrypted local
  store.

Read models are projections. `WorkPackService::rebuild` rewrites them from the stored events
alone, and a test checks the rebuilt models equal the live ones.

## The desktop composition root

`apps/desktop/src-tauri` (`kotev-desktop`) wires one PC together once, as
[ADR-0023](../adr/ADR-0023-desktop-composition-root-is-plain-rust-with-tauri-behind-a-feature.md)
records. Everything in it is plain Rust except one module behind the `shell` feature, so the whole
product builds and runs in tests on a machine that cannot build a web view.

- `App` owns the encrypted store, the device identity, the `OrgDirectory`, the Work Pack service
  and the sync adapter. The `OrgDirectory` is the directory `envelope::open` checks each author
  against; the fold itself reads no roster. The store is also the sync adapter's `SectionFiles`: each
  section version, sealed and decrypted, is a row of its `section_file` table, under the store
  key. No section draft is kept in a plain file.
- The store key and the device identity come from the operating system's secret store: DPAPI on
  Windows, the login Keychain on macOS, and the freedesktop Secret Service on Linux in a build
  with the `shell` feature
  ([ADR-0036](../adr/ADR-0036-run-the-desktop-app-on-linux-with-the-secret-service.md)). Where
  there is none, the app does not start. One process at a time holds the data folder
  ([ADR-0045](../adr/ADR-0045-one-process-per-data-folder-and-a-sync-folds-only-work-packs-it-does-not-remember.md)).
- The interface calls the commands listed in `apps/desktop/src-tauri/build.rs`. Enrolment still
  uses `this_pc` and `pin_authority`
  ([ADR-0039](../adr/ADR-0039-enrol-a-new-pc-from-the-app.md)). All are plain functions that
  return view types. The views carry display strings and identifiers, never a path, and
  readiness arrives as basis points with its band, the release rule of the bid, and whether the
  bid is ready and how good it is
  ([How readiness is counted](../reference/readiness-model.md)). A failed command returns a code and a fixed sentence. `scripts/check-capabilities.mjs` checks that the permission sets,
  the shell handler and the isolation hook name the same commands.
- The replies are committed as JSON fixtures that a Rust test and a Vitest test both check.
- `KotevIQ.exe --deliver-due` is the headless reminder run (layer 3), for while the window is
  closed. While it is open, the window runs the same pass, a sync and the due check, when it
  opens and every minute after, on a thread of its own (ADR-0047). `sync_status` returns what
  the last pass found (ADR-0049).
- `tests/end_to_end.rs` walks one tender across four PCs on real stores and the folder
  transport. ADR-0023 gives the command that runs it in a network namespace with no interface
  but loopback.

The shell module is the Tauri window around the same functions: command wrappers, the CSP, the
isolation pattern, one capability per window, the navigation lock, the two named sidecars and the
updater. The `linux-shell` CI job builds and tests it on every pull request
([ADR-0040](../adr/ADR-0040-package-the-desktop-app-for-linux-and-build-its-shell-in-ci.md)).

## Synchronous core, asynchronous edge

Ports are synchronous traits. A command runs inside one SQLite transaction on one writer, so
an async core would add a runtime to every test and buy nothing. The shell moves slow calls
onto blocking threads. `tokio` appears in the application layer only as the broadcast channel
behind the bus.

## Rules that are enforced by types

| Rule | How the type system holds it |
|---|---|
| C-12, external alerts carry three fields | `NotificationRoute::send` takes an `ExternalPayload`, which has exactly those fields |
| C-13, Mode B conditions | `CloudClient::send` takes a `SendPermit` by value, so a permit is used once. Only `OrgPolicy::permit_mode_b` makes one. It is bound to the hash of the excerpt the user confirmed and to the verified provider record, and it lives 60 seconds. A `CloudRequest` takes only compile-time text beside the excerpt. The send writes its log row through `ExternalSendLog` before the request leaves |
| C-19, no path or file name in a synced event | events carry `Sha256Hex` and IDs; `ObjectName` is built only from IDs and numbers |
| C-20, IDs are UUIDv7 and times are UTC milliseconds | `Uuid7` and `UtcMillis` validate on construction and on deserialisation |
| C-05, weight above zero and score 0, 0.25, 0.5 or 1 | `Weight` wraps a non-zero integer and `Score` is an enum of four values |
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
- The workspace builds `jiff` with its default features off and `tzdb-bundle-always` on. A zone
  name parses, and a date is computed, from the zone database bundled with the app, so every PC
  judges an event alike. Only the desktop crate enables `tz-system`, to ask the operating
  system which zone the key holder is in.
- A threshold in a quality gate is lowered only through an ADR.

## Where to read next

- [System context](context.md), [setup](setup.md), [flows](flows.md) and
  [sequences](sequences.md) for the views this page does not cover, and
  [traceability](traceability.md) to find a subject's decisions, code and tests.
- [`docs/adr/`](../adr/README.md) for each decision and its trade-offs.
- [`docs/architecture/data-model.md`](data-model.md) for the tables, the triggers and where the
  physical schema departs from the specification.
- [`docs/architecture/threat-model.md`](threat-model.md) for STRIDE and the OWASP LLM risks.
- [`docs/security/security-specification.md`](../security/security-specification.md) for the
  encryption standard and where keys are generated and stored.
