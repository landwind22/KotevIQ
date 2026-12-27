# VEX statements

This folder holds one VEX statement for each known vulnerability that KotevIQ accepts because it
does not affect the product.

| Advisory | Component | Why it does not affect the product |
|---|---|---|
| [GHSA-rr9w-vmjp-9cg9](GHSA-rr9w-vmjp-9cg9.cdx.json) | `pillow` 13.0.0 | The installer ships it with the `docling` and `ocr` extras, and `worker/kotev-worker.spec` leaves out `ImageMath`, the affected module. No fixed PyPI release exists yet beyond 13.0.0. |

The four Rust advisories previously accepted on 2026-11-27
([ADR-0026](../../adr/ADR-0026-ci-on-github-hosted-runners-for-now.md)) were removed once upgrading
to Rust 1.101.0, Tauri 2.13.1, `rfd` 0.18.0, and `specta` 2.0.0-rc.29 dropped `paste`, `chrono`,
and `proc-macro-error` and moved `glib` to 0.22.11. The two founders have not yet approved the
remaining statement above, which the rules below require.

## Format

Each statement is a CycloneDX 1.7 JSON document named after the advisory, for example
`RUSTSEC-2026-0000.cdx.json`. It has one entry under `vulnerabilities` with:

- `id` and `source`: the advisory ID and its database;
- `affects`: the package URL of the affected component, as the release SBOM writes its `purl`;
- `analysis.state`: `not_affected`;
- `analysis.justification`: one of CycloneDX's values, such as `code_not_reachable`;
- `analysis.detail`: one or two sentences a client's auditor can check.

## Rules

- A statement and its ignore entry go in the same pull request, and the entry cites the
  statement. cargo-deny reads [`deny.toml`](../../../deny.toml). OSV-Scanner reads
  [`osv-scanner.toml`](../../../osv-scanner.toml) and [`worker/osv-scanner.toml`](../../../worker/osv-scanner.toml) (one per lockfile folder), and it scans the whole lockfile whatever the
  target, so it needs an entry for a crate that cargo-deny never sees.
- Both technical founders approve it (`CODEOWNERS`).
- Each release ships the statements next to its SBOMs.
- Review every statement when the affected component changes version, and delete it when the
  advisory no longer applies.
