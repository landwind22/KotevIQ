# Keep the AI risk register current

[`ai_risk_manifest.yaml`](ai_risk_manifest.yaml) holds two things: the AI risk register, with
each risk's control and the tests that prove it, and the AI bill of materials
(`aibom_inventory`), with each model and AI component that ships. Update it in the same pull
request as the change that makes it wrong.

## When you change a model, a provider or a guardrail

1. Change the component's entry in `aibom_inventory`: `version`, `hash` (the SHA-256 of the file
   that ships) and `licence`. Use `unpinned` and `unset` only for items that do not ship yet.
2. If the licence is not on the code allow-list in [`deny.toml`](../deny.toml), stop. Get
   counsel's opinion and record the decision in a new ADR first
   ([ADR-0011](../docs/adr/ADR-0011-model-and-data-licences.md)).
3. Update [`docs/MODEL_CARD.md`](../docs/MODEL_CARD.md) in the same pull request.
4. Change the `pin` of the matching entry in `crates/kotev-ai/src/manifest.rs`, so the app
   checks the same hash.

## When you add or rename a test that proves a control

1. Add the test function's name under the risk's `verified_by`. For an interface test, use
   the test's name string.
2. Run `node scripts/requirements-report.mjs`. It fails if any `verified_by` entry names a test
   that does not exist, so a renamed test cannot leave a stale pointer.

## When you find a new AI risk

1. Add an entry under `risks` with the next `AIR-` number. Never reuse a number.
2. Name the NIST AI RMF functions it touches and, where one applies, the OWASP LLM risk.
3. Write `none-yet` under `verified_by` until a test proves the control. Do not leave the list
   empty.
4. Add the threat to [`docs/architecture/threat-model.md`](../docs/architecture/threat-model.md).

## Format rules

- Write `verified_by` as a block list, one `- name` per line. The report script reads only that
  form.
- `as_of` is the date of the last full review. Change it only when you have checked every
  entry, not on every edit.
