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
| 4 | End-to-end tests, CI workflows and supply-chain tooling | yes. The merge gate runs on GitHub. The release workflows have never run |

What works today, and what does not:

- **One program, tested end to end with no network.** `apps/desktop/src-tauri` composes the real
  crates into one application object per PC. A test walks a tender across four PCs: enrolment by
  fingerprint, sectionalising, publishing, readiness with the mandatory gate, approval, review,
  shredding, and a restart that loses nothing. `scripts/verify.sh` runs it inside a network
  namespace that has only loopback.
- **Key management with the real crates.** A tender's key reaches each PC as a signed grant. A
  replaced PC's successor reads the whole history while the old PC is cut off. Two shares of the
  recovery kit restore a tender after the Authority's PC is lost.
- **The Tauri layer has run on Linux only.** It sits behind the cargo feature `shell`, which is
  off by default
  ([ADR-0023](docs/adr/ADR-0023-desktop-composition-root-is-plain-rust-with-tauri-behind-a-feature.md)).
  On a Linux workstation the window opens, the keys go to the login keyring, and a new PC opens
  on the enrolment screen, where it shows its public keys and pins the Authority's key from the
  signed directory and the code read aloud
  ([ADR-0036](docs/adr/ADR-0036-run-the-desktop-app-on-linux-with-the-secret-service.md),
  [ADR-0039](docs/adr/ADR-0039-enrol-a-new-pc-from-the-app.md),
  [how to run it](docs/runbooks/run-the-desktop-app-on-linux.md)). The Windows and macOS secret
  stores type-check for their targets and have never run. No installer is released. On Linux a
  developer can build a `.deb` and an AppImage of a debug build for their own machine, and CI's
  `linux-shell` job builds, lints and tests the shell, Secret Service included, on every pull
  request ([ADR-0040](docs/adr/ADR-0040-package-the-desktop-app-for-linux-and-build-its-shell-in-ci.md)).
- **The interface runs against both the real Tauri core and a full simulation mode.** All seven
  screens — Authority Desk, Section Workspace, Readiness Detail, Final Polish, Alerts & Delivery,
  Operations & Governance, and Pilot Metrics — plus first-run Enrolment run in English and French
  with WCAG 2.2 AA zero-axe-violation compliance (`pnpm --dir apps/desktop dev` runs sample mode;
  `vite build --mode shell` strips sample data completely). Its users and principles are in
  `apps/desktop/PRODUCT.md` and its visual system in `apps/desktop/DESIGN.md`
  ([ADR-0037](docs/adr/ADR-0037-record-the-interface-design-and-show-dates-as-the-core-counts-them.md),
  [ADR-0038](docs/adr/ADR-0038-show-the-cores-verdict-in-the-workspace-and-close-the-design-review.md),
  [ADR-0058](docs/adr/ADR-0058-milestones-1-to-4-pilot-wiring-security-eval-and-sia-ga-hardening.md)).
- **All 16 workspace crates are wired into `apps/desktop/src-tauri`.** Local and cloud generation
  (`kotev-ai`), Heritage Search (`kotev-heritage`), Final Polish (`kotev-polish`), reminder
  delivery & `.ics` export (`kotev-notify`), offline licensing (`kotev-licensing`), and the
  schema-validated worker client (`kotev-worker-client`, covering `.zip` packs, tracked-changes
  `.docx` output, and PII redaction) are composed directly into `App` and exercised in
  `apps/desktop/src-tauri/tests/pilot_vertical_slice.rs`. Hosted sync supports local filesystem,
  in-memory Sia simulation (`KOTEV_STORE=sia-sim`), and production Sia `S3d` / `renterd` gateway
  storage (`KOTEV_STORE=sia` / `sia-s3d`, [ADR-0056](docs/adr/ADR-0056-decentralized-work-pack-blob-storage-via-sia-sdk-behind-workpack-api.md),
  [ADR-0058](docs/adr/ADR-0058-milestones-1-to-4-pilot-wiring-security-eval-and-sia-ga-hardening.md)).
