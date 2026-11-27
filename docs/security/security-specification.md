# Security specification

This is the written security specification that the KotevIQ plan places in client agreements
and shares with clients' IT auditors on request. It states the encryption standard, where keys
are generated and stored, what leaves the PC, which third parties process data, and where data
resides.

**Status: draft of 2026-11-26.** It describes the system as designed and, where noted, as built.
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
| The key holder's own files | Nowhere. The app reads only folders the user selects, read-only. | The OS user |
| The search index (text chunks, embeddings) | Nowhere. It is never synced. | The OS user, through the app |
| Unpublished section drafts | Nowhere. A section is private until its owner marks it publishable (FR-86). | The section owner |
| Published section versions and Work Pack events | The organisation's Work Pack host, encrypted on the PC first | Key holders whose devices hold the tender key. Not the host, not KotevIQ. |
| Deadline reminders | The organisation's email account, its ntfy push server, and an SMS gateway if enabled | Those processors. The message holds only the tender title, the deadline and the days remaining (C-12). |
| Mode B excerpts | A cloud model provider, only if Mode B is enabled | That provider. Off by default. See [Mode B](#mode-b). |
| Licence activation | KotevIQ, as a challenge code typed or sent by the client | KotevIQ sees the key ID and a hash of the device ID only |
| Update checks and pack downloads | The update server the client's IT chooses | That server sees the request, not client data |

### What the Work Pack host can see

The host stores immutable files. Each event file's name is built from its event ID, and each
section file's name from its version ID. In the clear, outside the encryption, an event carries
only its event ID, Work Pack ID, key epoch, device ID and hybrid logical clock (`EventMeta`).
The host can also see each file's size and the time it was written. It cannot see tender names,
document text, file names from key holders' PCs, prices or people.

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
| Licences | Ed25519 signature by KotevIQ, bound to one key ID and one device hash | Checked offline |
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
| Tender content key | On the PC of the key holder who creates the tender, or on the Authority's PC when it rotates the epoch | Granted to each active device and to the recovery slot. Each PC keeps its copy in the `content_key` table of its encrypted local store. | Devices that were active in the signed directory when that epoch's key was granted |
| Local store key | On the PC | The OS keystore | That OS user on that PC |
| Organisation recovery key | On the Authority's PC during set-up | Split into three printed shares. Not stored whole anywhere. Its public half is listed in the signed directory, so any PC can grant a tender key to it. | Any two share holders together |
| Licence signing key | By KotevIQ | KotevIQ's signing service | KotevIQ. It signs licences, and it cannot decrypt anything. |
| Update signing key and release signing key | By KotevIQ | A CI secret or a key service, separate from the Authenticode certificate | KotevIQ's release process |

KotevIQ never generates, receives or stores an organisation's device keys, content keys, store
key or recovery key. That is what makes "encrypted so that KotevIQ cannot read it" true.

## Devices, keys and revocation

- An organisation has at most 5 keys (Core package) or 7 keys (Extended package) at once (C-01).
- Each key belongs to one person and is active on one PC (C-02).
- Only the Authority key confirms deadlines, decides suggestions, approves, waives missing items,
  and revokes or reassigns keys (C-10).
- A PC trusts one Authority key. Its key holder pins that key by comparing a short code with
  the Authority, and replacing a pinned key is written to the audit log
  ([runbook](../runbooks/enrol-a-pc.md)).
- Revoking or reassigning a key rotates the tender keys. The removed PC is granted no key for
  the new epoch, so it cannot read anything published after the next sync. The rotation names
  the PC, and every PC refuses what it writes afterwards. What it wrote before stays in the
  tender ([runbook](../runbooks/lost-or-departed-laptop.md)).
- A PC that leaves keeps the keys it was granted. There is no forward secrecy
  ([ADR-0013](../adr/ADR-0013-key-hierarchy-and-key-delivery.md)).
- If the Authority's PC is lost, two shares of the recovery kit give back every tender key on a
  new PC ([runbook](../runbooks/replace-the-authority-pc.md)).
- Destroying a tender's content keys makes its Work Pack unreadable (crypto-shredding, C-15).
  After a shred no page of the store file and no frame of its write-ahead log holds the key.
  Disk blocks the file system freed, and earlier backups of the store file, are outside that
  guarantee.

## Third-party processors

| Processor | Data it receives | Chosen by | Status |
|---|---|---|---|
| The organisation's email account (SMTP, Microsoft Graph or the Gmail API) | Tender title, deadline, days remaining, and the recipient's address | The client | Designed |
| An ntfy push server | The same three fields | The client, self-hosted | Designed |
| SMS through an Android phone with a local SIM, and the mobile operator | The same three fields and the recipient's number | The client | Off until switched on |
| A paid SMS aggregator | The same three fields and the number | The client | Not offered unless volume needs it |
| The Work Pack host: a shared folder service (Phase 2) or a hosted Work Pack (Phase 3) | Ciphertext and the metadata listed above | The client | Phase 2 designed; Phase 3 not built |
| A Mode B cloud model provider | Previewed, redacted excerpts | The client, after counsel's opinion | No provider approved |
| KotevIQ (licensing) | Key ID and device hash | n/a | Built |

## Mode B

Mode B sends excerpts to a cloud model. It is off by default, and an organisation can lock its
installation to Mode A (FR-71). A send needs all of these (C-13): the lock is off, the provider's
no-retention and no-training contract has been checked, no excerpt carries a "never send" tag,
the redaction step passed, and the user confirmed the preview. Personal and Confidential labels
block Mode B. Only a hash of each excerpt is logged.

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
  content keys. The number is an [open item](#open-items).
- The Success Log is kept at least 5 years. The audit log is kept as long as the Success Log.
- The local index lasts until its folder is removed from the app.

## Logging

Logs carry identifiers, never tender content, file names or paths. Errors carry a kind and a
fixed message. The repository enforces this with workspace lints and Opengrep rules
(`.opengrep/rules/logging.yaml`).

## Standards

- OWASP ASVS 5.0.0 Level 2 is the verification target for the app and the hosted API. No
  assessment has been done.
- The controls align with ISO/IEC 27001:2022. KotevIQ is not certified.
- Threats and controls are listed in the [threat model](../architecture/threat-model.md).

## Open items

These are not decided. Each needs the named owner before this document goes into an agreement.

1. **Retention after close.** The code's default of 90 days is a placeholder (ADR-0009, item e).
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
5. **Who holds the recovery kit** if the Authority leaves or loses their PC. The specification
   lists this as an open question. Owner: each client, with guidance from KotevIQ.
6. **Disk-encryption check, app lock and the outgoing-traffic test.** Designed, not built.
7. **Support period for security fixes.** See the [disclosure policy](disclosure-policy.md).
