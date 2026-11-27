# Security policy

## Report a vulnerability

Send the report privately to **the security contact (founder decision: not set yet)**. Do not
open a public issue. The full process, response targets and safe harbour are in the
[coordinated disclosure policy](docs/security/disclosure-policy.md).

## Supported versions

No version of KotevIQ has been released. Each release will get security fixes for **the support
period (founder decision: not set yet)**.

## Verify a release

Every release will ship SHA-256 checksums, CycloneDX SBOMs and signed build provenance. To check
an installer before you approve it, follow [how to verify a release](docs/runbooks/verify-a-release.md).

## What KotevIQ protects

The [security specification](docs/security/security-specification.md) states the encryption
standard, where keys are generated and stored, what leaves the PC and which third parties
process data. The [threat model](docs/architecture/threat-model.md) maps each threat to its
control and its test.
