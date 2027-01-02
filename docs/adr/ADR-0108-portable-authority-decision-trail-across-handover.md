---
status: accepted
date: 2027-01-02
decision-makers: AI agent, for the repository owner to review
---

# Portable Authority decision trail across Authority PC handover (`G-38`)

## Context and Problem Statement

`G-38` recorded that Final Polish decisions made on the Authority's PC (`suggestion_decision` in
Migration `0025`) stayed strictly on that PC. While released insertions and their reasons travel
in the signed `ApprovalReleased` event ([ADR-0075](ADR-0075-every-change-after-the-leads-keeps-its-source-its-reason-and-what-the-lead-wrote.md)),
rejected texts, taken-back decisions, and accepted texts from before the next release did not
move when the Authority handed the role over to a replacement PC.

Tender events cannot carry those decisions because every team PC (Department Leads and Bid Manager)
can decrypt tender events; putting rejected, taken-back, or unreleased accepted texts into the
event stream would leak pre-release decisions and violate `C-11`.

## Considered Options

- **Option A — Emit rejected/taken-back/unreleased decisions as tender events:** rejected because
  every enrolled PC holds the tender content key and would read pre-release decisions before
  approval.
- **Option B — Transfer a signed, double-sealed decision trail on trusted handover into a
  separate read-only table (`Migration 0039`):** keeps pre-release decisions unreadable to team
  PCs and the hosted Work Pack server, preserves `C-19` (no source file names, paths, or passages
  leave the deciding PC), prevents `C-09` release of unsourced texts on the successor PC, and
  purges cleanly on tender shred (`C-15`).

## Decision Outcome

Chosen option: **Option B**.

1. **Object naming and wire format (`crates/kotev-app`, `crates/kotev-crypto`, `crates/kotev-sync`, `services/workpack-api`).**
   - Adds `ObjectKind::DecisionTrail { device_id, written_at }` mapped to
     `decisions/{device_id}-{written_at}.json` (hosted route
     `/v1/workpacks/{workpack_id}/decisions/{device_id}/{written_at}`), bounded by
     `MAX_DECISION_TRAIL_BYTES` (`16 MiB`, holding ~11.8 MiB of raw decision JSON after `KIQ2`,
     HPKE, and base64 framing — exceeding `MAX_INSERTED_BYTES = 5 MiB`).
   - Defines `DecisionTrailFile` with domain-separated `DECISION_TRAIL_PURPOSE`
     (`KotevIQ/decision-trail/v1`) and `DECISION_TRAIL_SIGNATURE`
     (`KotevIQ/decision-trail/signature/v1`) over `SealedRoute`.
   - Enforces `caller_device_id == device_id` and `verify_decision_trail` in `workpack-api`
     `check_contents`.
   - Registers `decision_trail_file_of` in `place.rs::is_signed_file` so switching shared folders
     copies existing signed trail files alongside `offers-*.json`.
2. **Double-sealed, source-free transfer (`apps/desktop/src-tauri/src/decision_trail.rs`, `ceremonies.rs`).**
   - On trusted handover (`App::hand_over_view`), the old Authority PC first calls
     `collect_decision_trails(Some(tender_id), None)?` so transitive history (`A -> B -> C`) is
     collected before building the outgoing trail, then extracts local `suggestion_decision` steps
     plus any previously received `transferred_decision` rows (without source file names, paths,
     or passages per `C-19`), enforces `MAX_TRANSFERRED_DECISIONS = 20_000`, and **always emits**
     a sealed `DecisionTrailFile` (even when `decisions` is empty, avoiding both permanent hosted
     `list()` chatter and a 1-bit existence leak).
   - Plaintext JSON and inner `KIQ2` buffers are wrapped in `zeroize::Zeroizing` on both build and
     open paths.
   - Double-seals the payload before mutating the spine:
     1. Inner layer: `seal_object_chunked` (`KIQ2`) under the tender's current `ContentKey`
        (`C-15`: shredding the tender makes leftover copies unreadable).
     2. Outer layer: HPKE `seal_bytes` to the successor Authority PC's verified X25519 key under
        `DECISION_TRAIL_PURPOSE`.
   - Advances `written_at` strictly monotonically and non-negatively using `sent_decision_trail`
     so repeat handovers (`A -> B -> A -> B`) never collide on immutable hosted slots even after
     clock rollback.
   - Commits `EventBody::HandOver` locally via `self.execute(...)` (first transaction), then persists
     the trail in `decision_trail_outbox` and records `sent_decision_trail` in a second local
     transaction **before** calling `self.push()`, and flushes immediately afterward — so a
     transient push or upload failure never drops the trail.
   - `flush_decision_trail_outbox` attempts every pending tender without head-of-line blocking,
     clearing each row only once written or shredded and returning a per-tender error map.
     `hand_over_view` returns any flush error after `pushed?`, and `sync()` merges flush failures
     into `SyncReport` (`offline` for `Unavailable`, `failed` otherwise).
