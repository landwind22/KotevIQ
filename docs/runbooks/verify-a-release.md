# How to verify a KotevIQ release before you approve it

Use this guide when you are a client's IT team and you want to check that a KotevIQ installer is
the one KotevIQ built, unchanged, before you deploy it.

**What the signatures prove.** Each release carries two complementary verification layers:

1. **GitHub Actions SLSA v1.2 Build Level 2 provenance** generated directly inside the build
   jobs via `actions/attest-build-provenance` (covering the Windows installers, Debian `.deb`
   installer, CycloneDX 1.7 SBOMs for Windows and Linux, `kotev-aibom.cdx.json`, and `SHA256SUMS`).
2. **Offline Cosign v3 Sigstore bundles** (`<artifact>.sigstore.json`) signed with KotevIQ's
   release key using an offline signing config (`cosign signing-config create`) so air-gapped
   IT teams can verify installers, `SHA256SUMS`, and BOMs without contacting a public
   transparency log.

**Not set up yet.** No release exists, so there is nothing to verify. The `release` environment, the
release signing key (`cosign.pub`) and the Authenticode certificate do not exist yet
([production gaps](../production-gaps.md), G-07 and G-15). The Cosign v3 signing and verification command lines are continuously
tested in CI (`static-analysis` / `supply-chain`) using an ephemeral keypair.

## Before you start

You need:

- the installer, for example `KotevIQ_<version>_x64-setup.exe`, `KotevIQ_<version>_x64_en-US.msi`, or `KotevIQ_<version>_amd64.deb`;
- `SHA256SUMS` and `SHA256SUMS.sigstore.json` from the same release;
- the installer's signature bundle, `<installer>.sigstore.json`;
- the release signing public key (`cosign.pub`) from a channel separate from the download page;
- GitHub CLI (`gh`) and/or `cosign` v3.1.6+.

## 1. Check the checksums

1. Verify `SHA256SUMS` first with `cosign`:

   ```sh
   cosign verify-blob --key cosign.pub --offline --insecure-ignore-tlog=true \
     --bundle SHA256SUMS.sigstore.json SHA256SUMS
   ```

2. Verify the installer digest against `SHA256SUMS`:
   - Windows (PowerShell): `Get-FileHash -Algorithm SHA256 .\KotevIQ_<version>_x64-setup.exe`
   - Linux / macOS: `sha256sum --check --ignore-missing SHA256SUMS`

If any digest differs, stop and do not install.

## 2. Check SLSA v1.2 build provenance (online)

```sh
gh attestation verify KotevIQ_<version>_x64-setup.exe --repo landwind22/KotevIQ
gh attestation verify KotevIQ_<version>_amd64.deb --repo landwind22/KotevIQ
```

Confirm that the repository, commit SHA, workflow path (`.github/workflows/release-build.yml`),
and release tag match the expected version.

## 3. Check offline Cosign v3 signature bundle (air-gapped)

```sh
cosign verify-blob --key cosign.pub --offline --insecure-ignore-tlog=true \
  --bundle KotevIQ_<version>_x64-setup.exe.sigstore.json \
  KotevIQ_<version>_x64-setup.exe

cosign verify-blob --key cosign.pub --offline --insecure-ignore-tlog=true \
  --bundle KotevIQ_<version>_amd64.deb.sigstore.json \
  KotevIQ_<version>_amd64.deb
```

On Debian or Ubuntu (with `appstream` and `desktop-file-utils` installed), also verify package
metadata, layout, desktop entry, AppStream metainfo, shared libraries, notices, and the packaged
worker with `scripts/verify-deb.sh`:

```sh
bash scripts/verify-deb.sh KotevIQ_<version>_amd64.deb --expected-version <version> --install --test-remove
```

## 4. Check the Windows Authenticode signature

```powershell
Get-AuthenticodeSignature .\KotevIQ_<version>_x64-setup.exe | Format-List Status, SignerCertificate, TimeStamperCertificate
```

Confirm `Status` is `Valid` and the publisher name matches your agreement with KotevIQ.

## 5. Review the CycloneDX 1.7 SBOMs and AIBOM

Each release ships CycloneDX 1.7 JSON files covering:

- every Rust package for Windows (`*-windows.cdx.json`, incl. `kotev-desktop-windows.cdx.json`) and Linux (`*-linux.cdx.json`, incl. `kotev-desktop-linux.cdx.json`);
- the Python parsing worker (`kotev-worker.cdx.json`, matching `--all-extras` shipped in the bundle);
- the desktop interface (`kotev-desktop-ui.cdx.json`);
- local AI models & inference runtime (`kotev-aibom.cdx.json`, including ECMA-424 `modelCard` metadata and excluding retired/unpinned candidates);
- any applicable VEX statements (`docs/security/vex/*.cdx.json`).

## If a check fails

Do not install. Report the release name and the failing check to KotevIQ's security contact
([disclosure policy](../security/disclosure-policy.md)).
