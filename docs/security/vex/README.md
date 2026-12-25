# VEX statements

This folder holds one VEX statement for each known vulnerability that KotevIQ accepts because it
does not affect the product.

| Advisory | Component | Why it does not affect the product |
|---|---|---|
| [RUSTSEC-2024-0436](RUSTSEC-2024-0436.cdx.json) | `paste` 1.0.15 | Unmaintained, with no reported vulnerability. A build-time macro under `specta`: none of its code ships. |
| [RUSTSEC-2026-0543](RUSTSEC-2026-0543.cdx.json) | `chrono` 0.4.45 | Unmaintained, with no reported vulnerability. Locked as an optional dependency of `serde_with` that no feature turns on: it is never compiled. |
| [RUSTSEC-2024-0429](RUSTSEC-2024-0429.cdx.json) | `glib` 0.18.5 | Compiled only for a Linux desktop build of the Tauri shell, through GTK. KotevIQ ships Windows and macOS. |
| [RUSTSEC-2024-0370](RUSTSEC-2024-0370.cdx.json) | `proc-macro-error` 1.0.4 | Unmaintained, with no reported vulnerability. A build-time helper in the same Linux-only GTK tree. |
| [GHSA-rr9w-vmjp-9cg9](GHSA-rr9w-vmjp-9cg9.cdx.json) | `pillow` 13.0.0 | Locked only under optional `docling` and `ocr` extras; no fixed PyPI release exists yet beyond 13.0.0. The worker never imports `PIL` or calls `ImageMath`. |

The engineering lead accepted these four on 2026-11-27 while setting up CI
([ADR-0026](../../adr/ADR-0026-ci-on-github-hosted-runners-for-now.md)). The two founders have
not yet approved them, which the rules below require.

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
