# Setup

This page lists what KotevIQ puts on a PC and on the Work Pack host: the processes, the files,
the secrets, the build variants and the checks that build them. It describes the tree on
2026-12-04. To install the toolchain, follow
[CONTRIBUTING.md](../../CONTRIBUTING.md#set-up-once). To start the app on a Linux workstation,
follow [how to run the desktop app on Linux](../runbooks/run-the-desktop-app-on-linux.md).

## Processes

| Process | Started by | What it does | Code |
|---|---|---|---|
| The window, `kotev-desktop` built with the cargo feature `shell` | The key holder | Opens the core, then the window, then `WindowTick` | `apps/desktop/src-tauri/src/shell.rs` |
| The headless run, the same binary with `--deliver-due` | A scheduled task. None is installed yet | Runs one pass, a sync and the due reminders, and exits | `apps/desktop/src-tauri/src/reminders.rs` |
| The hosted Work Pack API, `kotev-workpack-api` | Nobody yet, outside the tests. The desktop program has no transport for it | Stores and serves the Work Pack's objects, and reads no tender content | `services/workpack-api/src/main.rs` |
| The sidecars, `kotev-worker` and `llama-server` | The shell, through `Sidecars::spawn`. Nothing calls it yet | Parse documents over stdio, and serve a local model on 127.0.0.1 | `apps/desktop/src-tauri/src/shell.rs` |

One process at a time holds a data folder
([ADR-0045](../adr/ADR-0045-one-process-per-data-folder-and-a-sync-folds-only-work-packs-it-does-not-remember.md)).
The headless run exits with one of three codes.

| Exit code | Meaning |
|---|---|
| 0 | The pass ran and named no failure |
| 75 | The window, or another run, holds the data folder. Nothing was synced or sent. The code means "try again later", for the scheduled task once one exists |
| 1 | The app could not start, or the pass named a failure |

## Start-up order

The order is fixed so that a PC that cannot keep its keys is left as it was.

1. The shell finds the data folder (`default_data_dir`).
2. `Platform::os` asks for the operating system's secret store. With none, the start is refused
   with `StartError::NoSecretStore` and nothing is written.
3. `Config::load_or_create` reads `settings.json`. On a first run it writes one that names
   `workpacks` in the data folder as the Work Pack folder.
4. `App::open` takes an exclusive lock on `kotev.lock`. A second process is refused with
   `StartError::DataFolderInUse`.
5. `App::open` loads the store key and the device identity from the secret store. A first run
   makes both from the operating system's random source.
6. `App::open` opens `kotev.db` with the store key. A store that the key does not open is refused
   and left as it was.
7. `App::open` builds the Work Pack service and the sync adapter over the store, and reads
   `local.json`.
8. The shell builds the window and starts `WindowTick`.

A failed start says why on stderr and in a native message box
([ADR-0047](../adr/ADR-0047-the-app-names-what-a-take-over-removes-the-window-sends-due-reminders-and-a-failed-start-says-why.md)).

## The data folder

| Operating system | Path |
|---|---|
| Windows | `%LOCALAPPDATA%\KotevIQ`. Local, never Roaming, so no profile sync carries it off the PC |
| macOS | `~/Library/Application Support/KotevIQ` |
| Linux | `$XDG_DATA_HOME/KotevIQ`, or `~/.local/share/KotevIQ` |

| File | What it holds | Written by |
|---|---|---|
| `kotev.db` | The encrypted store: events, read models, content keys, the pinned Authority key, section files, reminders and the audit log. The [data model](data-model.md) lists its tables | `kotev-store` |
| `settings.json` | The path of the Work Pack folder, `workpack_dir`. A file that does not parse is refused, never replaced | `Config::load_or_create`, then the person who points the PC at the shared folder |
| `local.json` | The Work Packs this PC takes part in, and when a sync last reached the Work Pack folder | `App` |
| `kotev.lock` | Nothing. The process that has the folder open holds a lock on it. The file stays empty and is never deleted | `App::open` |
| `secrets/store-key.dpapi`, `secrets/device-identity.dpapi`, `secrets/own-history.dpapi` | On Windows only: the three secrets below, each sealed with DPAPI | `DpapiStore` |

## The secret store

| Operating system | Store | State today |
|---|---|---|
| Windows | DPAPI, with the sealed blobs in `secrets` in the data folder | Type-checks for its target. It has never run |
| macOS | The login Keychain | Type-checks for its target. It has never run |
| Linux | The freedesktop Secret Service, in a build with the feature `shell` | Runs. CI tests it against a throwaway GNOME Keyring |
| Anything else, or Linux without `shell` | None. The app refuses to start | Tested |

| Secret | What it is |
|---|---|
| `store-key` | The 32-byte key of `kotev.db` |
| `device-identity` | This PC's device ID and the secret half of its identity |
| `own-history` | For each Work Pack, the last of this PC's own events that a listing showed. It is not a secret. It is kept here so that a restore of the data folder does not roll it back. On Windows it sits in the data folder and does come back with a restore ([ADR-0043](../adr/ADR-0043-the-app-takes-over-from-the-sequencer-it-sees-and-pulls-before-its-first-write.md)) |

The app never falls back to keeping a key in a plain file
([ADR-0020](../adr/ADR-0020-protect-local-secrets-with-the-os-data-protection-apis.md),
[ADR-0036](../adr/ADR-0036-run-the-desktop-app-on-linux-with-the-secret-service.md)).

## The Work Pack

The Work Pack folder holds one folder per tender, named by the Work Pack ID. Every name inside is
built from identifiers, never from user text (C-19).

| Name | What it is | Who writes it |
|---|---|---|
| `events/{event_id}.json` | One signed, encrypted event. Its name is the hash of its content | The PC that wrote the event. Any PC that holds it puts it back when it goes missing |
| `objects/{version_id}.bin` | One sealed section version. Its name is the hash of its sealed bytes | The section's owner, before the event that publishes it |
| `keys/{epoch}-{device_id}.json` | The content key of one epoch, sealed to one device | For epoch 1, the PC that created the tender or the Authority's PC. For a later epoch, the Authority's PC. Any other PC writes a later epoch's key to one slot only, the Authority's PC's own ([ADR-0053](../adr/ADR-0053-a-take-over-settles-a-contested-key-epoch-any-pc-grants-a-later-key-to-the-authoritys-pc-and-every-holder-puts-the-creation-back.md)) |
| `keys/{epoch}-recovery.json` | The same key, sealed to the organisation's recovery key | For epoch 1, the PC that created the tender or the Authority's PC. For a later epoch, the Authority's PC only |
| `directory/{serial}.json` | One serial of the signed device directory | The Authority's PC. Any PC that holds it puts it back |
| `.set-aside.*` | Bytes a PC fetched and refused, moved out of the listing. Also an entry of the wrong kind that a PC found where it writes: a folder or a link where an object's file belongs, or a file or a link where a folder belongs. The name never parses as an object or a Work Pack ID | The PC that fetched the bytes ([ADR-0042](../adr/ADR-0042-a-sync-reads-what-it-needs-repairs-the-folder-and-judges-clocks-by-what-absence-cannot-explain.md)), or the PC that wrote there ([ADR-0054](../adr/ADR-0054-an-entry-of-the-wrong-kind-in-the-work-pack-folder-is-set-aside-and-one-work-pack-that-fails-stops-no-other.md)) |

`ObjectName` in `crates/kotev-app/src/ports.rs` is the one place that builds these names.

Only a folder is a Work Pack, and only a plain file is an object. A PC does not pull a file or a
link whose name is a Work Pack ID. A listing passes over a Work Pack folder or a kind folder that
something else replaced, as if it were missing, and the next put there sets the entry aside
before it writes. A put does not follow a link that is there when it checks. A link swapped in
between the check and the write is followed
([ADR-0054](../adr/ADR-0054-an-entry-of-the-wrong-kind-in-the-work-pack-folder-is-set-aside-and-one-work-pack-that-fails-stops-no-other.md)).
A folder inside a Work Pack that the operating system refuses to this PC fails with `NO_ACCESS`.
That is a refusal of the one Work Pack and not an outage of the shared folder.

### The hosted Work Pack

The hosted API serves the same objects under `/v1/workpacks/{workpack_id}/`, with a key grant at
`keys/{epoch}/{device_id}`. The module documentation of `services/workpack-api/src/lib.rs` lists
every route, limit and refusal.

| Setting | Meaning |
|---|---|
| `KOTEV_DATA_DIR` | The folder that holds the stored objects. Required |
| `KOTEV_REGISTRY` | The registry file: the devices of each Work Pack, and which one is the Authority's. Required. It is read at start |
| `KOTEV_LISTEN` | The address to listen on. The default is `127.0.0.1:8080` |
| `KOTEV_STORE` | Storage backend: `fs` (default) or `sia-sim` (`SiaStore` with the offline Sia simulator, [ADR-0056](../adr/ADR-0056-decentralized-work-pack-blob-storage-via-sia-sdk-behind-workpack-api.md)) |

The server stores a key grant only from a device that may grant its epoch, and lets only the
device a grant is sealed to set it aside
([ADR-0046](../adr/ADR-0046-the-hosted-work-pack-takes-a-key-grant-only-from-a-device-that-may-grant-it-and-a-directory-from-any-member.md),
[ADR-0050](../adr/ADR-0050-the-hosted-work-pack-lets-the-pc-a-key-grant-is-sealed-to-set-it-aside.md)).

## Build variants

| Variant | How to build it | What it adds |
|---|---|---|
| The core alone | `cargo build -p kotev-desktop` | Nothing with a window. The tests run this build |
| The window | `cargo build -p kotev-desktop --features shell` | Tauri, the updater plugin, the message box and the Linux secret store |
| The hosted transport | `--features hosted` on `kotev-sync` | The HTTPS client for the hosted Work Pack |
| Mode B | `--features mode-b` on `kotev-ai` | The client for a cloud model provider |
| The interface the app ships | `pnpm run build` in `apps/desktop` | Talks to the core and carries no sample data |
| The interface with sample data | `pnpm dev` or `pnpm run build:sample` in `apps/desktop` | Runs in a browser on a fictional tender |

## Timers

| Timer | Value | Where |
|---|---|---|
| The window's pass | Once when the window opens, then 60 seconds after each pass finishes | `WINDOW_TICK` in `apps/desktop/src-tauri/src/reminders.rs` |
| The interface's read of `sync_status` | Every 30 seconds, so it sees each pass | `apps/desktop/src/app/Shell.tsx` |
| A reminder counts as late | Two minutes after its time. A compile-time assertion keeps `WINDOW_TICK` under that. Nothing bounds how long one pass takes | `apps/desktop/src-tauri/src/reminders.rs` |

## Checks that build it

`scripts/verify.sh` is the local merge gate. CI runs the same script in its `verify` job, on
Ubuntu and on Windows.

| CI job | What it proves |
|---|---|
| `verify (ubuntu-24.04)`, `verify (windows-2025)` | The gate scripts, formatting, clippy with warnings as errors and every test, the walk of one tender across four PCs included. On Ubuntu the walk runs again with no network, and the job fails when that run is skipped. Windows has no network namespace, so that run is skipped there |
| `linux-shell` | The window builds, lints and passes its tests on Linux, the Secret Service included |
| `coverage` | Line and region coverage of `kotev-domain` and `kotev-readiness` stay above their thresholds |
| `supply-chain` | cargo-deny, cargo-machete, OSV-Scanner and gitleaks |
| `static-analysis` | typos, actionlint, zizmor, Opengrep and the duplication limit |
| `requirements-report` | Every requirement ID a test names exists in the specification |

The `nightly` workflow is started by hand. The `release-build` and `release` workflows have never
run ([ADR-0026](../adr/ADR-0026-ci-on-github-hosted-runners-for-now.md)).
