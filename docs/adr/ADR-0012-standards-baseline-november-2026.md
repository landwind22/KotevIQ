---
status: accepted
date: 2026-11-26
decision-makers: repository owner
---

# Measure the repository against the standards current in November 2026

## Context and Problem Statement

Section 9 of the specification has a standards map, and the repository owner's documentation
rules name more standards. Several entries are out of date: the OWASP Top 10 for LLM
Applications has a 2026 edition, CycloneDX is at 1.7, and the EU dates moved. Which editions does
the repository design and document against?

## Considered Options

- The editions current on 2026-11-26, superseding the specification's standards map where they
  differ.
- The editions the specification names.

## Decision Outcome

Chosen option: the editions current on 2026-11-26, because a client's auditor will check against
the current edition. This record supersedes the specification's standards map where the two
differ.

| Standard | Status on 2026-11-26 | The specification says | How the repository applies it |
|---|---|---|---|
| OWASP Top 10 for LLM Applications | 2026 edition, published 4 August 2026 | the 2025 list | [Threat model](../architecture/threat-model.md) |
| OWASP Top 10 for Agentic Applications | 2026 list, separate from the LLM list | not mentioned | Threat model, where a model output drives a step |
| OWASP ASVS | 5.0.0 | 5.0.0, Level 2 | Level 2 for the app and the hosted API |
| CycloneDX | 1.7 (ECMA-424, 2nd edition, December 2025) | "current" (the owner's rules say 1.6) | SBOMs and the AI bill of materials use 1.7 |
| SLSA | 1.2 | 1.2, Build L2 for the pilot | Build L1 today ([ADR-0010](ADR-0010-supply-chain-and-release-signing.md)) |
| NIST SSDF, SP 800-218 | 1.1 final, 1.2 still a draft | same | Merge gate, signed updates, disclosure policy |
| NIST SP 800-218A | final | same | Model provenance, pinned weights, evaluation before release |
| NIST AI RMF | 1.0 | not mentioned (the owner's rules cite GOVERN 1.4 and MAP 4.2) | `governance/ai_risk_manifest.yaml` |
| ISO/IEC 42001 | 2023 | "current" | Clause 7.5, documented information. Stated from secondary sources, because ISO's pages could not be opened. |
| ISO/IEC 27001 | 2022 | "current" | Controls the security specification maps to. Stated from secondary sources. |
| MADR | 4.0.0 | MADR | [ADR-0001](ADR-0001-record-decisions-in-madr-4.md) |
| WCAG | 2.2, level AA | 2.2 AA | Interface tests with axe |
| OCDS | 1.1.5 | 1.1 | Field names for tender data |
| EU Cyber Resilience Act | Reporting duties from 11 September 2026. Main obligations from 11 December 2027. | same | Binding only if sold in the EU. `SECURITY.md`, disclosure policy, support period, SBOMs. |
| EU AI Act | Article 50 transparency duties apply from August 2026. The 2026 omnibus moved the Annex III high-risk duties to 2 December 2027. | not mapped | Whether KotevIQ is in scope, and as provider or deployer, needs counsel's opinion. The design already labels each suggestion with its source (C-09). |
| RFC 5545, ISO/IEC 29500, RFC 9180 | current | same | Calendar files, Word output, key wrapping (ADR-0013) |

## Consequences

- Good, because the threat model and the bills of materials use the editions an auditor expects.
- Bad, because ISO/IEC 42001 and 27001 are stated from secondary sources. A founder should
  confirm them before quoting them to a client.
- Bad, because the EU AI Act's application to KotevIQ is open. The model card and the security
  specification say so rather than claim compliance.

## Confirmation

The threat model, the model card and the risk manifest cite these editions. A reviewer checks
the edition on each citation when a standard publishes a new one. No automated check exists.
