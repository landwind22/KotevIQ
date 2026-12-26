---
status: accepted
date: 2026-12-26
decision-makers: engineering lead (an AI agent), requested by the repository owner, who has not reviewed this record.
---

# The first Authority starts the organisation in the app, and the Work Pack folder is chosen in the window

## Context and Problem Statement

A readiness review on 26 December 2026 followed a new customer from the installer to the first tender
and found that the path did not exist:

- **Nobody could become the first Authority.** A PC that is not enrolled offered two ways in: pin an
  Authority that exists, or replace one that was lost. The recovery key, the first directory and the
  first pin were made only in test code.
- **An Authority with no open tender was stuck.** Adding a person, renaming one, revoking a key and
  starting a tender were on the Operations screen, which belongs to a tender. With none, the window
  offered only a field for a Work Pack ID.
- **The shared folder was set by editing `settings.json`.** Until then a PC keeps Work Packs in a private
  folder, and nothing on screen said that no colleague could see them.
- **Adding a PC asked for a key ID**, a UUID that no screen shows a new customer.

## Decision Outcome

1. **A PC that belongs to no organisation asks what to do**: join one, start one, or replace a lost
   Authority PC. Joining stays the first choice, because most PCs join.
2. **The recovery kit comes before the organisation.** The app makes the recovery key, shows its three
   shares, and asks for two of them typed from the paper. Only then does it sign the first directory and
   pin its own key. A kit that was never printed or cannot be read is found while nothing depends on it.
   The recovery key's public half stays in memory until then, and the shares are never written to disk.
   When the app closes first, the kit is worthless and the person makes another.
3. **A PC that has pinned an Authority never starts an organisation.** The core refuses, whatever the
   window asks.
4. **The Work Pack folder is chosen in the operating system's own folder dialog.** The core refuses a
   folder it cannot write to and one inside its data folder. It copies the signed files the new folder
   lacks (key ring, revoked keys, alert addresses, standby PC, reminder attempts) and nothing else that
   lies in the old one. The status switch is not signed, so the Authority's PC writes it from its own
   store. It then saves `settings.json`, and uses the new folder at once. The window
   learns the folder's name, never its path (C-19). A PC on the hosted service cannot change it here.
5. **What belongs to the organisation has its own screen.** Organisation lists the tenders, the people
   and their PCs, and where Work Packs are kept. The Authority and the Bid Manager can open it with no
   tender. The people list is for the Authority only.
6. **People are named, and the core makes the key ID.** Adding a PC asks whose it is. For someone new the
   core makes the key and requires a name that no live holder has. For someone listed the new PC takes
   the place of the old one, as before.
7. **The code of a new PC covers its ID and both its keys**, and a PC refuses a directory that lists its
   ID with any key that is not its own. Before this, the code covered the signing key only. Someone who
   could change the pasted text could swap the agreement key, the codes would still match, and that
   person would receive every tender key meant for the new PC. This changes the code that
   [ADR-0039](ADR-0039-enrol-a-new-pc-from-the-app.md) describes. The Authority's own code is unchanged,
   because the directory it checks is signed.

### Consequences

- Good: `apps/desktop/src-tauri/tests/first_day.rs` walks the whole path through the app's own functions:
  kit, organisation, folder, second person, first tender, and that person reading it.
- Good: the Operations screen loses three panels that did not belong to its tender.
- Bad: the first pin rests on the person at the keyboard. No code is compared, because there is nobody to
  compare it with. The first colleague who joins compares the Authority's code, as every later one does
  ([ADR-0015](ADR-0015-enrol-a-pc-by-fingerprint.md)).
- Bad: a tender started before the folder was chosen stays in the private folder until its next sync
  writes it to the new one. The home screen puts the folder first for this reason.
- Who owns each section of a new tender is decided in
  [ADR-0062](ADR-0062-a-person-chooses-who-owns-each-section-and-a-section-moves-with-its-work.md).

## Considered Options

- **A set-up tool for KotevIQ staff.** Rejected: the vendor would handle the recovery shares, which the
  trust model rules out.
- **Show the kit after the organisation exists**, as the kit change does. Rejected for the first kit: a
  person who closes the window then has an organisation that cannot be recovered, and nothing says so.
- **Ask for the folder's path in a text field.** Rejected: a path typed in the window passes through it
  (C-19).
