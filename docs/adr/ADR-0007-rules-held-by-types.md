---
status: accepted
date: 2026-11-26
decision-makers: repository owner
---

# Hold the privacy and integrity rules in types where a type can hold them

## Context and Problem Statement

Several of the specification's rules are promises to clients: an external alert carries only
three fields (C-12), a Mode B send passes four conditions first (C-13), a synced event never
carries a path or a source file name (C-19), IDs are UUIDv7 and times are UTC milliseconds
(C-20). A rule written as a runtime check holds only where someone remembered to call the check.
How do we make these rules hold everywhere, including in code written later?

## Considered Options

- Encode each rule in a type, so that code which breaks the rule does not compile or cannot
  construct the value.
- Runtime checks at each call site, backed by tests.
- Database constraints only.

## Decision Outcome

Chosen option: types where a type can hold the rule, because the compiler then checks every
caller, including callers that do not exist yet. Runtime checks remain where a type cannot
express the rule, and the database triggers T-01 to T-08 remain as a second line.

| Rule | How the type system holds it |
|---|---|
| C-12, external alerts carry three fields | `NotificationRoute::send` takes an `ExternalPayload`, which has exactly those fields. |
| C-13, Mode B conditions | `CloudGenerator::generate_json` needs a `SendPermit`, and only `OrgPolicy::permit_mode_b` makes one. |
| C-19, no path or file name in a synced event | Events carry `Sha256Hex` and IDs. `ObjectName` is built only from an ID. |
| C-20, IDs are UUIDv7 and times are UTC milliseconds | `Uuid7` and `UtcMillis` validate on construction and on deserialisation. |
| C-05, weight above zero and score 0, 0.5 or 1 | `Weight` wraps a non-zero integer and `Score` is a three-value enum. |
| C-03, pages start at 1 | `PageNo` is `NonZeroU32`. |
| Errors never carry content | `PortError` holds a kind and a `&'static str`. |

## Consequences

- Good, because a new notification route cannot send a fourth field. The signature has nowhere
  to put it.
- Good, because a Mode B client cannot be called by mistake. There is no `SendPermit` to pass
  without the policy check.
- Bad, because some error messages are less specific. A `&'static str` context cannot say which
  file failed, which is the point.
- Bad, because a type holds a rule only inside Rust. The interface and the Python worker get
  the same guarantees from generated bindings and JSON Schema validation at the boundary.

## Confirmation

- `c_12_an_external_payload_has_exactly_the_three_allowed_fields` and
  `c_12_an_external_payload_refuses_any_extra_field`.
- `c_13_each_missing_condition_refuses_the_send` and `c_13_a_permit_names_the_verified_provider`.
- `c_19_the_sync_event_schema_is_exactly_this_reviewed_field_list`,
  `c_19_no_event_field_is_named_for_a_path_a_source_file_or_chunk_text` and
  `c_19_an_object_name_is_built_only_from_an_identifier`.
- `c_20_rejects_a_uuid_that_is_not_version_7` and
  `c_20_rejects_a_timestamp_outside_the_supported_range`.
- `c_05_a_weight_must_be_above_zero` and `c_03_a_page_number_cannot_be_zero`.
- `a_port_error_shows_only_its_kind_and_fixed_context`.
