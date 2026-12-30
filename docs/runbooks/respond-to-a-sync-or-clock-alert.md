# How to respond to a sync alert or a clock alert

Use this guide when a PC shows alert N-17 (something synced was refused, or the Work Pack is out
of reach) or alert N-19 (a clock looks wrong). The goal is that every PC reads every tender
again, and that a wrong clock is set right before it moves a date.

The key holder of the PC that shows the alert starts. Some steps need the Authority's PC.

**Status.** The checks are built and tested in the crates (ADR-0042). The desktop app raises both
alerts after each sync. While the window is open, it keeps what its last pass of sync and
reminders found: both alerts, how many changes of sequencer the fold left unchecked, and why the
pass failed, if it did. The interface can read them from the sync status
([ADR-0049](../adr/ADR-0049-the-take-over-proposal-comes-from-a-team-pc-as-a-code-read-aloud-and-the-window-keeps-what-its-last-pass-found.md)).
The window banner and the Alerts screen show N-17, N-19, succession, and a failed pass. When
the pass refused an object for good, they name that object. When the place was only out of reach, they say that and not that
something failed a check.

## Changes from a newer version of KotevIQ

When another PC of the team has a newer version, it can write changes that this PC does not know. The banner counts them
and asks for an update. This is no N-17.

1. Update KotevIQ on this PC.
2. Sync. The changes come in with that sync, and nothing is lost meanwhile.
3. If the PC has the newest version already, tell the Authority: a PC of the team writes something that no version knows.

## N-17: what a PC repairs by itself

Someone who can write to the shared folder can delete or overwrite a file in it. One such change
no longer stops a PC for good:

- A PC that fetches a file whose bytes no PC signed for its name refuses it, raises N-17 once, and
  sets the file aside: it renames it to a name that starts with `.set-aside`, in the same
  subfolder. The PCs that hold the right bytes put them back on their next sync.
- Every PC puts back the device directory it holds when the folder lacks it.
- The Authority's PC grants again every tender key whose grant the folder lacks. Any other PC
  grants a later tender key again to the Authority's PC.
- Every PC that holds a tender's first event and first key puts that event back when the folder's
  copy does not open with the key.
- A PC that finds an entry of the wrong kind where it writes renames it to a name that starts with
  `.set-aside`, then writes. Examples are a folder or a link where a file belongs, and a file or a
  link where a folder belongs
  ([ADR-0054](../adr/ADR-0054-an-entry-of-the-wrong-kind-in-the-work-pack-folder-is-set-aside-and-one-work-pack-that-fails-stops-no-other.md)).
  A file in the shared folder named like a Work Pack is not a Work Pack, and no PC touches it.

So most of these alerts clear after each PC, and the Authority's PC, has synced once.

## N-17: when it does not clear

1. Sync the Authority's PC. A PC that lacks a tender key reports its grant as missing until the
   Authority's PC grants it again.
2. Sync the PC of the person who wrote the refused event, or any PC that has the tender open.
3. If the alert comes back on every sync, someone keeps changing the folder. Tell your IT team.
   Ask them to keep the files whose names start with `.set-aside`: they show what was written.
4. If the alert comes with a failure on every sync, one Work Pack could not be pulled. The other
   tenders still sync. Ask your IT team to look in that Work Pack's folder for an entry that the
   PC may not rename or read, such as a folder whose permissions refuse the PC's user, and to
   remove it.
5. If the alert names a removed PC that is still writing, follow
   [how to respond when a laptop is lost or a key holder leaves](lost-or-departed-laptop.md).
6. If the alert says that changes of sequencer were left unchecked, a device is writing
   hand-overs by the thousand. Only Authority devices hand over, so ask the Authority at once
   whether their PC is lost. If it is, follow [how to replace the Authority's PC](replace-the-authority-pc.md).
6. A PC also raises N-17 on every sync when two rotations started the same key epoch and the PC
   holds no key of that epoch. The sync report lists the key grant as refused with "two rotations
   of the sequencer name this key epoch and no take-over chose". An honest Authority PC writes
   one rotation for an epoch, so ask the Authority at once whether their PC is lost. The alert
   stays until the new Authority PC has taken over the tender
   ([ADR-0053](../adr/ADR-0053-a-take-over-settles-a-contested-key-epoch-any-pc-grants-a-later-key-to-the-authoritys-pc-and-every-holder-puts-the-creation-back.md)).
7. On the hosted Work Pack, a team PC raises N-17 on every sync while a new Authority PC has no
   grant of a later key. The server refuses the grant that the team PC sends. The alert clears
   once the new Authority PC has put its own grant.

## N-19: a clock looks wrong

A PC raises N-19 when, for more than half of the other PCs that wrote in the last day, recent
events reach it from more than ten minutes in the future, or more than an hour after they were
written while this PC was syncing. It also raises it when the Authority's PC writes more than ten
minutes ahead or more than a day behind. Events that reached this PC late because it was switched
off do not count, and neither does one colleague who wrote offline and uploaded later
([ADR-0048](../adr/ADR-0048-a-granted-key-is-kept-only-when-its-epochs-first-event-commits-to-it-a-team-pc-proposes-the-take-over-and-the-succession-report-is-capped.md)).

A clock several hours ahead can go unnoticed on a quiet tender whose other PCs write further apart
than that: from the arrival times alone it looks like a PC that was switched off. Check this PC's
clock whenever the times the app shows for colleagues' work look hours late.

1. Check this PC's date, time and time zone against a phone or a time server, and correct them.
2. If this PC's clock is right, ask the Authority to check the clock of the Authority's PC. A wrong
   clock there moves the times of the events it closes, deadlines included.
3. Sync again. The alert clears when the next events arrive with times that agree.

The alert blocks no write by itself.

With the hosted Work Pack, a PC also raises N-19 when the server refuses it for its clock: the two clocks are more than five
minutes apart. That PC gets no change of the others and sends none until its clock is right. What its user writes meanwhile
stays on the PC and goes out with the first sync after that. Only the Authority's PC cannot write to a tender after a restart
until it has synced
([ADR-0098](../adr/ADR-0098-the-hosted-work-pack-names-a-wrong-clock-and-no-pc-corrects-it-by-itself.md)). If this PC's clock
is right, the clock of the server is wrong: tell the person who
[runs the service](operate-the-hosted-work-pack.md#if-something-goes-wrong).
