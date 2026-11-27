# VEX statements

This folder holds one VEX statement for each known vulnerability that KotevIQ accepts because it
does not affect the product. There are none yet.

## Format

Each statement is a CycloneDX 1.7 JSON document named after the advisory, for example
`RUSTSEC-2026-0000.cdx.json`. It has one entry under `vulnerabilities` with:

- `id` and `source`: the advisory ID and its database;
- `affects`: the `bom-ref` of the affected component in the release SBOM;
- `analysis.state`: `not_affected`;
- `analysis.justification`: one of CycloneDX's values, such as `code_not_reachable`;
- `analysis.detail`: one or two sentences a client's auditor can check.

## Rules

- A statement and the matching `ignore` entry in [`deny.toml`](../../../deny.toml) go in the same
  pull request, and the `ignore` entry cites the statement.
- Both technical founders approve it (`CODEOWNERS`).
- Each release ships the statements next to its SBOMs.
- Review every statement when the affected component changes version, and delete it when the
  advisory no longer applies.
