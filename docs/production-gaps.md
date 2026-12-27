# Production gaps

KotevIQ is not ready for production, and not yet ready for a pilot on a real tender. This page lists
what is missing, how each gap was found, who can close it, and what closes it.

It describes 26 December 2026: `main` plus the open pull requests
[#17](https://github.com/mpairwe7/kotevIQ/pull/17) to
[#22](https://github.com/mpairwe7/kotevIQ/pull/22), and the closed gaps named at the end of this page.

**Who** names the only party that can finish the gap. "Owner" is the repository owner or a founder.

## Close these before a pilot

### The product does not finish the job yet

Most of G-02, G-03, G-27 and G-28 is written and tested in the core. No part of the app starts it, and the
sample data in the interface hides that.

| ID | Gap | How we know | Who | Closed when |
|---|---|---|---|---|
| G-02 | **Final Polish is always empty.** Nothing asks the local model for suggestions. The only other source is online drafting, and standard builds leave it out | Nothing calls `App::polish_requirement`, not even a test | Engineering | A suggestion made from the team's own files appears in a build without sample data. It needs G-09 |
| G-03 | **A closed tender is never deleted when its retention ends.** The app warns that the retention period ends soon, and then nothing asks for the deletion. Only an early deletion with two recovery shares removes a tender. By design, a tender that the Authority's own PC created always needs those shares | Only tests call `App::request_retention_shred` | Engineering | The Authority PC asks for it when the date passes, and a test runs the window's own pass across that date |
| G-27 | **A released bid cannot be corrected.** The rules let a section owner send a release back, and that opens the tender again. No screen does it, so a mistake found after the release stays | No code in the app writes the event `ReviewDecided` | Engineering | An owner accepts or returns a release in the window, and a returned one can be released again |
| G-28 | **Four acts have no screen**: moving a requirement to the right department, setting a milestone, and asking for or waiving a missing item. The app routes requirements by rules, so some start in the wrong section | No code in the app writes the events `RequirementReassigned`, `MilestoneSet`, `MissingItemRequested` or `MissingItemWaived` | Engineering | Each act has a screen, or the screens stop showing it |
| G-04 | **No PDF has been read.** Only the Docling part of the parsing worker opens PDF, PowerPoint, Excel, web pages and images. No test and no CI job installs it. Text recognition for scanned pages has not run either. Text, Markdown and Word files are tested | `worker/kotev_worker/docling_backend.py` and `worker/kotev_worker/ocr.py` say "UNVERIFIED". The release build checks the worker's redaction and Word output, and no PDF | Engineering | CI reads a typed PDF, a PDF with tables and a scanned PDF, with no network, through the packaged worker |
| G-05 | **Answers miss the 90% target.** The app gets 17 of 26 right (65.4%) on the one tender it was not developed on. Expect two right answers in three on a new tender | `cargo run -p kotev-eval -- --set full` ends with exit code 1 ([results](../eval/README.md)) | Engineering | At least 90% in the blind test on tenders the engine has not seen |
| G-06 | **No real tender has been tried.** The three test tenders are synthetic and have one author. The specification asks for 10 or more real ones, some scanned and some lost | [Model card](MODEL_CARD.md#evaluation-data) | Owner | 10 real tenders with reference lists are in a protected folder, and the evaluation has run on them |

### Nobody can install it yet

| ID | Gap | How we know | Who | Closed when |
|---|---|---|---|---|
| G-07 | **No installer exists.** The release workflows have never run. The `release` environment and its signing keys do not exist | GitHub shows 0 runs, 0 environments and 0 secrets | Owner, then Engineering | A tag builds the installers, and a person checks them with [How to verify a release](runbooks/verify-a-release.md) |
| G-08 | **No run of the window on Windows is on record.** CI tests the core there, not the window. The folder dialog, printing, notifications, the scheduled reminder and an update are unproven | [README](../README.md#status) | Engineering, with a Windows PC | One person installs the app on a clean Windows PC and takes a tender from setup to a saved bid pack that opens in Word |
| G-09 | **The installer holds no local AI.** The build leaves out `llama-server` and the model files. Without them the app searches past bids by words only, and sorts requirements by rules. A person has to place the files by hand | `.github/workflows/release-build.yml` bundles only the worker. `apps/desktop/src-tauri/src/mode_a.rs` looks for the server beside the app | Owner decides, Engineering builds | The pilot agreement says that local AI is absent, or a signed pack installs it |
| G-10 | **CI is stopped and pull requests wait.** GitHub starts no job because of the account's billing | Each job ends with "recent account payments have failed" | Owner | CI passes and the open pull requests are merged |

### Decisions and reviews that only people can give

| ID | Gap | How we know | Who | Closed when |
|---|---|---|---|---|
| G-11 | **No review of the security design by a person is on record.** An AI agent made most recorded decisions, key handling and recovery included | The "Decided by" column of the [decision records](adr/README.md) | Owner | A security engineer has reviewed key handling, recovery and the event fold |
| G-12 | **The pilot country and the retention period are open.** They fix the data protection law and when a tender is destroyed. The 90 days in the code is a placeholder | [Security specification](security/security-specification.md#open-items), items 1 and 2 | Owner, with counsel | Both are decided and written in the specification |
| G-13 | **There is no address for vulnerability reports.** The response times and the support period are not set either | [`SECURITY.md`](../SECURITY.md), [disclosure policy](security/disclosure-policy.md) | Owner | The three values are set and the policy is published |

## Close these before general sale

| ID | Gap | How we know | Who | Closed when |
|---|---|---|---|---|
| G-14 | **No outside security test.** The target is OWASP ASVS 5.0.0 Level 2, and nobody has assessed it. The `hpke` and `vsss-rs` crates state no paid audit | [Security specification](security/security-specification.md#standards) | Owner | An outside firm has tested the app and the hosted API, and its serious findings are fixed |
| G-15 | **Windows will warn about the publisher.** There is no Authenticode certificate | [How to publish a release](runbooks/publish-a-release.md) | Owner | The installers carry the signature |
| G-16 | **No terms and no third-party notices.** The repository has no customer licence agreement, and no list of the open-source licences that the installer ships | No such file exists outside the test fixtures | Owner with counsel, Engineering | The installer shows the terms and includes the notices |
| G-17 | **Counsel has not answered** how Article 50 of the EU AI Act and the EU Cyber Resilience Act apply | [Model card](MODEL_CARD.md), [disclosure policy](security/disclosure-policy.md) | Owner with counsel | The answers are recorded |
| G-18 | **`main` is not protected.** Anyone with write access can push to it without a check. One account owns every protected path | GitHub answers "Branch not protected". [`CODEOWNERS`](../CODEOWNERS) names one account | Owner | `main` requires passing CI and a review by a second person |
| G-19 | **One laptop of three is measured.** The 16 GB laptop wrote 5.43 tokens a second, below the estimate of 8 to 15. The 8 GB and 32 GB laptops are not measured | [AI risk manifest](../governance/ai_risk_manifest.yaml) | Engineering, with the laptops | All three are measured, and each supported size has a pinned model or a statement that it has none |
| G-20 | **The hosted Work Pack has no operations guide.** The one deployment guide uses an ngrok tunnel. Nothing covers backup, restore or alerts. The server program keeps everything in memory when `KOTEV_STORE` is not set; the container image sets it | [Docker and ngrok](runbooks/docker-and-ngrok.md), `services/workpack-api/src/main.rs` | Engineering | A guide covers these, a restore has been tried, and the server refuses to start without a named store. A pilot on a shared folder does not need this |
| G-21 | **A folder of past bids cannot be taken off the list.** A person can mark it as left out, or wipe the whole index. As we read the code, marking it keeps what was already indexed; nobody has run that case | Nothing calls `remove_heritage_folder` in `crates/kotev-store/src/pilot.rs` | Engineering | Removing a folder removes its files from the index, and a test proves it |
| G-22 | **Accessibility is checked by tools only.** No test with a screen reader, in the Windows web view, or with text at 200% in the current layout is on record | [ADR-0059](adr/ADR-0059-the-window-reads-a-time-in-its-own-zone-asks-before-an-act-it-cannot-take-back-and-asks-the-core-before-every-screen.md) | Engineering | A person has finished the main tasks with NVDA on Windows, in English and in French |
| G-23 | **A French window still shows some English**: details of alerts, layout findings and win themes | [ADR-0064](adr/ADR-0064-rare-acts-name-people-and-files-shared-by-the-team-carry-a-signature.md) | Engineering | The core sends codes, and the window words them |
| G-24 | **No user guide.** The runbooks cover setup, recovery and incidents, not a key holder's daily work | [Documentation index](README.md) | Engineering | A guide takes a new key holder through their first tender |
| G-25 | **The slow tests never run.** Mutation tests and fuzzing start only by hand, and have 0 runs on GitHub | `.github/workflows/nightly.yml` | Owner pays for minutes or a runner | They run on a schedule, and someone reads the result |
| G-26 | **One accepted vulnerability lacks approval.** The founders have not approved the statement on `pillow` | [VEX statements](security/vex/README.md) | Owner | Both founders have approved it |

## Left out on purpose

- **macOS.** Its key store has been type-checked and never run. The release workflow builds no installer
  for it.
- **Online drafting (Mode B).** Standard builds leave it out. It needs counsel's opinion for each country
  and a provider that keeps nothing. Its redaction does not find names.
- **Revoking a licence.** A licence works until its last day
  ([ADR-0063](adr/ADR-0063-a-release-can-be-licensed-updated-and-diagnosed.md)).
- **The limits of the event fold and the shared folder** are in
  [Know what is still open](architecture/traceability.md#know-what-is-still-open).

## What passed

On 26 December 2026, #17 to #21 were merged together on one Linux PC. CI has not run on that combination.

| Check | Result |
|---|---|
| Rust workspace | 1,427 passed, 0 failed, 9 ignored |
| Desktop core with no network | 278 passed, 0 failed |
| Interface | 270 passed, 0 failed |
| Parsing worker, without Docling and text recognition | 117 passed, 0 failed |
| Hosted Work Pack API and client | 116 passed, 0 failed |
| Accuracy evaluation | **Fails**: G-05 |

These tests did not show G-02, G-03, G-27 and G-28. The requirements report counts a requirement as covered when a test
names it, and those tests call the core directly.

## The order that saves the most time

1. Fix the billing (G-10). Nothing merges without CI.
2. Connect the finished parts (G-02, G-03, G-27, G-28).
3. Read real PDFs (G-04). Until then, G-05 and G-06 measure typed text and not what customers send.
4. Build one installer and use it on Windows (G-07, G-08), and decide on local AI (G-09).
5. Collect real tenders (G-06), then work on accuracy (G-05).
6. Start the reviews and decisions now, beside this work (G-11 to G-13). They wait for people, not for
   code.

## Check the state again

```
gh run list --workflow release.yml
gh api repos/mpairwe7/kotevIQ/environments --jq .total_count
gh api repos/mpairwe7/kotevIQ/branches/main/protection
cargo run -p kotev-eval -- --set full
grep -rn UNVERIFIED worker/kotev_worker
grep -rnE "polish_requirement|request_retention_shred|ReviewDecided" apps/desktop/src-tauri/src
```

When a gap closes, delete its row in the pull request that closes it, and keep the other IDs as they are.
G-01 (the finished bid could not leave the app) is closed by
[ADR-0065](adr/ADR-0065-a-release-is-one-bid-pack-that-the-authority-saves-and-a-file-section-travels-whole.md).
