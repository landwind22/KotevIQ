# Setup

This page lists what KotevIQ puts on a PC and on the Work Pack host: the processes, the files,
the secrets, the build variants and the checks that build them. It describes the tree on
2026-12-24. To install the toolchain, follow
[CONTRIBUTING.md](../../CONTRIBUTING.md#set-up-once). To start the app on a Linux workstation,
follow [how to run the desktop app on Linux](../runbooks/run-the-desktop-app-on-linux.md).

## Processes

| Process | Started by | What it does | Code |
|---|---|---|---|
| The window, `kotev-desktop` built with the cargo feature `shell` | The key holder | Opens the core, then the window, then `WindowTick` and, on Linux, `HeritageWatch` | `apps/desktop/src-tauri/src/shell.rs` |
| The headless run, the same binary with `--deliver-due` | On Windows, the per-user task `KotevIQ-deliver-due`, written after a reminder tick. Linux has no Task Scheduler | Runs one pass, a sync and the due reminders, and exits. Only the Authority PC sends a due external reminder at its scheduled time. The named standby PC sends that reminder 15 minutes later when the Authority PC made no attempt, using the routes and addresses sealed to it | `apps/desktop/src-tauri/src/reminders.rs`, `crates/kotev-notify/src/windows.rs` |
| The hosted Work Pack API, `kotev-workpack-api` | The operator, following [the Docker runbook](../runbooks/docker-and-ngrok.md). Tests also start it | Stores and serves the Work Pack's objects, and reads no tender content. `App::open` uses `HostedTransport` when `settings.json` names `workpack_url` | `services/workpack-api/src/main.rs`, `apps/desktop/src-tauri/src/app.rs` |
| The parsing worker, `kotev-worker` or `worker/main.py` | The core, when a parse or a Word build needs it | Parse documents over stdio | `apps/desktop/src-tauri/src/app.rs` |
| The Mode A servers, `llama-server` | The shell, when the verified model files and the binary are on this PC | Serve a local model on 127.0.0.1 with a per-session key | `apps/desktop/src-tauri/src/mode_a.rs` |

One process at a time holds a data folder
([ADR-0045](../adr/ADR-0045-one-process-per-data-folder-and-a-sync-folds-only-work-packs-it-does-not-remember.md)).
The headless run exits with one of three codes.

| Exit code | Meaning |
|---|---|
| 0 | The pass ran and named no failure |
| 75 | The window, or another run, holds the data folder. Nothing was synced or sent. The code means "try again later", for the scheduled task |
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
   `local.json`. The adapter is `HostedTransport` when `settings.json` names `workpack_url`.
   Otherwise it is the folder named by
   `workpack_dir`, which the window can change while the app runs (`apps/desktop/src-tauri/src/place.rs`).
8. The shell builds the window, starts `WindowTick`, and on Linux starts `HeritageWatch`.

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
| `settings.json` | The Work Pack folder `workpack_dir`, an optional hosted URL `workpack_url`, optional model URLs, an optional worker command, and `require_disk_encryption`. A file that does not parse is refused, never replaced | `Config::load_or_create`, then `App::use_work_pack_folder` when the person chooses the shared folder, or the operator who points the PC at the hosted API |
| `local.json` | The Work Packs this PC takes part in, when a sync last reached the Work Pack folder, and which tenders a change of the recovery kit has not reached yet | `App` |
| `key-ring.json` | The organisation key ring on the Authority PC. The same ring is also written, signed, into the shared Work Pack folder so a replacement Authority PC can read revoked keys | `App` |
| `revoked-keys.json` | The revoked key IDs, signed by the Authority PC. A copy stays in the shared Work Pack folder so a rebuild can keep those keys revoked after both ring files are gone | `App` |
| `key-ring.accepted` | A local mark that this Authority PC has already read the key ring. After that mark, a shared ring signed by an inactive Authority PC is ignored | `App` |
| `diagnostics.log`, `diagnostics.1.log` | What the app did and what failed, as event names, error codes and versions, with no tender text, file names or people. At 256 KiB the first becomes the second, and the older second is dropped | `diagnostics` |
| `notification-routes.json` | Reminder route hosts, names, the Android SMS gateway, the USB modem port, and the SMS route order on the Authority PC; a named standby PC also stores a sealed copy without `modem_port`. Passwords stay in the secret store | `App` |
| `sms-health.json` | Latest SMS gateway and USB modem health check result on the Authority PC (status, check time, and CSQ signal only) | `App` |
| `calendars/<tender>.ics` | The RFC 5545 calendar file for that tender's deadline and milestones, rewritten after each reminder tick | `App` |
| `kotev.lock` | Nothing. The process that has the folder open holds a lock on it. The file stays empty and is never deleted | `App::open` |
| `secrets/store-key.dpapi`, `secrets/device-identity.dpapi`, `secrets/own-history.dpapi`, `secrets/app-lock.dpapi`, `secrets/mode-b-api-key.dpapi`, `secrets/notification-secrets.dpapi` | On Windows only: the six secrets below, each sealed with DPAPI | `DpapiStore` |

## The secret store

| Operating system | Store | State today |
|---|---|---|
| Windows | DPAPI, with the sealed blobs in `secrets` in the data folder | The round-trip test `dpapi_roundtrips_and_deletes_a_secret_on_windows` runs in the Windows merge-gate job |
| macOS | The login Keychain | Type-checks for its target. It has never run |
| Linux | The freedesktop Secret Service, in a build with the feature `shell` | Runs. CI tests it against a throwaway GNOME Keyring |
| Anything else, or Linux without `shell` | None. The app refuses to start | Tested |

| Secret | What it is |
|---|---|
| `store-key` | The 32-byte key of `kotev.db` |
| `device-identity` | This PC's device ID and the secret half of its identity |
| `own-history` | For each Work Pack, the last of this PC's own events that a listing showed. It is not a secret. It is kept here so that a restore of the data folder does not roll it back. On Windows it sits in the data folder and does come back with a restore ([ADR-0043](../adr/ADR-0043-the-app-takes-over-from-the-sequencer-it-sees-and-pulls-before-its-first-write.md)) |
| `app-lock` | The salted digest and idle timeout of this PC's passcode lock |
| `mode-b-api-key` | The Mode B provider key. The window never reads it back |
| `notification-secrets` | SMTP, ntfy and SMS gateway passwords for reminder routes. The window never reads them back |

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
| `keys/{epoch}-recovery.json` | The same key, sealed to the organisation's recovery key | For epoch 1, the PC that created the tender, until the Authority's PC makes its own (ADR-0085). For a later epoch, the Authority's PC only. After a kit change, the Authority's PC destroys the old grant and writes a grant sealed to the new recovery key |
| `directory/{serial}.json` | One serial of the signed device directory | The Authority's PC. Any PC that holds it puts it back |
| `key-ring.json` | The signed organisation key ring | The Authority's PC |
| `revoked-keys.json` | The signed revoked key IDs | The Authority's PC |
| `organisation-names.json`, beside the Work Packs and not in one | The names of the organisation, signed, and sealed to each active PC ([ADR-0071](../adr/ADR-0071-the-authority-enters-the-names-of-the-organisation-and-a-file-that-holds-none-of-them-is-no-proof.md)) | The Authority's PC |
| `standby-pc.json` | The signed second PC the Authority named as the standby sender | The Authority's PC |
| `offers-<PC>-<tender>.json` | The passages that a Bid Manager offers for a tender, signed, and sealed with the tender's key to the Authority's PC ([ADR-0078](../adr/ADR-0078-the-bid-manager-can-offer-a-passage-from-the-own-files-and-a-draft-rests-on-it-first.md)) | The Bid Manager's PC |
| `standby-delivery.json` | The Authority routes and collected alert addresses, sealed to the named standby PC | The Authority's PC |
| `reminder-attempts-{device_id}.json` | The signed external send attempts of one PC, with no message and no address | The PC that made the attempts |
| `.set-aside.*` | Bytes a PC fetched and refused, moved out of the listing. Also an entry of the wrong kind that a PC found where it writes: a folder or a link where an object's file belongs, or a file or a link where a folder belongs. The name never parses as an object or a Work Pack ID | The PC that fetched the bytes ([ADR-0042](../adr/ADR-0042-a-sync-reads-what-it-needs-repairs-the-folder-and-judges-clocks-by-what-absence-cannot-explain.md)), or the PC that wrote there ([ADR-0054](../adr/ADR-0054-an-entry-of-the-wrong-kind-in-the-work-pack-folder-is-set-aside-and-one-work-pack-that-fails-stops-no-other.md)) |

`ObjectName` in `crates/kotev-app/src/ports.rs` is the one place that builds these names.

Only a folder is a Work Pack, and only a plain file is an object. A PC does not pull a file or a
link whose name is a Work Pack ID. A listing passes over a Work Pack folder or a kind folder that
something else replaced, as if it were missing, and the next put there sets the entry aside
before it writes. A read opens the parent folder with `O_NOFOLLOW`, then opens the last name
with `O_NOFOLLOW`, so a parent folder swapped for a link does not yield bytes from outside the
Work Pack
([ADR-0054](../adr/ADR-0054-an-entry-of-the-wrong-kind-in-the-work-pack-folder-is-set-aside-and-one-work-pack-that-fails-stops-no-other.md)).
A put opens the parent folder with `O_NOFOLLOW`, writes the temporary file with `O_NOFOLLOW`, and hard-links the object by the last name, so a parent folder swapped for a link does not receive the bytes.
A folder inside a Work Pack that the operating system refuses to this PC fails with `NO_ACCESS`.
That is a refusal of the one Work Pack and not an outage of the shared folder.

### The hosted Work Pack

The hosted API serves the same objects under `/v1/workpacks/{workpack_id}/`, with a key grant at
`keys/{epoch}/{device_id}`. The module documentation of `services/workpack-api/src/lib.rs` lists
every route, limit and refusal.

| Setting | Meaning |
|---|---|
| `KOTEV_DATA_DIR` | The folder that holds the stored objects. Required |
| `KOTEV_REGISTRY` | The registry file: the devices of each Work Pack, and which one is the Authority's. Required. It is read at start and again when it changes |
| `KOTEV_LISTEN` | The address to listen on. The default is `127.0.0.1:8080` |
| `KOTEV_STORE` | Storage backend: `fs`, `sia-s3d`, or `sia-sim`, an in-memory simulator that loses everything when the server stops. The container image sets `fs`. The program does not start when this is not set ([ADR-0056](../adr/ADR-0056-decentralized-work-pack-blob-storage-via-sia-sdk-behind-workpack-api.md), [ADR-0090](../adr/ADR-0090-the-hosted-work-pack-comes-back-whole-from-a-backup-and-refuses-work-it-cannot-finish.md)) |

A request signs the hash of its body. The server refuses work that it cannot finish: a body over the limit, an upload that
stalls, and any upload when the disk is nearly full.
[How to operate the hosted Work Pack](../runbooks/operate-the-hosted-work-pack.md) covers the registry, backups, a restore
and the numbers to watch.

The server stores a key grant only from a device that may grant its epoch. It lets the device a
grant is sealed to take it out, and the Authority's device that of the recovery kit and that of a
device that the registry does not list for the Work Pack
([ADR-0046](../adr/ADR-0046-the-hosted-work-pack-takes-a-key-grant-only-from-a-device-that-may-grant-it-and-a-directory-from-any-member.md),
[ADR-0050](../adr/ADR-0050-the-hosted-work-pack-lets-the-pc-a-key-grant-is-sealed-to-set-it-aside.md),
[ADR-0086](../adr/ADR-0086-a-deletion-takes-the-sealed-keys-out-of-the-work-pack-too.md)).

## Build variants

| Variant | How to build it | What it adds |
|---|---|---|
| The core alone | `cargo build -p kotev-desktop` | Nothing with a window. The tests run this build |
| The window | `cargo build -p kotev-desktop --features shell` | Tauri, the updater plugin, the message box and the Linux secret store |
| The hosted transport | `--features hosted` on `kotev-sync`. `kotev-desktop` enables that feature | The HTTPS client for the hosted Work Pack |
| Mode B | `--features mode-b` on `kotev-desktop` | The client for a cloud model provider, and its panels in the window. No standard or release build has it (ADR-0022, decision 6) |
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
| `verify (ubuntu-24.04)`, `verify (windows-2025)` | The gate scripts, formatting, clippy with warnings as errors and every test, the walk of one tender across four PCs included. On Ubuntu the walk runs again with no network, after the gate brings loopback up, and the job fails when that run is skipped. Windows has no network namespace, so that run is skipped there |
| `linux-shell` | The window builds, lints and passes its tests on Linux, the Secret Service included |
| `coverage` | Line and region coverage of `kotev-domain` and `kotev-readiness` stay above their thresholds |
| `supply-chain` | cargo-deny, cargo-machete, OSV-Scanner and gitleaks |
| `static-analysis` | typos, actionlint, zizmor, Opengrep and the duplication limit |
| `requirements-report` | Every requirement ID a test names exists in the specification |

The `nightly` workflow runs each night and by hand, and opens an issue when it finds something
([how to read it](../runbooks/read-the-nightly-report.md)). It runs mutation tests and cargo-fuzz on sync
envelopes, licence files, worker replies, and tender text sent to the Word writer. The
`trial-build` workflow packs the installers without a secret, by hand and when a pull request changes the packaging
([ADR-0087](../adr/ADR-0087-a-trial-build-walks-the-path-of-a-release-before-anybody-pushes-a-tag.md)). The
`release-build` and `release` workflows have never run
([ADR-0026](../adr/ADR-0026-ci-on-github-hosted-runners-for-now.md)).
