# Coordinated vulnerability disclosure policy

This policy says how to report a security problem in KotevIQ, what KotevIQ does with the
report, and how long a release gets security fixes. [`SECURITY.md`](../../SECURITY.md) at the
repository root is the short version.

**Status: draft of 2026-11-26.** Three values below are marked **founder decision**. Until a
founder sets them, this policy cannot be published.

## Scope

In scope:

- The KotevIQ desktop app, its Python parsing worker and the `llama-server` build it ships.
- Signed packs: model packs, the parser pack and the Reference Library.
- The hosted Work Pack API, once it exists.
- The release and update process: installers, update manifests, signatures and SBOMs.

Out of scope: the client's own email, push, SMS and file-sharing services, and Mode B providers.
Report problems in those to their vendors.

## How to report

Send the report to **the security contact (founder decision: an address that reaches both
technical founders)**. Do not open a public issue.

Include what you can of the following:

- the version of KotevIQ and the operating system;
- what an attacker can do, and what they need first;
- steps or a proof of concept;
- whether you have told anyone else.

Do not send real tender documents or personal data. A synthetic file that shows the problem is
enough.

## What KotevIQ does

| Step | Target |
|---|---|
| Acknowledge the report | Within 3 working days (proposed, founder decision) |
| Confirm or reject it, with a severity | Within 10 working days (proposed, founder decision) |
| Ship a fix for a critical or high severity problem | Through the pilot channel first, then stable, with the minimum-version switch for urgent fixes |
| Publish an advisory | When the fix ships, or 90 days after the report if no fix ships, whichever comes first, unless the reporter agrees to wait |

KotevIQ credits the reporter in the advisory unless they ask not to be named.

If KotevIQ is sold in the European Union, the EU Cyber Resilience Act's reporting duties apply
from 11 September 2026: an actively exploited vulnerability and a severe incident must be
reported to the authorities. The main obligations apply from 11 December 2027.

## Support period

Each release gets security fixes for **the support period (founder decision)**. The
specification ships a monthly minor release and security fixes whenever needed. A client on an
unsupported release must update to receive fixes.

## Safe harbour

KotevIQ will not take legal action against anyone who reports in good faith under this policy,
who tests only against their own installation and data, and who gives KotevIQ reasonable time
to fix the problem before telling others.

## Verify a release

A client verifies an installer before approving it with the steps in
[how to verify a release](../runbooks/verify-a-release.md).
