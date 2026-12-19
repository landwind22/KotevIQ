---
status: accepted
date: 2026-12-19
decision-makers: engineering lead (an AI agent), requested by repository owner. Not yet reviewed by counsel or a second technical founder.
---

# Align the repository with December 2026 standards, Rust 1.100.1, and a post-quantum migration roadmap

## Context and Problem Statement

[ADR-0002](ADR-0002-technology-stack-and-versions.md) and
[ADR-0012](ADR-0012-standards-baseline-november-2026.md) established the technology and standards
baseline on 2026-11-26. By 2026-12-19, four concrete changes had occurred:

1. **Rust stable toolchain.** Rust `1.100.1` (released 2026-11-27) superseded `1.100.0` as the
   latest stable release (`1.101.0` is scheduled for 2026-12-24).
2. **December 2026 RustSec advisories.** `cargo deny` against the live RustSec database reports
   three vulnerabilities in `serde_json 1.0.154` (`RUSTSEC-2026-0649`, `RUSTSEC-2026-0650`
   stack-overflow bypass on untrusted JSON, `RUSTSEC-2026-0659`), five vulnerabilities in
   `lettre 0.11.24` (`RUSTSEC-2026-0665` to `RUSTSEC-2026-0669`), and yanked `serde 1.0.229`.
3. **OWASP GenAI 2026 risk IDs.** [ADR-0012](ADR-0012-standards-baseline-november-2026.md)
   adopted the August 2026 OWASP Top 10 for LLM Applications and the 2026 OWASP Top 10 for Agentic
   Applications, but `governance/ai_risk_manifest.yaml` and `docs/architecture/threat-model.md`
   still listed the 2025 IDs. Between 2025 and 2026, `LLM03` through `LLM10` were renumbered
   (for example, Supply Chain moved from `LLM03` to `LLM04:2026`, Misinformation moved from
   `LLM09` to `LLM07:2026`, and Improper Output Handling moved from `LLM05` to `LLM10:2026`).
4. **Post-quantum confidentiality for long-retention bids.** NIST FIPS 203 (ML-KEM) and FIPS 204
   (ML-DSA) are the active 2026 baseline against harvest-now-decrypt-later threats. KotevIQ
   retains EPC and infrastructure bid records for up to five years (Success Log) while wrapping
   tender keys with classical X25519 HPKE (RFC 9180) and signing with Ed25519
   ([ADR-0013](ADR-0013-key-hierarchy-and-key-delivery.md)).

How do we update the toolchain, dependencies, governance mappings and cryptographic roadmap
without destabilising the pre-pilot core?

## Considered Options

- Keep the 2026-11-26 baseline untouched and defer all updates until Phase 3.
- Upgrade to Rust `1.100.1`, patch the December 2026 advisories immediately, align the threat
  model and AI risk manifest to the published OWASP 2026 IDs, and record a staged hybrid
  post-quantum migration roadmap while keeping the audited classical wire format in v0.1.
- Switch immediately to experimental post-quantum HPKE and signature crates in `kotev-crypto`.

## Decision Outcome

Chosen option: the second option. Supply-chain advisories and stale audit mappings must be closed
as soon as they are detected, whereas premature adoption of unaudited PQ crates would weaken
rather than strengthen pre-pilot security.

1. **Toolchain and dependency floors.**
   - Pin `rust-toolchain.toml` to `1.100.1` (latest stable as of 2026-12-19).
   - Raise minimum dependency floors and update `Cargo.lock` to `serde 1.0.230`,
     `serde_json 1.0.157`, `lettre 0.11.26` and `email-encoding 0.4.4`, closing all eight
     December 2026 RustSec advisories and three yanked-crate findings.
2. **OWASP LLM 2026 and Agentic 2026 alignment.**
   - Update `docs/architecture/threat-model.md` and `governance/ai_risk_manifest.yaml` to the
     published August 2026 OWASP Top 10 for LLM Applications (`LLM01:2026` through `LLM10:2026`)
     and the published 2026 OWASP Top 10 for Agentic Applications (`ASI01` through `ASI10`,
     specifically mapping `ASI01` Goal Hijack, `ASI08` Cascading Failures and `ASI09`
     Human-Agent Trust Exploitation).
   - Existing Rust test function names (`owasp_llm01_*`, `owasp_llm02_*`, `owasp_llm03_*`) keep
     their historical prefixes so `requirements-report.mjs` and external audit references stay
     stable; the manifest and threat model map them to the 2026 IDs explicitly.
3. **EU AI Act and ISO/IEC 42001 status (December 2026).**
   - EU AI Act Article 50 transparency obligations and GPAI provider duties are in active
     enforcement (since August 2026), while Annex III high-risk timelines moved under the
     Digital Omnibus toward late 2027. KotevIQ preserves deterministic source citation (C-09),
     explicit AI suggestion labelling, CycloneDX 1.7 AIBOM, and an audit-ready risk register
     aligned with ISO/IEC 42001:2023 Clause 7.5. Legal applicability remains an open item for
     counsel.
4. **NIST FIPS 203 (ML-KEM) and FIPS 204 (ML-DSA) staged roadmap.**
   - v0.1 keeps XChaCha20-Poly1305 (256-bit symmetric keys, already quantum-resistant under
     Grover's algorithm), X25519 HPKE (RFC 9180) and Ed25519.
   - Before general availability for critical-infrastructure / defence EPC tenders, `kotev-crypto`
     will introduce versioned key-grant envelopes (`kotev-grant-v2`) using hybrid PQ-HPKE
     (`X-Wing`: `ML-KEM-768` + `X25519`) once an audited RustCrypto implementation passes
     `deny.toml`, followed by hybrid `Ed25519 + ML-DSA-65` directory/envelope signatures in a
     future protocol epoch.

## Consequences

- Good, because `cargo deny --locked --all-features check` passes cleanly across all four
  targets with zero open RustSec advisories and zero yanked crates.
- Good, because auditors reviewing `governance/ai_risk_manifest.yaml` and
  `docs/architecture/threat-model.md` see exact August 2026 OWASP IDs rather than stale 2025
  numbers.
- Good, because the post-quantum migration path is concrete without adding unaudited pre-1.0
  lattice crates to the pilot build.
- Bad, because v0.1 key grants remain vulnerable to a future cryptanalytically relevant quantum
  computer if a ciphertext Work Pack is archived by an adversary before key-grant v2 ships.
- Neutral, because Rust `1.100` enables `cargo::unused_workspace_dependencies` warnings for the
  six library crates not yet wired into `kotev-desktop`; those warnings will disappear as each
  crate is wired in.

## Confirmation

- `rustc --version` reports `1.100.1`.
- `cargo deny --locked --all-features check` passes on Linux, Windows and macOS targets.
- `scripts/verify.sh` and `node scripts/requirements-report.mjs` pass with zero dangling
  `verified_by` pointers and zero dangling documentation pointers.
