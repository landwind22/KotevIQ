# Security specification

This is the written security specification that the KotevIQ plan places in client agreements
and shares with clients' IT auditors on request. It states the encryption standard, where keys
are generated and stored, what leaves the PC, which third parties process data, and where data
resides.

**Status: draft of 2026-11-27.** It describes the system as designed and, where noted, as built.
No release has shipped. The [open items](#open-items) at the end are not decided and must be
settled before this document goes into an agreement.

## The privacy commitment

KotevIQ uses exactly this wording, and no other claim about data transfer:

> Your files and search index never leave your PC. Only what you choose to publish goes to your
> organisation's Work Pack, encrypted so that KotevIQ cannot read it.

KotevIQ never claims "zero file transfer" and never says "KotevIQ keeps no copy". An interface
test fails if either phrase appears in the app's text.

## What stays on the PC and what leaves it

| Data | Where it goes | Readable by |
|---|---|---|
| The key holder's own files | Nowhere, apart from a passage that a Bid Manager offers (next rows). The app reads only folders the user selects, read-only. | The OS user |
| The Proven Set that a key holder hands over | One signed file in the shared folder, encrypted on the PC first. It holds the names of the files and the notes on them, never the files. | Every active PC of the organisation. Not the host, not KotevIQ. |
| The search index (text chunks, embeddings) | Nowhere. It is never synced, and an offered passage is a copy of one chunk. | The OS user, through the app |
| A passage that the Bid Manager offers for a requirement (FR-110) | One signed file for each tender in the shared folder, encrypted on the PC first. The Bid Manager sends each passage by hand, with the name of its file and never the file itself. | The Bid Manager and the Authority. Not a lead, not the host, not KotevIQ. |
| Unpublished section drafts | Nowhere. A section is private until its owner marks it publishable (FR-86). This PC keeps each version, sealed and decrypted, in its encrypted local store, never in a plain file. | The section owner |
| Published section versions and Work Pack events | The organisation's Work Pack host, encrypted on the PC first | Key holders whose devices hold the tender key. Not the host, not KotevIQ. |
| Deadline reminders | The organisation's email account, its ntfy push server, and an SMS gateway if enabled | Those processors. The message holds only the tender title, the deadline and the days remaining (C-12). |
| Mode B excerpts | A cloud model provider, only if Mode B is enabled | That provider. Off by default. See [Mode B](#mode-b). |
| Licence activation | KotevIQ, as a challenge code typed or sent by the client | KotevIQ sees the key ID and a hash of the device ID only |
| Update checks and pack downloads | The update server the client's IT chooses | That server sees the request, not client data |

### What the Work Pack host can see

The host stores immutable files. Each event file's name is built from its event ID, and each
section file's name from its version ID. In the clear, outside the encryption, an event carries
only its event ID, Work Pack ID, key epoch, device ID, sequence number and hybrid logical clock
(`EventMeta`). The sequence number is the device's count of its own events in the Work Pack.
The signature covers all six fields, and they are also the associated data of the encryption,
so a ciphertext does not decrypt under any other value of them. The host can also see each
file's size and the time it was written. It cannot see tender names, document text, file names
from key holders' PCs, prices or people.

The device directory is signed and not encrypted, because a PC must check it before it holds any
key. The host can read it: the organisation's ID, the directory's serial, the public half of the
recovery key, and for each device its ID, its two public keys, its licence key ID, its role and
whether it is active. So the host learns how many PCs the organisation has and which roles they
hold. The directory holds no name of a person or a tender. A key grant carries in the clear its
Work Pack, its epoch, the device it is sealed to and the device that granted it.

## Encryption standard

| Use | Algorithm | Notes |
|---|---|---|
| Work Pack events and section files | XChaCha20-Poly1305 (AEAD), one content key per tender and key epoch | Each object is bound to its Work Pack and epoch as associated data |
| Event signatures | Ed25519, one signing key per registered device | Every PC checks each event against the devices of the Authority's signed directory before applying it |
| Sharing a content key with a device | HPKE base mode (RFC 9180): DHKEM(X25519, HKDF-SHA256), HKDF-SHA256, ChaCha20-Poly1305. The sealed key travels in a key grant signed by the granting device with Ed25519. | [ADR-0013](../adr/ADR-0013-key-hierarchy-and-key-delivery.md). The Work Pack, the epoch and the recipient are bound into the key schedule. |
| The device directory | Ed25519 signature by the Authority's device over every field, with a serial that only grows | Each PC pins the Authority's key by a code two people compare ([ADR-0015](../adr/ADR-0015-enrol-a-pc-by-fingerprint.md)) and takes new directories from the Work Pack ([ADR-0016](../adr/ADR-0016-distribute-the-device-directory-through-the-work-pack.md)) |
| The recovery kit | Shamir's scheme over GF(256), two shares of three | The rebuilt key is checked against a stored fingerprint |
| Fingerprints | SHA-256 | Section-file fingerprints cover the ciphertext, so they reveal nothing about the draft |
| The local store | SQLCipher 4.20 on SQLite 3.54.1, AES-256, with a 32-byte random key | See the [data model](../architecture/data-model.md) |
| The audit log | A SHA-256 hash chain over every entry (C-14) | Any edit breaks the chain |
| Licences | Ed25519 signature by KotevIQ, bound to one key ID and one device hash | Checked offline, with the public key built into the release |
| Updates | Ed25519 (minisign) signature by the release key over the installer and its version | An update whose signature does not name the announced version is refused |
| Recovery kit | Shamir secret sharing, two of three shares | Printed, held by people the client chooses |

The Rust implementations are the RustCrypto crates `chacha20poly1305` 0.11, `x25519-dalek` 3.0
and `ed25519-dalek` 3.0, `sha2` 0.11, and `vsss-rs` 6.0.1 for Shamir sharing. Versions are fixed
in `Cargo.lock`. [ADR-0002](../adr/ADR-0002-technology-stack-and-versions.md) records the audit
status of each: no open RustSec advisories on 2026-11-26, and the audit coverage of `vsss-rs`
6.0.1 is unverified.

## Where keys are generated and stored

| Key | Generated | Stored | Who can use it |
|---|---|---|---|
| Device signing key (Ed25519) and key-agreement key (X25519) | On the PC, from the operating system's random source | The OS keystore of that user on that PC (Windows Credential Manager with DPAPI; macOS Keychain) | That PC only |
| Tender content key | On the PC of the key holder who creates the tender, or on the Authority's PC when it rotates the epoch | Granted to each active device and to the recovery slot. The creator's PC or the Authority's PC grants the key of epoch 1. The Authority's PC grants a later epoch's key to every slot. Any other active PC grants a later key to one slot only, the Authority's PC's own, so a new Authority PC gets the key when its recovery grant is gone ([ADR-0053](../adr/ADR-0053-a-take-over-settles-a-contested-key-epoch-any-pc-grants-a-later-key-to-the-authoritys-pc-and-every-holder-puts-the-creation-back.md)). A PC refuses a key from anyone else and reports it. The hosted Work Pack stores a later key's grant from the Authority's device only, and takes the creator's grant of epoch 1 only until the creation event is stored ([ADR-0046](../adr/ADR-0046-the-hosted-work-pack-takes-a-key-grant-only-from-a-device-that-may-grant-it-and-a-directory-from-any-member.md)). Each PC keeps its copy in the `content_key` table of its encrypted local store. | Devices that were active in the signed directory when that epoch's key was granted |
| Local store key | On the PC | The OS keystore | That OS user on that PC |
| Organisation recovery key | On the Authority's PC during set-up | Split into three printed shares. Not stored whole anywhere. Its public half is listed in the signed directory, so any PC can grant a tender key to it. | Any two share holders together |
| Licence signing key | By KotevIQ, with `kotev-licence new-key` | A file on an offline KotevIQ machine ([runbook](../runbooks/issue-a-licence.md)) | KotevIQ. It signs licences, and it cannot decrypt anything. |
| Update signing key and release signing key | By KotevIQ | A CI secret or a key service, separate from the Authenticode certificate | KotevIQ's release process |

KotevIQ never generates, receives or stores an organisation's device keys, content keys, store
key or recovery key. That is what makes "encrypted so that KotevIQ cannot read it" true.

## Devices, keys and revocation

- An organisation has at most 5 keys (Core package) or 7 keys (Extended package) at once (C-01).
  The Authority's client refuses to sign a device directory with more active devices than the
  package has keys. A directory does not name its package, so every other PC refuses a
  directory with more than seven active devices
  ([ADR-0024](../adr/ADR-0024-harden-the-event-fold-against-a-modified-client.md)).
- Each key belongs to one person and is active on one PC (C-02).
- Only the Authority key confirms deadlines, decides suggestions, approves, waives missing items,
  and revokes or reassigns keys (C-10).
- Only the Bid Manager or the Authority may supersede or withdraw a requirement, and only for an
  addendum document. Any key holder may add a document and extract new requirements (FR-01).
- Any key holder may create a tender. Every event, Work Pack and section version is named by the
  SHA-256 hash of what it names, and a Work Pack's name is its creation event's name. So a second,
  different creation event names another Work Pack, and no key holder can write a creation event
  for a tender that exists. Every PC and the host check each name
  ([ADR-0030](../adr/ADR-0030-name-every-event-work-pack-and-version-by-its-hash.md)).
- A role belongs to a key, and a key's directory entry never changes. A person who changes role
  is moved to the new role's key
  ([runbook](../runbooks/change-a-key-holders-role.md)).
- A PC trusts one Authority key. Its key holder pins that key by comparing a short code with
  the Authority, and replacing a pinned key is written to the audit log
  ([runbook](../runbooks/enrol-a-pc.md)).
- Revoking or reassigning a key rotates the tender keys. The removed PC is granted no key for
  the new epoch, so it cannot read anything published after the next sync. It keeps exactly the
  events the rotation had seen, and every PC counts each of its later events for nothing,
  whatever time it claims. Until a tender is rotated, the removed PC can still write to it
  ([runbook](../runbooks/lost-or-departed-laptop.md)).
- A PC that leaves keeps the keys it was granted. There is no forward secrecy
  ([ADR-0013](../adr/ADR-0013-key-hierarchy-and-key-delivery.md)).
- If the Authority's PC is lost, two shares of the recovery kit give back every tender key on a
  new PC ([runbook](../runbooks/replace-the-authority-pc.md)). Until the new PC has rotated a
  tender, the lost PC can still write and rotate in it as the Authority. That rotation closes
  the window for everything written after it. Taking over the Authority role from a lost or
  stolen PC, and deleting a tender before its retention period ends, each need two shares of the
  recovery kit, so no single PC can do either. The recovery key attests the take-over or the
  deletion, and every PC checks that attestation against the recovery key the directory lists.
  A directory changes the listed recovery key only when the current kit attests that change,
  so a thief with only the Authority PC cannot list a kit of its own. Two holders of the
  current kit can replace an exposed kit on the Operations screen
  ([ADR-0031](../adr/ADR-0031-owner-decisions-recovery-early-deletion-roles-and-names.md),
  [ADR-0034](../adr/ADR-0034-attest-take-overs-and-early-deletions-with-the-recovery-key.md),
  [runbook](../runbooks/replace-the-authority-pc.md)).
- A PC keeps a granted key only when the event that starts the key's epoch commits to it, and
  it keeps a key that it holds. The thief with the lost PC can write a second rotation for a key
  epoch on a fork. Until a take-over cuts the fork, a PC with no key of that epoch keeps none.
  The new PC seals its take-over under a key only when the rotation that the take-over leaves in
  force commits to that key, and with no such key it writes nothing. Open: on the hosted Work
  Pack a team PC cannot grant a later key to a new Authority PC, and after a hand-over by the
  thief to a PC that it listed, the take-over must keep the event before the fork. A take-over
  that keeps the event before the fork leaves the new PC unable to open what a team PC seals
  under the cut epoch before it syncs the take-over, and its fold then leaves the team's later
  events waiting. So does a new PC that took the thief's key while the honest rotation was
  missing from the folder
  ([ADR-0048](../adr/ADR-0048-a-granted-key-is-kept-only-when-its-epochs-first-event-commits-to-it-a-team-pc-proposes-the-take-over-and-the-succession-report-is-capped.md),
  [ADR-0053](../adr/ADR-0053-a-take-over-settles-a-contested-key-epoch-any-pc-grants-a-later-key-to-the-authoritys-pc-and-every-holder-puts-the-creation-back.md)).
- Destroying a tender's content keys makes its Work Pack unreadable (crypto-shredding, C-15).
  Each PC also removes the tender. Once none of its events waits in the outbox, one store
  transaction deletes its events, outbox rows, read models, content keys and section files,
  and leaves a tombstone of the Work Pack ID, the tender ID and the shred time. The PC that
  writes the shred keeps the tender until that event is uploaded, because it is sealed under
  the tender's key. After a shred no page of the store file holds the tender's title, a
  requirement quote, a draft or a key, and the store empties its write-ahead log. Disk blocks
  the file system freed, and earlier backups of the store file, are outside that guarantee.

## How every PC reaches the same tender

Each PC folds a tender's events into its state with one function (`Fold::of`), and the result
depends only on the set of events it holds, never on the order they arrived in or on any clock
([ADR-0032](../adr/ADR-0032-fold-a-tender-along-the-sequencers-spine.md)). A key holder with a
modified client can sign any content, so the rules read only data the party they judge cannot
steer:

1. **Names.** Every event is named by the hash of its content, so one name holds one content
   (ADR-0030).
2. **The sequencer.** One Authority PC per tender orders events. Its own chain of events is the
   spine. Each spine event closes a batch and lists that batch's events in the order they apply.
   No other PC can change a closed batch. Every act the specification gives the Authority counts
   only from the sequencer.
3. **Removal.** A PC removed by a rotation keeps exactly the events that rotation had seen, refused
   or applied, and every later event of it counts for nothing, whatever time it claims.
4. **Waiting.** An event waits only while an event it names is missing.
5. **Tender rules.** Each event is applied or refused by the rules that judge a local command, so a
   PC cannot accept locally what its peers would refuse.
6. **Time.** An event's time is its own claim, bounded by the spine events around it, so one
   event's claim never moves another's.

A verdict is Final once a spine event has closed its batch, and Provisional before. A wrong clock
never holds another PC's event back. Each PC raises alert N-19 when the other PCs' recent events
suggest its own clock, or the sequencer's, is wrong. Alert N-17 tells the Authority when a removed
PC keeps writing or the fold reports a fork or a conflict. Only the PC that created a tender
confirms its retention shred, because a stolen Authority PC can list a PC under any key but cannot
change the creation (ADR-0044). It confirms only after a sync, and only when its own clock is past
the retention period counted from when it first held the close. After every start, each PC pulls
a tender before its first write there when the Work Pack folder can be reached, and the
sequencer's PC does not write there until it has.

Deadlines and dates depend on time zones. Every PC parses a zone name, and computes a date, from
the zone database bundled with the app, never from the operating system's. So two PCs judge one
event alike.

## Third-party processors

| Processor | Data it receives | Chosen by | Status |
|---|---|---|---|
| The organisation's email account (SMTP) | Tender title, deadline, days remaining, and the recipient's address | The client | Built. Microsoft Graph and the Gmail API have no client in the tree |
| An ntfy push server | The same three fields | The client, self-hosted | Built. A tick stages future copies with a sequence ID, and a moved deadline withdraws them |
| SMS through an Android phone with a local SIM, a USB modem on the Authority PC, and the mobile operator | The same three fields and the recipient's number | The client | Off until switched on. A saved Android gateway opens route A. A saved modem port opens route B |
| A paid SMS aggregator | The same three fields and the number | The client | Not offered unless volume needs it |
| The Work Pack host: a shared folder service (Phase 2) or a hosted Work Pack (Phase 3) | Ciphertext and the metadata listed above | The client | Phase 2 shared folder built. Phase 3 hosted API built. The desktop uses the hosted API when `settings.json` names `workpack_url` |
| A Mode B cloud model provider | Previewed, redacted excerpts | The client, after counsel's opinion | No provider approved |
| KotevIQ (licensing) | Key ID and device hash | n/a | Built |

## Mode B

No standard build contains Mode B. The cloud client is left out when the app is compiled, every command
of it is refused, and the window shows no sign of it
(`c_13_a_standard_build_has_no_mode_b_and_nothing_turns_it_on`). The rest of this section describes a
build made with the feature `mode-b`, which needs the decision in
[ADR-0022](../adr/ADR-0022-adopt-the-defaults-for-the-nine-founder-decisions.md) first.

Mode B sends excerpts to a cloud model. It is off by default, and an organisation can lock its
installation to Mode A (FR-71). A send needs all of these (C-13): the lock is off, the provider's
no-retention and no-training contract has been checked, no excerpt carries a "never send" tag,
the redaction step passed, and the user confirmed the preview. Personal and Confidential labels
block Mode B. Only a hash of each excerpt is logged.

The code holds these further rules (ADR-0028):

- A permit covers one excerpt, by its hash, and one provider record: its name, address, model
  and the date its contract was checked. The client is built from that record, so a send goes
  only to the address the contract names.
- A permit lives 60 seconds and is spent by one send.
- Beside the excerpt, a request carries only text that is fixed when the product is built. A
  system prompt or schema made at run time does not compile.
- The send-log row is written before the request leaves. If the row cannot be written, nothing
  is sent.

## Data residency

There are no links between PCs and none across borders: PCs share only through one Work Pack per
tender. The hosted Work Pack sits in a region the client chooses. Any flow abroad, including a
Mode B provider or a hosting region outside the client's country, needs counsel's sign-off and is
listed in the client's copy of this document.

## Data classification and retention

| Label | Examples | Effect |
|---|---|---|
| Public | The Reference Library | Labelled "external" with its source, jurisdiction and date |
| Internal | Working notes | Mode B allowed after preview |
| Confidential | Bids, prices, client names | Blocks Mode B, triggers redaction |
| Personal | CVs, IDs, directors' details | Blocks Mode B, triggers redaction |

- The Work Pack is destroyed a set number of days after the tender closes, by destroying its
  content keys, and the copies of them that are sealed in the Work Pack for each PC and for the recovery kit
  ([ADR-0086](../adr/ADR-0086-a-deletion-takes-the-sealed-keys-out-of-the-work-pack-too.md)). Backups and the version
  history of a shared folder are outside the app's reach. Each PC then removes the tender and keeps only a tombstone of its identifiers
  and the shred time. The number of days is an [open item](#open-items). The app warns for a week and
  then does this by itself
  ([ADR-0066](../adr/ADR-0066-the-authoritys-pc-asks-for-a-due-deletion-by-itself-after-a-week-of-warning.md)).
  A tender that the Authority's own PC opened goes only with two shares of the recovery kit.
- The Success Log is kept at least 5 years. The audit log is kept as long as the Success Log.
- The local index holds the text of the files that the chosen folders show now. A folder that is taken off the list or
  left out loses its text at once, except for files that another folder on the list still allows. A file that was
  deleted loses it with the next run that reads the whole folder. A folder that cannot be reached, or a run that ends
  early, leaves the text for a later run. A changed file with nothing to find in it loses the old text with the next
  run, and one that the reader cannot open loses it at the third try
  ([ADR-0084](../adr/ADR-0084-the-index-holds-only-what-the-allowed-files-show-now.md)). A wipe removes all of it.

## Logging

Logs carry identifiers, never tender content, file names or paths. Errors carry a kind and a
fixed message. The repository enforces this with workspace lints and Opengrep rules
(`.opengrep/rules/logging.yaml`).

The app keeps a diagnostic log in its data folder, in two files of at most 256 KiB each. A line holds
a time and words fixed when the app was built: an event, a command name, an error code, a version. It
stays on the PC until the person copies it from **This PC** at the foot of the window
([ADR-0063](../adr/ADR-0063-a-release-can-be-licensed-updated-and-diagnosed.md)).

## Standards

- OWASP ASVS 5.0.0 Level 2 is the verification target for the app and the hosted API. No
  assessment has been done.
- The controls align with ISO/IEC 27001:2022. KotevIQ is not certified.
- Threats and controls are listed in the [threat model](../architecture/threat-model.md).

## Open items

These are not decided. Each needs the named owner before this document goes into an agreement.

1. **Retention after close.** The code's default of 90 days is a placeholder (ADR-0009, item e), and the
   app deletes by it. A close fixes the date, so decide before the first real tender is closed.
   Owner: the founders.
2. **Pilot countries and their data protection law.** No country is fixed. The choice is an
   entry condition for Phase 3. Until then this document plans against Nigeria's NDPA 2023 and
   its GAID directive as a reference, which is an assumption and not a market decision
   (ADR-0022, decision 9). Owner: the CEO.
3. **Mode B provider and region.** None approved, and Mode B is not offered in the pilot: pilot
   builds are compiled without it. Offering it needs counsel's written opinion for each pilot
   country and a verified no-retention contract (ADR-0022, decision 6). Owner: the CEO with
   counsel.
4. **Audit status of the key-wrapping and secret-sharing crates.** ADR-0013 records the
   constructions. Neither `hpke` nor `vsss-rs` states a paid audit of the release in use.
   Owner: the technical founders.
5. **Who holds the recovery kit** if the Authority leaves or loses their PC. Each client decides.
   KotevIQ's default guidance: three different people in three different places (the Authority,
   a second senior person, and a sealed copy in the organisation's safe or with its lawyer), never
   two shares with one person or in one place, and a yearly check that two holders can be reached
   within one working day ([runbook](../runbooks/recover-with-the-recovery-kit.md)). The guidance
   matters more now: two holders are needed to replace a lost Authority PC and to delete a tender
   early (ADR-0031). Owner: each client.
6. **Disk-encryption check, app lock and the outgoing-traffic test.** Built. The app lock and
   the disk-encryption posture are covered by
   `fr_74_app_lock_and_fr_101_disk_encryption_posture_work_end_to_end`. The outgoing-traffic
   test is `privacy_nfr_the_watch_sees_a_socket_that_leaves_this_pc` and
   `privacy_nfr_a_local_tender_walk_opens_no_non_loopback_socket`.
7. **Support period for security fixes.** See the [disclosure policy](disclosure-policy.md).