- **Evaluation harness progress (`eval/README.md`).** On the three synthetic tenders (keyword
  fallback, no model), overall mandatory recall reaches **97.2%** (`105/108`: `t01` `100%`, `t02`
  `91.2%`, `t03` `100%`) and answer accuracy reaches **63.0%** (`51/81`), with `23/23` decoys
  answered `"not found"` and `0` confident wrong `"met"` answers. Live local CPU runs with
  `Qwen3-8B-Q4_K_M.gguf` and `bge-m3-q8_0.gguf` are documented in `eval/README.md` and
  `docs/MODEL_CARD.md`; ten+ real non-synthetic pilot tenders remain required for held-out
  validation.
- **The event fold has been rebuilt; one part is still missing before a pilot.** The fold that
  failed three independent reviews is replaced by one designed from four candidates and attacked
  three times in an executable model before it was built
  ([ADR-0032](docs/adr/ADR-0032-fold-a-tender-along-the-sequencers-spine.md)). One Authority PC
  per tender orders the events, a removal keeps exactly what its rotation had seen, and a shred
  purges only on a proof the fold makes, so arrival order no longer matters. Every name is the
  hash of what it names ([ADR-0030](docs/adr/ADR-0030-name-every-event-work-pack-and-version-by-its-hash.md)).
  The review's tests for the stalled tender, the frozen team, the order-dependent purge and the
  hijacked creation all fail on the old fold and pass on this one. An independent review of the
  new fold then proved eleven more findings, among them that one insider could keep everyone
  else's work from ever becoming final and that one long offline session slowed every fold for
  good; all but two low ones are fixed, and those two are recorded
  ([ADR-0033](docs/adr/ADR-0033-rules-decided-while-fixing-the-review-of-the-new-fold.md)).
  The parts the fold needs around it are built too
  ([ADR-0034](docs/adr/ADR-0034-attest-take-overs-and-early-deletions-with-the-recovery-key.md)):
  a lost Authority PC is replaced, and a tender deleted early, with two shares of the recovery
  kit; deleted objects come back; a restored PC does not fork; a shred is confirmed only by a
  second PC's own clock. The independent review of that unit proved that a stolen Authority PC
  could still keep its acts by handing the role to a puppet, by rotating the successor out first,
  or by leaving a restored PC unable to write. A take-over now cuts back to the event it keeps,
  and a restored PC re-anchors with two shares
  ([ADR-0035](docs/adr/ADR-0035-a-confirming-pc-counts-retention-from-its-own-policy.md),
  [ADR-0041](docs/adr/ADR-0041-a-take-over-cuts-back-to-the-kept-event-and-a-sequencer-can-re-anchor.md)).
  The desktop app runs these ceremonies through its own functions: it takes over from the
  sequencer it sees, re-anchors a restored sequencer, pulls each tender before its first write
  after a start, so a Windows PC restored with its own-history record no longer forks, and wipes
  the stack a recovery ceremony ran on
  ([ADR-0043](docs/adr/ADR-0043-the-app-takes-over-from-the-sequencer-it-sees-and-pulls-before-its-first-write.md)).
  The review's cost, clock and folder findings are fixed too: a sync that brings nothing new
  reads no Work Pack in full, the clock alert discounts a PC's own absence and flags the
  Authority's clock on every PC, and one deleted or overwritten file in the folder is put back
  or granted again ([ADR-0042](docs/adr/ADR-0042-a-sync-reads-what-it-needs-repairs-the-folder-and-judges-clocks-by-what-absence-cannot-explain.md)).
  The desktop app opens its data folder in one process at a time, so the window and the headless
  reminder run can no longer undo each other's own-history record, and a sync that brings nothing
  new no longer folds the tenders this PC already holds
  ([ADR-0045](docs/adr/ADR-0045-one-process-per-data-folder-and-a-sync-folds-only-work-packs-it-does-not-remember.md)).
  An independent review of the new take-over rules proved further attacks by a thief who keeps the
  stolen PC's keys and lists PCs of its own. They are fixed: only the PC that created a tender
  confirms its deletion after retention, a take-over names the PCs it removes, a rotation never
  reuses a key epoch, and hand-over storms no longer slow every fold
  ([ADR-0044](docs/adr/ADR-0044-only-the-creators-pc-confirms-a-retention-shred-a-take-over-names-further-pcs-and-no-key-epoch-is-used-twice.md)).
  The desktop app applies those rules itself: a take-over through the app names the PCs it
  removes, the app rotates a tender's key, the open window syncs and sends due reminders every
  minute, a start that fails says why in a message box, and folders that hold no tender no
  longer slow every sync
  ([ADR-0047](docs/adr/ADR-0047-the-app-names-what-a-take-over-removes-the-window-sends-due-reminders-and-a-failed-start-says-why.md)).
  A further independent review proved that a thief holding the stolen Authority PC could still
  leave the team on a key it knew, have its back-dated acts kept by the take-over, and slow
  every fold with one fork. They are fixed in the crates: a PC keeps a granted key only when the
  event that started its epoch commits to it, a team PC that synced before the loss proposes the
  take-over from its own clock, and the succession report is capped in an order no writer
  chooses
  ([ADR-0048](docs/adr/ADR-0048-a-granted-key-is-kept-only-when-its-epochs-first-event-commits-to-it-a-team-pc-proposes-the-take-over-and-the-succession-report-is-capped.md)).
  A file planted in the shared folder that no PC can read no longer keeps a PC added later from
  taking a tender's first key
  ([ADR-0051](docs/adr/ADR-0051-a-pc-finds-the-creation-by-the-name-a-first-key-grant-gives-and-a-file-it-cannot-read-does-not-hold-a-first-key-back.md)).
  A second rotation that the thief forks in no longer gives the new Authority PC the thief's key:
  the take-over settles the contested epoch, any team PC grants a later key to the Authority's
  PC, every PC that holds the creation puts it back, and a deleted grant comes back after a
  skipped epoch
  ([ADR-0053](docs/adr/ADR-0053-a-take-over-settles-a-contested-key-epoch-any-pc-grants-a-later-key-to-the-authoritys-pc-and-every-holder-puts-the-creation-back.md)).
  A folder, a link or a file of the wrong kind planted in the shared folder no longer stops a
  push or a sync: the PC that writes there moves it aside and writes the object, and one Work
  Pack that fails no longer stops the others
  ([ADR-0054](docs/adr/ADR-0054-an-entry-of-the-wrong-kind-in-the-work-pack-folder-is-set-aside-and-one-work-pack-that-fails-stops-no-other.md)).
  The desktop app takes the proposal from a team PC, whose key holder reads the event to keep
  aloud to the new Authority PC as a code with a checksum; each refusal of the take-over says
  what to do next; and the open window keeps what its last sync found for the interface to read
  ([ADR-0049](docs/adr/ADR-0049-the-take-over-proposal-comes-from-a-team-pc-as-a-code-read-aloud-and-the-window-keeps-what-its-last-pass-found.md)).
  Known limits: a tender whose creating PC is gone is deleted after retention only with two
  shares; the recovery kit cannot be changed, so an exposed share cannot be revoked; until every
  team PC re-pins, a re-pinned PC and one not yet re-pinned exchange the directory file on each
  sync; and a clock hours ahead on a quiet tender can go unnoticed.
