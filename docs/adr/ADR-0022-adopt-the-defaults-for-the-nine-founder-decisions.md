---
status: accepted
date: 2026-11-26
decision-makers: repository owner
---

# Adopt the specification's recommendation for each of the nine founder decisions

## Context and Problem Statement

Section 7 of the specification lists nine decisions the founders must take before the build
starts, each with a recommendation.
[ADR-0008](ADR-0008-defaults-for-the-nine-founder-decisions.md) built every recommendation as
the default in the code and stayed "proposed", because nobody had approved them. Founder
sign-off on this table is the specification's exit test for Phase 0. On 2026-11-26 the
repository owner instructed that the defaults be applied. What exactly is now decided, and what
is still gated on something outside the repository?

## Considered Options

- Adopt all nine recommendations as decisions. For the three the specification defers
  (the default model, Mode B, the pilot countries), adopt the deferral itself with a named gate.
- Leave ADR-0008 proposed until both technical founders and counsel have each confirmed in
  writing.
- Decide the three deferred items now, without a benchmark, counsel or a market choice.

## Decision Outcome

Chosen option: adopt all nine, with a gate on the three deferred ones, because the six concrete
recommendations are already what the code does and tests, and deciding the other three today
would mean inventing a benchmark result, a legal opinion and a market.

| # | Decision | What is decided | Where the code holds it |
|---|---|---|---|
| 1 | Keys per organisation | Core has 5 keys and Extended has 7. "Maximum five" in the plan means the Core package. | `Package::key_limit` in `crates/kotev-domain/src/org.rs`; tests `c_01_core_package_stops_at_five_keys` and `c_01_extended_package_stops_at_seven_keys` |
| 2 | Who holds Key 2 | The Bid Manager. They run sectionalising and chase the missing list. | `Role::BidManager`; `Actor::runs_the_bid` in the same file |
| 3 | Encryption scope in the Work Pack | One content key per tender, replaced on each rotation. Every key holder of the tender can read the combined draft. | `ContentKeyId` in `crates/kotev-crypto/src/content_key.rs` |
| 4 | Phase 2 Work Pack host | A folder the client chooses, holding immutable files. The hosted API is built and stays off. | `FolderTransport` in `crates/kotev-sync/src/folder.rs`; the `hosted` cargo feature is off by default |
| 5 | Default model, and Mode A as the main experience | Mode A is the default mode. The model line-up in the manifest is the candidate list: Phi-4-mini for 8 GB, Qwen3-8B for 16 GB, Qwen3-14B for 32 GB. **Gate:** a model becomes the default only after the three-laptop benchmark and the steps in [How to pin a model](../runbooks/pin-a-model.md). Until then no model loads. | `MANIFEST` in `crates/kotev-ai/src/manifest.rs`, every hash unset; [ADR-0019](ADR-0019-keyword-search-until-a-permissive-embedding-model-is-pinned.md) |
| 6 | Mode B provider and region | Mode B is not offered in the pilot. Pilot builds are compiled without the `mode-b` feature, and the default policy names no provider. **Gate:** counsel's written opinion for each pilot country, a verified no-retention and no-training contract (FR-102), and a record that supersedes this row. | the `mode-b` feature of `apps/desktop/src-tauri/Cargo.toml` and `crates/kotev-ai/Cargo.toml`, off by default; `OrgPolicy::default`; tests `c_13_a_standard_build_has_no_mode_b_and_nothing_turns_it_on` and `c_13_mode_b_is_off_by_default` |
| 7 | Readiness weights and gate | The plan's weighted model with bands at 99% and 60%, plus the mandatory gate. [ADR-0074](ADR-0074-a-bid-is-ready-at-90-percent-with-every-mandatory-gate-closed.md) replaced the line at 99% with 90%. Weights start at one and are tuned on pilot results. | [ADR-0006](ADR-0006-readiness-in-whole-numbers.md); test `fr_41_blocks_go_when_gate_unmet` |
| 8 | Reminder channels | The calendar file, email and ntfy push by default. SMS is off until the Authority switches it on, and then goes through an office Android phone with a local SIM, the modem second, a paid aggregator third. | `OrgPolicy::default` (`sms_enabled` is false); the route order in `crates/kotev-deadline/src/delivery.rs`; tests `fr_32_sms_joins_for_the_last_three_days_only` |
| 9 | Pilot countries | No country is fixed yet. **Gate:** the choice is an entry condition for Phase 3, because it fixes the data protection law and the Reference Library's scope. Until then, compliance planning uses Nigeria as its reference jurisdiction (NDPA 2023 and the GAID directive), because every example in the specification uses it. This is a planning assumption, not a market decision. | nothing in the code depends on it; a tender's `jurisdiction` is free text |

This record supersedes ADR-0008.

## Consequences

- Good, because Phase 0's exit test has an answer on file, and six of the nine decisions are
  held by a test that fails if the code drifts.
- Good, because the three deferred decisions cannot be taken by accident: no model loads without
  a pin, Mode B is not compiled into pilot builds, and Phase 3 cannot start without a country.
- Bad, because the approval on file is the repository owner's alone. The specification assigns
  decisions 3, 4 and 5 to both technical founders and decision 6 to the CEO with counsel. The
  second founder's and counsel's confirmations are not recorded here.
- Bad, because Nigeria as the reference jurisdiction may not be where the first pilot runs. If
  it is not, the data protection mapping in the security specification must be redone.
- Revisit decision 3 if a pilot asks that departments not read each other's drafts: that means a
  key per section. Revisit decision 4 if a pilot's shared folder cannot keep immutable files
  (a FAT or exFAT share cannot). Revisit decisions 5, 6 and 9 when their gates are met.

## Confirmation

- The tests named in the table.
- Without the `mode-b` feature the cloud client is not compiled: `crates/kotev-ai/src/lib.rs`
  gates the module on the feature, and `cargo test -p kotev-ai` runs no Mode B test.
- `cargo tree -p kotev-sync -e normal` without features lists no HTTP client.
- `node scripts/requirements-report.mjs` exits non-zero if a governance entry points at a test
  that no longer exists.
