---
status: accepted
date: 2026-11-27
decision-makers: repository owner, delegated to the engineering lead
---

# Build the desktop composition root as plain Rust, with the Tauri shell behind a feature

## Context and Problem Statement

`apps/desktop/src-tauri` (`kotev-desktop`) is where every crate meets: the encrypted store, the
device identity, the Authority's directory, the Work Pack service, the sync adapter, the
Compliance Rail and the sectionaliser. The architecture claims the core can be tested without a
PC window, a model or a network. Until this record, each crate was proven alone or in pairs, and
nothing ran them as one program.

The machines this repository is developed on cannot build Tauri. A Tauri build on Linux needs the
WebKitGTK development headers, and they are not installed. The Windows CI runner can build it.
How is the composition root built so that the whole product is tested here, and the window is
still built where it can be?

ADR-0020 chose the operating system's own protection for the store key and the device identity,
and its Confirmation section said the implementation was still to come. Accepted records are not
edited, so this record also says what was built for it.

## Considered Options

- A plain-Rust application object and five plain command functions, with every line that names
  `tauri` behind a cargo feature `shell` that is off by default.
- The Tauri shell in a separate crate outside the workspace, depending on a plain-Rust core crate.
- The shell always on, with the WebKitGTK headers installed on every development machine.
- Tests through `tauri::test` and a mock runtime.

## Decision Outcome

Chosen option: the plain-Rust application object with the shell behind the `shell` feature,
because `cargo build --workspace` and `cargo test --workspace` keep working on Linux, the whole
product is exercised by ordinary integration tests, and the Windows CI job builds the same crate
with `--features shell`. A separate crate would split one composition root in two for no gain. A
mock runtime would still need the headers to compile.

**The application object.** `kotev_desktop::App` owns one PC's wiring:

- `Arc<Store>` from `Store::open`, which is the event store, audit log, local policy, key vault
  and pin store.
- `Arc<DeviceIdentity>`, and an `OrgDirectory` over the store. The same `OrgDirectory` is the
  roster the Work Pack service folds with and the directory the sync adapter trusts, so the two
  can never disagree about who wrote an event.
- `WorkPackService` and `WorkPackSync`. The sync adapter's transport opens the Work Pack folder
  again on every call, so the app starts while the share is not mounted.
- `DiskSectionFiles`, the sealed and decrypted section copies in the app-data folder.
- `local.json` in the data folder, with the IDs of the Work Packs this PC takes part in and the
  time of the last good sync. The store has no way to list Work Packs, and the shared folder may
  be offline, so this list is what lets a lead keep working offline. It holds no content.

`App::open` takes a `Platform`: the secret store, the clock, the ID generator, the random source
and the user's time zone. `Platform::os` supplies the real ones (UUIDv7 IDs, the system clock,
`OsEntropy`), and tests supply fixed ones.

**The commands.** `session`, `sync_status`, `authority_desk`, `my_section` and `open_source` are
plain functions on `App` that return serialisable view types. The views come from
`WorkPackService::view` and the Compliance Rail. Readiness crosses as `Tally::basis_points` with
the band and the thresholds beside it, never the raw tally. `my_section` chooses the section from
the signed-in key (C-11). The Authority Desk is refused to a department lead. A document name is
cut to its last component, because the domain does not refuse a name with a folder in it. A
failed command crosses as a code and a fixed sentence (`CommandError`).

**The contract.** `apps/desktop/src/bindings/fixtures/*.json` are the replies of real `App`s to
a scripted tender. `tests/contract.rs` rebuilds them and fails on any difference, and
`src/bindings/fixtures.test.ts` parses the same files with the Zod schemas. The Rust view types
and the TypeScript contract therefore agree by construction.

**What tauri-specta generates.** The view types embed `kotev-domain` types, which do not
implement `specta::Type`, and mirroring them would be a second copy that drifts. So the shell
commands return `serde_json::Value`, and tauri-specta exports the command names and argument
types to `src/bindings/commands.ts` in debug builds. That generated file replaces
`src/bindings/tauri.ts` and the command-name strings in `createApi`. The reply schemas stay in
`schema.ts`, held to the Rust by the fixtures.

**The secret store** (what ADR-0020 asked for):

- A port, `SecretStore`, stores, loads and deletes a secret named by the `SecretName` enum, so a
  secret is never filed under user text.
- On Windows, the WinRT `DataProtectionProvider` with the descriptor `LOCAL=user` protects each
  secret. That is DPAPI, in its DPAPI-NG form, bound to this Windows user on this PC. The blob is
  kept in `<data>\secrets\<name>.dpapi`. The `windows` crate's WinRT projection is safe Rust,
  while the classic `CryptProtectData` call needs `unsafe`, which the workspace forbids.
- On macOS, the login Keychain keeps each secret as a generic password of the service `KotevIQ`.
- On Linux there is no implementation. `App::start` refuses with `StartError::NoSecretStore`
  before it writes anything, and never falls back to a file.
- The first run makes the store key and the device identity and stores them. Later runs load
  them. A store file that the stored key does not open is refused, never replaced.
- Both OS implementations sit behind `cfg(target_os)` with target-specific dependencies, so a
  Linux build compiles neither.

**The shell** (`src/shell.rs`, `build.rs`, `tauri.conf.json`, `capabilities/`,
`permissions/`, `../isolation/`):

