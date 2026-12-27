# How to recover with the recovery kit

Use this guide when the organisation needs its tender keys back and no PC that holds them is
available. The usual case is a lost Authority PC, as one part of
[how to replace the Authority's PC](replace-the-authority-pc.md).

Two share holders are also needed for two more acts
([ADR-0031](../adr/ADR-0031-owner-decisions-recovery-early-deletion-roles-and-names.md)): taking
over the Authority role from a lost or stolen PC, and deleting a tender before its retention
period ends (FR-88). No single PC can do either.

The organisation's recovery key is split into three printed shares. Any two of them rebuild it.
One share alone reveals nothing. Every tender key of every epoch is also granted to the recovery
key, so the rebuilt key opens them all.

**Status.** The operations are built and tested end to end. The Operations screen has
**Get back the keys of this tender** under **Keys and recovery**. Each step below names the screen control that does the work. If a share was
exposed or a share holder has left, change the kit as
[how to replace the Authority's PC](replace-the-authority-pc.md) describes.

## Before you start

You need:

- two of the three people who hold a printed share, each with their share;
- the PC that will hold the keys, with OS disk encryption on and KotevIQ installed;
- the last device directory the lost PC signed, checked as
  [how to replace the Authority's PC](replace-the-authority-pc.md) describes.

Who holds the shares is the client's choice. Agree it before the first pilot. KotevIQ recommends
this default:

- Give the three shares to three different people in three different places: the Authority; a
  second senior person, such as a director; and a sealed copy in the organisation's safe or with
  its lawyer.
- Never give two shares to one person, and never keep two shares in one place.
- Once a year, check that two holders can be reached within one working day. If the Authority's
  PC is lost and two holders cannot be reached, no tender can be taken over.

## Rebuild the recovery key

1. On the Operations screen, open **Get back the keys of this tender**. Choose the last
   signed directory of the old PC.
2. Ask the first share holder to type their share code. A share code is groups of five letters
   and digits ending in a checksum. Case, spaces and dashes do not matter. The letters `I`, `L`,
   `O` and `U` are never used. A typed `O` is read as zero and an `I` or `L` as one.
3. If the app reports a typing mistake, ask the share holder to read the code again.
4. Ask the second share holder to type their share code.
5. Check that the app accepts the two shares. It compares the rebuilt key with the
   organisation's key fingerprint, and it refuses two shares that do not rebuild that key.

## Take the tender keys back

1. For each Work Pack, type the old Authority fingerprint code and the two shares, then select
   **Get the keys back**. The rebuilt key exists only for that call. On a new Authority PC this is
   the same step as
   [how to replace the Authority's PC](replace-the-authority-pc.md).
2. Read the result. It lists the epochs whose key the PC now holds, and any grant it refused
   with the reason. A grant that a PC other than the Authority's signed for a rotated epoch is
   refused.
3. Select **Sync Work Pack**. The tender's events and section files now open on this PC.

The rebuilt key exists in memory only while these steps run. The app does not store it.

## If you have only one share

Stop. One share cannot rebuild the key, by design. Find a second share holder.
