# How to verify a KotevIQ release before you approve it

Use this guide when you are a client's IT team and you want to check that a KotevIQ installer is
the one KotevIQ built, unchanged, before you deploy it.

**What a signature proves.** KotevIQ signs releases with its own key at SLSA Build Level 1, and
does not publish signatures to a public transparency log
([ADR-0017](../adr/ADR-0017-accept-slsa-build-level-1-for-the-pilot.md)). A valid signature
shows that the installer was signed with KotevIQ's release key. It does not prove how the
installer was built, and you cannot look the signature up in a public log.

**Status.** No release has been built yet, and three things this guide needs do not exist:
KotevIQ's public key `cosign.pub`, a release with its signature bundles, and a confirmed cosign
v3 command line ([ADR-0010](../adr/ADR-0010-supply-chain-and-release-signing.md)). Steps that
depend on them are marked **not available yet**.

## Before you start

You need:

- the installer, for example `KotevIQ_<version>_x64-setup.exe` or `KotevIQ_<version>_x64_en-US.msi`;
- `SHA256SUMS` from the same release;
- the installer's signature bundle, `<installer>.sigstore.json`, from the same release;
- KotevIQ's public key `cosign.pub`, from KotevIQ's website and from `docs/security/` in the
  source (**not available yet**);
- cosign v3 on the PC you check from, if you verify provenance.

Get `cosign.pub` from a different channel than the installer, so one compromised download site
cannot replace both.

## Check the checksum

1. On Windows, in PowerShell, run:

   ```powershell
   Get-FileHash -Algorithm SHA256 .\KotevIQ_<version>_x64-setup.exe
   ```

   On Linux or macOS, run `sha256sum --check --ignore-missing SHA256SUMS`.
2. Compare the hash with the installer's line in `SHA256SUMS`. If they differ, stop and do not
   install.

## Check the Windows signature

1. In PowerShell, run:

   ```powershell
   Get-AuthenticodeSignature .\KotevIQ_<version>_x64-setup.exe | Format-List Status, SignerCertificate, TimeStamperCertificate
   ```

2. Check that `Status` is `Valid` and that the signer is the publisher name in your agreement
   with KotevIQ. If the signature is missing or invalid, stop.

The Authenticode certificate is **not available yet**. For pilots, the specification's route is
an OV certificate, or a private CA that your IT trusts through Group Policy or Intune.

## Check the build provenance

**Not available yet.** The command below is the specification's form. It must be confirmed
against cosign's v3 documentation before the first release, because the specification's
transparency-log flags changed in cosign v3.

1. Run:

   ```sh
   cosign verify-blob-attestation --key cosign.pub --type slsaprovenance1 \
     --bundle KotevIQ_<version>_x64-setup.exe.sigstore.json KotevIQ_<version>_x64-setup.exe
   ```

2. Check that cosign reports the attestation as verified. If it does not, stop.
3. Read the provenance. It names the repository, the tag and the commit the release was built
   from, and the workflow run that built it. The tag must match the version you expect.

## Review the bill of materials

Each release ships CycloneDX 1.7 SBOMs: one for each Rust package (`*.cdx.json`), one for the
Python worker (`kotev-worker.cdx.json`) and one for the interface (`kotev-desktop-ui.cdx.json`).
Load them into your SBOM or vulnerability tool. For a known vulnerability that KotevIQ has judged
not to affect it, the release ships a VEX statement that says why.

## If a check fails

Do not install. Report the release name and the failing check to KotevIQ's security contact
([disclosure policy](../security/disclosure-policy.md)).
