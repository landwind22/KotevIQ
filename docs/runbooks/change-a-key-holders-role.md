# How to change a key holder's role

Use this guide when a person moves to another role in the bid team, for example from HSE lead to
Bid Manager. At the end the person's PC writes with the new role's key, the old role's key is
free for whoever takes that role over, and every section the old role owned stays with that role.

A role belongs to a key, not to a person. The organisation's key ring has one key per role seat,
and a section is owned by a key. A key's entry in the signed device directory never changes once
it is listed, so a role does not change in place. The Authority moves the person to the new key
instead ([ADR-0031](../adr/ADR-0031-owner-decisions-recovery-early-deletion-roles-and-names.md),
decision 3).

The Authority performs every step.

**Status.** Each step uses operations that are built and tested. The Operations screen has
**Revoke key**, **Reassign key**, **Rename key**, **Mark inactive**, and **Sign and download the directory**.
Each step below names the screen control or the runbook that does the work.
**Rename key** saves the organisation's own name for a live holder. A seeded name stays hidden, and the window keeps showing the role label until the Authority saves a different name.

## Before you start

You need:

- the person's PC, synced with every open tender;
- the new role's key, either free or reassigned from its current holder;
- if someone takes over the old role, their PC;
- a phone call or a meeting with the person, to compare the enrolment code.

## Free the old role's key

1. Ask the person to sync every open tender and to finish or hand over any draft they hold for
   the old role's sections.
2. Retire the person's entry for the old key. Follow the steps for a key holder who leaves in
   [how to respond when a laptop is lost or a key holder leaves](lost-or-departed-laptop.md),
   from step 2, with this difference: do not wipe the PC, because the person keeps working on it.
   Rotate every open tender at once, so the old entry writes nothing new in any of them.
3. Everything the person wrote under the old key stays in each tender.

## Give the person the new role's key

1. Enrol the person's PC again for the new key. Follow [how to enrol a PC](enrol-a-pc.md). The PC
   gets a new directory entry for the new key, and the person compares its code with you.
2. Give the PC the tender keys, as that runbook describes.

## Give the old role to its successor

If someone takes over the old role, enrol their PC for the old key with
[how to enrol a PC](enrol-a-pc.md). The old role's sections are owned by that key, so the
successor owns them as soon as their PC holds the tender keys.

## Check that it worked

- On another PC, the person's new events show the new role.
- An event the person's PC writes under the old entry after the rotation is listed as refused.
- The old role's sections show the successor as owner, or no active holder if nobody took the
  role over.
