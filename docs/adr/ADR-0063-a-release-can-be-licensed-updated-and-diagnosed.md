---
status: accepted
date: 2026-12-26
decision-makers: engineering lead (an AI agent), requested by the repository owner, who has not reviewed this record.
---

# A release can be licensed, updated and diagnosed

## Context and Problem Statement

A review of the system for production found that a release, built as the workflow stood, would not have
worked at a customer's site:

- **No licence could pass.** The vendor's public key was read from an environment variable on the
  customer's PC, which nobody sets. No tool existed to issue a licence, although comments named one.
- **The package limit was a text file.** Writing `extended` in it allowed seven people.
- **No update could arrive.** The updater was in the app, and nothing called it. Whoever controls the
  update server could also have offered an old signed installer as a new version.
- **A failure left no trace.** An app with a window has no terminal, so its messages went nowhere.
- **The installer had no window.** The workflow built the app without its `shell` feature.
- **The window waited for the model.** With a local model installed, the app read and loaded all of it
  before it drew anything: 66 seconds on the development PC.

## Decision Outcome

1. **A release carries the vendor's public key**, from `KOTEV_LICENCE_VENDOR_PUBKEY` at build time. An
   optimised build of the window fails without it. Only a debug build reads the variable at run time.
2. **`kotev-licence` is the vendor's tool.** It makes the key and issues licences. It is in no installer.
3. **The Authority sees the licence on the Organisation screen**: where it stands, its last day, the code
   for the vendor, and a reason for each refusal. An ended licence locks nobody out of their tenders.
   Directory signing reads the package from the signed licence in the encrypted store.
4. **The window asks for updates when it opens and once a day.** It shows a line on every screen and
   installs only when the person asks. The signature must name the version (`requireSignedVersion`), and
   the installer must come over HTTPS. A build with no update address asks no server and says so.
5. **The app keeps a diagnostic log on the PC.** Two files of at most 256 KiB hold times, events, command
   names, error codes and versions. The type of an event has no field for free text, so tender text, file
   names and people cannot enter it. A panic leaves its place in the code and not its message. The person
   reads and copies the log under **This PC**. Nothing sends it.
6. **The window opens first, and the models load behind it.** Text read before the model is ready is
   searched by its words, and gets its vectors on a later pass.
7. **`tauri.conf.json` turns on the `shell` feature**, so every `tauri build` holds the window.

### Considered and not chosen

- **Install updates without asking.** The installer closes the app, and a tender team works to a deadline.
- **Send crash reports to a server.** The product promises that nothing leaves the PC without a person's
  act.
- **Stop the app when a licence ends.** It would lock a team out of a live tender.

### Consequences

- Good: a customer can be licensed and updated, and can say what failed, with no terminal.
- Bad: the vendor must keep two private keys safe for years. If the update key is lost, every customer
  installs the next version by hand.
- Bad: a licence cannot be revoked before its last day.
- Not proven: no release has been built or installed, and no update has been served to a real app. The
  release needs keys and a certificate that only the owner can provide
  ([how to publish a release](../runbooks/publish-a-release.md)).