- **The reminder engine was fixed after an independent review broke it.** A deadline moved to
  later the same day got no reminder at all. Planning and sending are now one step, and a
  reminder knows which deadline it belongs to
  ([ADR-0028](docs/adr/ADR-0028-one-reminder-tick-and-a-mode-b-send-bound-to-its-provider.md)).
  Nobody independent has reviewed the fix. A PC that is off across the deadline still sends
  nothing. The store now keeps each reminder row, claims each send so two runs never both send
  it, and logs every attempt
  ([ADR-0029](docs/adr/ADR-0029-store-reminder-rows-and-claim-each-send.md)). No route
  settings or addresses are stored yet, so no reminder reaches a phone or a mailbox: each due
  one is escalated to the Authority Desk instead.
- **Rules with known limits.** Read the Consequences of
  [ADR-0024](docs/adr/ADR-0024-harden-the-event-fold-against-a-modified-client.md) and
  [ADR-0025](docs/adr/ADR-0025-rules-decided-while-fixing-the-second-review.md) before trusting
  them. A lost Authority PC keeps its powers until its successor rotates the key. A missed
  reminder is not marked "late" in what the recipient sees. A failed attempt from the
  Authority's PC stops the standby PC from sending. Evidence with no expiry date counts as
  valid for as long as it is attached. The Final Polish check cannot read meaning.
- **57 of the specification's 138 requirement IDs have no test.** That includes 18 of the 20
  alert types (N-01 to N-20), six of the eleven event handlers, the Mode B settings screens
  (FR-72 to FR-74) and FR-81 to FR-85. `node scripts/requirements-report.mjs` lists them.