- Tauri 2.12.7, which is past the fixes for GHSA-7gmj-67g7-phm9 (2.11.1) and GHSA-w28w-mhc8-qvjv
  (2.11.6). tauri-specta `=2.0.0-rc.29`, specta `=2.0.0-rc.28` and specta-typescript `=0.0.15`
  are exact pins, as tauri-specta's documentation asks for its release candidates.
- The CSP names no remote origin. `freezePrototype` is on and the asset protocol is off.
- The isolation pattern is on. Its hook passes a call to an app command only with exactly that
  command's arguments, identifiers and page numbers, and reroutes anything else to a command
  that does not exist, so the call is rejected. It is a plain script, because ES modules do not
  load in the isolation frame.
- `build.rs` declares the five commands in an `AppManifest`, so a window may call a command only
  if its capability grants it. `capabilities/main.json` and `capabilities/polish.json` each name
  one window label and one permission set from `permissions/windows.toml`. No window has a file,
  shell or other plugin permission. All file reading is in Rust, inside the data folder.
- The `Sidecar` enum names the only two programs the app may start. Their arguments come from
  the builders in `kotev-ai` and `kotev-worker-client`. Every started sidecar is killed when the
  app exits.
- A navigation-lock plugin refuses every navigation away from the app's own bundle
  (`kotev_desktop::navigation::is_app_url`).
- The updater's public key is a placeholder. `build.rs` fails a release build while it is still
  there, and `createUpdaterArtifacts` makes bundling fail without the signing key.
- The interface picks its transport when it is built. `vite build --mode shell` uses the Tauri
  transport, and tests and `pnpm dev` keep the in-memory core. The shell bundle carries no sample
  data.

**The headless reminder run.** `KotevIQ.exe --deliver-due` (reminder layer 3) opens the app,
asks `kotev_deadline::due` which rows are due, and sends each external one through the
`NotificationRoute` for its channel with only the three fields C-12 allows. `App::deliver_due` is
tested with a recording route.

## Consequences

- Good, because the whole product runs as one program in a test: four PCs, real encrypted
  stores, real cryptography and the folder transport, from enrolment to shredding.
- Good, because the reply contract cannot drift without a test going red on one side.
- Good, because the crate keeps the workspace ban on `unsafe`, DPAPI included.
- Bad, because nothing that names `tauri` was compiled with the real build script, the generated
  context or the updater plugin. Until the Windows runner builds `--features shell`, the shell is
  written code, not tested code.
- Bad, because `Cargo.lock` now holds the Tauri tree, about 320 more packages, and `deny.toml`
  checks every target with every feature. The Linux part of that tree includes the GTK3 bindings
  (`gtk`, `gdk`, `atk` 0.18), `glib` 0.18 and `proc-macro-error` 1.0, which carry unmaintained or
  unsound advisories as far as is known here. `cargo deny` was not run on this machine. Expect the
  supply-chain gate to fail until the owner decides how `deny.toml` treats them.
- Bad, because the isolation frame's origin has a random name per build. The CSP allows frames
  from `http://*.localhost`, which is the Windows form. Whether macOS needs another source is
  unverified.
- Bad, because some views are thinner than the interface can show. A key holder is shown by role,
  because the signed directory carries no names. The material list is always empty, because no
  source of material is wired. The headless run has no rows and no routes, because `kotev-store`
  has no API for the notification table and the routes' settings are not stored.
- Bad, because after a shred the local store still holds the tender's decrypted events. The views
  refuse to show a shredded tender, and the keys and section copies are gone, but the store needs
  a purge of the tender's events and read models to finish the job.
- Out of scope, and left as marked seams in the code: the installer, code signing, Windows toasts
  and Task Scheduler entries, the disk-encryption check (FR-101), the app lock (FR-74), first-run
  onboarding, the source viewer, and spawning the two sidecars. `externalBin` is added to
  `tauri.conf.json` with the packs, because the build refuses a sidecar file that is not there.

## Confirmation

- `cargo test -p kotev-desktop` runs `tests/end_to_end.rs`: four `App`s on real stores in
  temporary folders walk one tender through enrolment, extraction, deadline confirmation, answers
  with evidence, the FR-41 gate, an offline lead whose versions arrive in order (UC-06), import,
  approval naming the blocking gap, review, submission, closing and shredding. Every PC's audit log
  and signed export verify, and a restart on the same folder shows the same views.
- The privacy check runs the same suite in a network namespace whose only interface is loopback,
  together with a control that must fail to connect out:
  `cargo test -p kotev-desktop --no-run && unshare -rn cargo test -p kotev-desktop --offline -- --include-ignored`.
  Outside the namespace the control fails, which shows it detects a network.
- `tests/contract.rs` and `src/bindings/fixtures.test.ts` hold the reply contract from both sides.
- `tests/startup.rs` checks that the app refuses to start without an OS secret store and writes
  nothing, that the first run makes both secrets and a restart loads the same ones, and that a
  store the stored key does not open is refused and left as it was.
- On 2026-11-27 the Windows secret store and the macOS one were type-checked and linted with the
  workspace lints in a throwaway crate, with `cargo clippy --target x86_64-pc-windows-gnu` and
  `--target aarch64-apple-darwin`. `src/shell.rs` was checked the same way for Windows against the
  real Tauri crates, without the updater line and with a mock context in place of the generated
  one. Neither OS store has run.
- The Windows CI job must build `--features shell` and start the app once before this record's
  shell part counts as confirmed.
