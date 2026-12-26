# System context

This page shows KotevIQ from the outside: the people who use it, the systems it exchanges data
with, and what each party is trusted for. It then opens one PC and shows the parts inside. The
two diagrams are levels 1 and 2 of the [C4 model](https://c4model.com/): system context and
containers.

It describes the tree on 2026-12-24, after
[ADR-0051](../adr/ADR-0051-a-pc-finds-the-creation-by-the-name-a-first-key-grant-gives-and-a-file-it-cannot-read-does-not-hold-a-first-key-back.md).
The layers inside the core are in the [architecture overview](overview.md).

## The people

| Who | What they do | What they hold |
|---|---|---|
| The Authority (key 1) | Has the final say on the bid. Lists the organisation's PCs, removes a PC, approves and submits. | The Authority's PC, which signs the device directory, grants tender keys and orders each tender's events |
| The Bid Manager (key 2) | Runs sectionalising and chases the missing list. Sees the whole tender. | A team PC |
| A department lead (keys 3 and up) | Owns one department's section and publishes its versions. | A team PC |
| A share holder | Types a share of the recovery kit in a ceremony. Any two of the three rebuild the recovery key. | One share, on paper or in a safe |
| The organisation's IT | Runs the shared folder or the hosted Work Pack, turns on disk encryption, locks or wipes a lost PC. | Access to the Work Pack host, which holds no tender content in the clear |
| KotevIQ, the vendor | Ships releases and signs licences. | No key to any Work Pack |

A key holder is a person. A device is that person's PC as the signed directory lists it. The
directory binds each device to one key and one office, and every event is checked against it.

## The system and its neighbours

```mermaid
flowchart LR
    holders(["Key holders"])
    shares(["Share holders<br/>any two of three"])
    it(["The organisation's IT"])

    subgraph org ["The organisation"]
        apc["Authority's PC<br/>sequencer of each tender"]
        tpc["Team PCs<br/>one per key holder"]
        host[("Work Pack host<br/>a shared folder<br/>no tender content in the clear")]
    end

    proc["Alert processors<br/>email, ntfy, SMS"]
    cloud["Mode B model provider<br/>not in a standard build"]
    vendor["KotevIQ, the vendor"]

    holders --> apc
    holders --> tpc
    shares -->|"two shares, typed in a ceremony"| apc
    it -->|"runs"| host
    apc <-->|"sealed events, section files,<br/>key grants, signed directories"| host
    tpc <-->|"the same objects"| host
    tpc -->|"tender title, deadline, days left"| proc
    tpc -->|"an excerpt the user confirmed"| cloud
    vendor -.->|"signed installers"| tpc
    vendor -->|"signed licence files"| tpc
```

A solid line is built and tested. A dotted line is a release channel that has not produced a
signed installer. The hosted API can stand in for the shared folder. `App::open` uses
`HostedTransport` when `settings.json` names `workpack_url`. A first-run `settings.json` names
a private folder on the PC. The person chooses the shared folder in the window, or the operator
sets `workpack_url`.

| Neighbour | What crosses | Form | State today | Boundary in the [threat model](threat-model.md) |
|---|---|---|---|---|
| Work Pack host, as a shared folder | Events, section files, key grants, device directories | Events are sealed and signed. Section files are sealed and named by the hash of their bytes. Key grants are sealed to one device and signed. Directories are signed and not encrypted: they hold device IDs, public keys, roles and status, and no name | Built. The desktop program uses this transport (`crates/kotev-sync/src/folder.rs`) | B5 |
| Work Pack host, as the hosted API | The same objects, in requests the device signs | HTTPS | The server (`services/workpack-api`) and the client (`crates/kotev-sync/src/hosted.rs`) are built and tested together. `kotev-desktop` enables the `hosted` feature. `App::open` uses `HostedTransport` when `settings.json` names `workpack_url` | B5 |
| The operating system's secret store | The store key, the device identity and the own-history record | DPAPI, the login Keychain or the Secret Service | Built. The Linux store runs in CI. The Windows DPAPI round trip runs in the Windows merge-gate job. The macOS Keychain store has never run | B7 |
| The parsing worker, `kotev-worker` | Tender documents in, JSON-RPC replies out | stdio | The core starts the worker when a parse or a Word build needs it | B1, B2 |
| The local model server, `llama-server` | Prompts and model output | 127.0.0.1 with a key for the session | The shell starts Mode A when the binary and the pinned model files are on this PC | B3 |
| Alert processors | Three fields: the tender title, the deadline and the days left (C-12) | Email, ntfy push, SMS | The Authority saves routes on Alerts. Each holder saves their own addresses. A due reminder escalates when a route or an address is missing. A push or SMS reminder that fails every try also emails the Authority | B6 |
| Mode B model provider | One excerpt the user confirmed | HTTPS, with a permit that lives 60 seconds | Not in a standard build. In a build with the feature `mode-b` it is off by default, and the Authority sets the policy on Operations. A confirmed excerpt can leave the PC | B6 |
| The release channel | Installers, updates, model packs | Signed | The release workflows have never run | B8 |
| The licence vendor | Challenge codes and signed licence files | Typed or sent by the client | The enrolment screen installs a signed licence file | B9 |

The [security specification](../security/security-specification.md) lists what stays on the PC
and what the Work Pack host can see.

## Who is trusted for what

Every rule reads data that the party it judges cannot steer. So the useful question about each
party is what the others take from it on trust.

| Party | Trusted for | Not trusted for | Decided in |
|---|---|---|---|
| The pinned Authority key | Which devices exist, under which key and office | Anything a PC has not pinned by a code two people compared | [ADR-0015](../adr/ADR-0015-enrol-a-pc-by-fingerprint.md), [ADR-0016](../adr/ADR-0016-distribute-the-device-directory-through-the-work-pack.md) |
| A tender's sequencer, an Authority device | The order of the tender's events, key rotations and removals | Rewriting what others wrote. A lost one is replaced by a take-over | [ADR-0032](../adr/ADR-0032-fold-a-tender-along-the-sequencers-spine.md), [ADR-0041](../adr/ADR-0041-a-take-over-cuts-back-to-the-kept-event-and-a-sequencer-can-re-anchor.md) |
| The recovery key, rebuilt from two shares | A take-over, a re-anchor, an early deletion and taking the tender keys back | Anything outside the one call that rebuilt it. The app wipes it afterwards | [ADR-0034](../adr/ADR-0034-attest-take-overs-and-early-deletions-with-the-recovery-key.md), [ADR-0043](../adr/ADR-0043-the-app-takes-over-from-the-sequencer-it-sees-and-pulls-before-its-first-write.md) |
| The PC that created a tender | The tender's first key, which the creation commits to, and the confirmation of a deletion after retention, unless that PC ever held the sequencer role in the tender | Later keys, and the order of events | [ADR-0044](../adr/ADR-0044-only-the-creators-pc-confirms-a-retention-shred-a-take-over-names-further-pcs-and-no-key-epoch-is-used-twice.md), [ADR-0048](../adr/ADR-0048-a-granted-key-is-kept-only-when-its-epochs-first-event-commits-to-it-a-team-pc-proposes-the-take-over-and-the-succession-report-is-capped.md) |
| A PC's own clock | When that PC first held an event and first saw a device listed. The take-over proposal and the retention count read these times | Other PCs' events. No event is held back for its time | [ADR-0035](../adr/ADR-0035-a-confirming-pc-counts-retention-from-its-own-policy.md), [ADR-0048](../adr/ADR-0048-a-granted-key-is-kept-only-when-its-epochs-first-event-commits-to-it-a-team-pc-proposes-the-take-over-and-the-succession-report-is-capped.md) |
| The time an event claims, `written_at` | Nothing by itself. The spine events around it bound it | Deciding what a removed or stolen PC keeps | [ADR-0032](../adr/ADR-0032-fold-a-tender-along-the-sequencers-spine.md) |
| The Work Pack host | Keeping objects available | Reading, forging or ordering them. A PC sets aside bytes that no listed device signed, and the PCs that hold the right bytes put them back | [ADR-0014](../adr/ADR-0014-hosted-work-pack-api.md), [ADR-0042](../adr/ADR-0042-a-sync-reads-what-it-needs-repairs-the-folder-and-judges-clocks-by-what-absence-cannot-explain.md), [ADR-0046](../adr/ADR-0046-the-hosted-work-pack-takes-a-key-grant-only-from-a-device-that-may-grant-it-and-a-directory-from-any-member.md), [ADR-0050](../adr/ADR-0050-the-hosted-work-pack-lets-the-pc-a-key-grant-is-sealed-to-set-it-aside.md) |

## Inside one PC

```mermaid
flowchart TB
    subgraph pc ["One key holder's PC"]
        subgraph window ["The KotevIQ window, one process"]
            ui["Interface<br/>React in the web view"]
            gate["Window capability and<br/>isolation hook"]
            core["Core<br/>kotev_desktop::App, plain Rust"]
            tick["WindowTick<br/>a pass, then a 60-second wait"]
        end
        headless["KotevIQ --deliver-due<br/>the same core, run once"]
        db[("kotev.db<br/>encrypted store")]
        lock["kotev.lock<br/>one process per data folder"]
        secrets[("OS secret store")]
    end
    host[("Work Pack host")]

    ui -->|"window commands"| gate
    gate --> core
    tick --> core
    core --> db
    core --> secrets
    core --> lock
    headless --> lock
    core <-->|"push and pull"| host
```

| Part | What it is | Code |
|---|---|---|
| Interface | React 19 in the web view. It holds no tender data of its own and calls the window commands | `apps/desktop/src` |
| Window capability and isolation hook | Tauri grants each window the commands in its permission set and nothing else. The isolation hook checks the shape of each command's arguments, and a message that fails is renamed to a command that does not exist. `scripts/check-capabilities.mjs` checks that the permission sets, the shell handler and the isolation hook name the same commands | `apps/desktop/src-tauri/capabilities/main.json`, `apps/desktop/isolation/index.js`, `scripts/check-capabilities.mjs` |
| Core | One `App` per PC. It owns the store, the device identity, the directory of pinned keys, the Work Pack service and the sync adapter | `apps/desktop/src-tauri/src/app.rs` |
| `WindowTick` | A thread that runs one pass when the window opens, then waits 60 seconds after each pass before the next. A pass is a sync, the due reminders, and heritage indexing unless the battery is discharging or the user was active in the last 30 seconds | `apps/desktop/src-tauri/src/reminders.rs` |
| Headless run | The same pass, once, for while the window is closed. It exits with code 75 when the window holds the data folder | `apps/desktop/src-tauri/src/reminders.rs` |
| Store | One SQLCipher file. It holds the events, the read models, the content keys, the pinned Authority key, the section files and the audit log | `crates/kotev-store`, [data model](data-model.md) |
| OS secret store | Holds the key that opens the store, and this PC's device identity | `apps/desktop/src-tauri/src/secrets.rs` |

The core is plain Rust. Only the window around it needs Tauri, behind the cargo feature `shell`,
so the whole product runs in tests on a machine that cannot build a web view
([ADR-0023](../adr/ADR-0023-desktop-composition-root-is-plain-rust-with-tauri-behind-a-feature.md)).

## Where to read next

- [Setup](setup.md): the processes, the files in the data folder and the layout of a Work Pack.
- [Flows](flows.md): how an event, a key and a tender move through these parts.
- [Sequences](sequences.md): who calls whom, in order, for each operation.
- [Traceability](traceability.md): from a subject to its decisions, its code and its tests.