- **The hosted Work Pack API** stores no tender content in the clear and passes its tests, including the real
  client against the real server and the scripted team's PCs syncing through it. It stores a key
  grant only from a device that may grant its epoch, so no member can lock a PC out of a tender
  by filling its key slot first
  ([ADR-0046](docs/adr/ADR-0046-the-hosted-work-pack-takes-a-key-grant-only-from-a-device-that-may-grant-it-and-a-directory-from-any-member.md)).
  A PC that is granted a key its epoch's first event does not commit to sets the grant aside, and
  the Authority's PC grants the slot again, as on the shared folder; only the PC a grant is sealed
  to can set it aside
  ([ADR-0050](docs/adr/ADR-0050-the-hosted-work-pack-lets-the-pc-a-key-grant-is-sealed-to-set-it-aside.md)).
  It is off in pilot builds.
- **Not built:** the file walker that indexes a PC, Windows scheduled toasts and tasks, the
  Docling, OCR and Presidio back ends of the worker, the app lock, the disk-encryption check,
  and the fuzz targets.
- **Windows is built, linted and tested in CI.** The merge gate passes on `windows-2025` and
  `ubuntu-24.04`. The Windows job builds with default features: the Windows secret store is
  compiled there and never run, and the Tauri window is built on Linux only, in the `linux-shell`
  job.
- **Not verified anywhere:** a macOS build, the Tauri window on Windows or macOS, TLS paths, a
  real llama-server, a real phone or modem for SMS.
- **Who decided.** An AI agent acting as engineering lead made most of the recorded decisions,
  and the repository owner has not reviewed them. The index in `docs/adr/` says who decided each
  one ([ADR-0027](docs/adr/ADR-0027-say-who-made-each-recorded-decision.md)).
- **Decided:** the repository owner adopted the specification's recommendation for each of the
  nine founder decisions on 2026-11-26. One person gave that instruction, and the specification
  assigns four of the nine to both technical founders or to the CEO with counsel
  ([ADR-0022](docs/adr/ADR-0022-adopt-the-defaults-for-the-nine-founder-decisions.md)). Three of
  them are gated: the default model on the three-laptop benchmark, Mode B on counsel's opinion,
  and the pilot countries on the start of Phase 3.
- **Decided on 2026-11-28 (delegated by the owner):** every take-over of the Authority role and
  every early deletion need two shares of the recovery kit; a role belongs to a key, so a person
  who changes role moves to the new role's key; names of content are SHA-256 hashes
  ([ADR-0031](docs/adr/ADR-0031-owner-decisions-recovery-early-deletion-roles-and-names.md)).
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
| `apps/desktop` | The React and TypeScript interface. `src-tauri` holds the desktop program: the core, and the Tauri window behind the `shell` feature |
| `worker` | The Python parsing worker, a uv project, reached over stdio |
| `services/workpack-api` | The Phase 3 hosted Work Pack API, which stores no tender content in the clear |
| `eval` | The evaluation harness for the plan's blind protocol on golden tenders |
| `scripts` | The local merge gate, the module-boundary check, the documentation pointer check and the requirement report |
| `docs` | Architecture, decisions, security, runbooks and the model card ([map](docs/README.md)). Start with the [system context](docs/architecture/context.md) and the [sequences](docs/architecture/sequences.md) |
| `governance` | The AI risk register and the AI bill of materials |
| `.github` | CI, nightly and release workflows |
| `.opengrep` | KotevIQ's own static-analysis rules and their test fixtures |

## Run the checks

You need the Rust toolchain that `rust-toolchain.toml` pins, Node 24 with pnpm 11, and uv.

```sh
scripts/verify.sh
```

The script runs the boundary check, the documentation pointer check and their tests, rustfmt,
clippy with warnings as errors, the workspace tests, and, when present, the worker's and the interface's checks. It stops at the
first failure and prints `verify: all gates passed` at the end. The first run compiles SQLCipher
and OpenSSL from source, which takes a few minutes.

To see which requirements have tests, run `node scripts/requirements-report.mjs`. It writes
Markdown and JSON to `target/requirements-report/`.

## Contributing and security

- [CONTRIBUTING.md](CONTRIBUTING.md): commits, the merge gate, test names and dependencies.
- [SECURITY.md](SECURITY.md): how to report a vulnerability and verify a release.

The product is proprietary and confidential.
