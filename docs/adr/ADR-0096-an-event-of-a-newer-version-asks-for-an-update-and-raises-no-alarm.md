---
status: accepted
date: 2026-12-30
decision-makers: AI agent, for the repository owner to review
---

# An event of a newer version asks for an update and raises no alarm

## Context and Problem Statement

The PCs of a team do not update on the same day. One that has the new version can write a kind of event, or a field, that
the older ones do not know. [ADR-0075](ADR-0075-every-change-after-the-leads-keeps-its-source-its-reason-and-what-the-lead-wrote.md)
accepts that an older PC cannot read such an event until it is updated.

An older PC refused it as "envelope payload", raised N-17, and showed "failed a check. Tell the Authority" after every
sync. That is the message for a changed file or a stolen PC. A team that sees it after each update learns to ignore it.
How does a PC tell the two apart?

## Considered Options

- Raise `RULES_VERSION` with every new event or field. Then an older PC refuses every event of the newer one, also those
  that it knows, and a team has to update all its PCs at once.
- Leave out what is unknown and take the rest. The PC would then show a tender that lacks a change without saying so, and
  an event that loses a field no longer has the bytes that its name stands for.
- Refuse the event as before, and say why.

## Decision Outcome

Chosen option: refuse the event, and say why.

1. An event that a listed device signed, and whose payload names a rules version, a kind or a field that this version does
   not know, is `UNKNOWN_SCHEMA`. The same payload in another spelling is still `BAD_PAYLOAD`.
2. `from_a_newer_app` in the report of a pull lists these events, each with the PC that signed it. They do not raise N-17.
   The banner counts them and asks for an update of this PC, and to tell the Authority when the PC is up to date already.
   An event of a PC that was removed from the tender, or that the directory no longer lists as active, is refused and
   raises N-17 as before. Otherwise a stolen PC could write on and only ever ask for an update.
3. Nothing is set aside or stored. Each sync asks for every listed event that the PC does not hold, so the events come in
   with the first sync after the update.
4. A directory or a key grant that calls itself newer stays an alarm. Its version is read before its signature, so
   whoever can write to the folder can make one.

## Consequences

- Good, because N-17 again means that something is wrong.
- Bad, because an active PC with a changed client can write events that ask others to update. The banner says what to do
  when there is no update.
- Bad, because a PC that wrote with the newer version and was then replaced raises N-17 on the older ones until they update.

### Confirmation

`adr_0096_an_event_of_a_newer_version_waits_for_an_update_unless_a_removed_pc_wrote_it`,
`adr_0096_an_event_of_a_newer_version_asks_for_an_update_and_raises_no_alarm` and
`a_payload_with_an_unknown_schema_version_is_refused_by_name` in Rust, and
`adr_0096_changes_of_a_newer_version_ask_for_an_update_and_not_for_the_authority` in the window.