3. **Spine-bound recipient verification and count-matched zero-chatter import.**
   - A successor Authority PC imports a `DecisionTrailFile` only when:
     - this PC holds `Role::Authority` and `route.sealed_for == self.device_id()`,
     - `signer_device_id` authored a spine-accepted `EventBody::HandOver { to: self.device_id() }`
       (rejecting forged trails and thief handovers cut off by a `take_over`),
     - `signer_device_id` is listed in `directory.entries()` with `Role::Authority` (active or
       inactive, since `replace_authority_pc_view` marks the old Authority PC inactive), and
     - signature, HPKE seal, `KIQ2` inner seal, and `MAX_TRANSFERRED_DECISIONS` all verify.
   - Both folder and hosted modes compare `imported_decision_trail_count(tender_id, signer)`
     against the count of spine-accepted `HandOver` events from `signer` to this PC: a retired PC
     cannot inject extra trails beyond its handover count, and once `imported == expected`
     (including after a zero-decision handover or repeat tenure `A -> B -> A -> B`), subsequent
     `sync()`, `change_trace()`, and `deliver_due()` calls perform zero extra hosted `list()` or
     `GET` requests. When a prior handover has no valid trail yet (missing from a pre-`ADR-0108`
     Authority PC or delayed upload), collection returns `Ok(())` and repeats `list()` on later
     passes so delayed uploads still arrive; follow step 6 of the handover runbook before a second
     handover. Permanent non-`Unavailable` `get()` errors are skipped via `skip_hosted` so older
     valid trails remain reachable.
   - Operators of hosted Work Packs must keep the retiring Authority PC in `authority_device_id` or
     `team_device_ids` until step 6 completes flushing the `HandOver` event and decision trail,
     moving it to `former_device_ids` only afterwards.
4. **Separate read-only storage and shred cleanup (`Migration 0039`).**
   - Adds `transferred_decision`, `imported_decision_trail`, `decision_trail_outbox`, and
     `sent_decision_trail` (`crates/kotev-store/migrations/0039_portable_authority_decision_trail.sql`).
   - Transferred decisions never enter `suggestion` or `suggestion_source`, so `Final Polish` and
     `release_bid` cannot accept or release unsourced text (`C-09`).
   - `change_trace` merges local `steps` and `transferred_decision` rows (with `sources: None`),
     keying `taken_back` / `accepted_here` by `(DeviceId, SuggestionId)` and deduplicating against
     `ApprovalReleased.insertions` and `left_out`, and `polish_drafts::time_of_step` includes
     transferred timestamps to prevent `(req_id, at)` collisions.
   - Multi-hop handovers (`A -> B -> C`) and repeat tenures (`A -> B -> A -> B`) preserve original
     `from_device_id`, `suggestion_id`, `step_index`, `by`, `at`, `reason`, and `lead`.
   - `shred.rs::purge` deletes all four tables, and `clear_shredded` (plus folder collection)
     removes `decision-trail-*-{tender_id}.json` files immediately on shred.

## Consequences

- Good, because trusted Authority PC handovers (`A -> B`, `A -> B -> C`, and `A -> B -> A -> B`)
  carry rejected, taken-back, and unreleased accepted decisions (and emit sealed empty trails on
  zero-decision handovers) in both folder and hosted modes while keeping them unreadable to team
  PCs and the hosted server.
- Good, because source file names, paths, and passages remain on the deciding PC (`C-19`),
  unsourced texts cannot enter `Final Polish` (`C-09`), and shredding deletes every table and
  folder copy immediately while rendering leftover copies unreadable (`C-15`).
- Neutral (explicit scope limit), because un-released decisions on a **lost or stolen** Authority
  PC never leave that PC before handover (avoiding timing/activity leakage) and therefore remain
  unrecoverable when no trusted handover takes place.

## Confirmation

- `verify_decision_trail_checks_slot_signature_size_and_domain_separation`
- `c_19_an_object_name_is_built_only_from_identifiers`
- `migration_0039_creates_decision_trail_tables_and_cascades_on_tender_delete`
- `g_38_transferred_decisions_and_outbox_round_trip_deduplicate_and_ignore_shredded`
- `fr_23_fr_88_after_a_shred_no_page_of_the_store_holds_the_title_a_requirement_quote_a_draft_or_a_key`
- `g_38_only_a_name_that_the_app_gives_is_a_file_of_a_decision_trail`
- `decision_trail_files_are_copied_when_switching_folders`
- `g_38_handing_over_the_authority_role_moves_rejected_taken_back_and_unreleased_decisions_to_the_new_pc`
- `g_38_hosted_authority_handover_transfers_decision_trail_ciphertext_only`
- `g_38_hosted_zero_decision_handover_uploads_empty_trail_and_has_zero_chatter`
- `g_38_hosted_hand_over_view_preserves_trail_outbox_when_push_fails`
- `g_38_hosted_outbox_flush_does_not_block_later_tenders_on_one_failure`
- `g_38_hosted_hand_over_view_surfaces_flush_error_after_push_succeeds`
- `g_38_hosted_skips_corrupt_newer_trail_and_retries_transient_get_failure`
- `g_38_hosted_multi_hop_and_repeat_tenure_transfer_decisions_with_monotonic_time`
- `services/workpack-api/tests/client_contract.rs` and `services/workpack-api/tests/ciphertext_only.rs`
