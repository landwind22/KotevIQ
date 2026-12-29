# Production gaps

KotevIQ is not ready for production, and not yet ready for a pilot on a real tender. This page lists
what is missing, how each gap was found, who can close it, and what closes it.

It describes 27 December 2026: `main` with the pull requests
[#17](https://github.com/mpairwe7/kotevIQ/pull/17) to
[#30](https://github.com/mpairwe7/kotevIQ/pull/30). The end of this page names the closed gaps.

**Who** names the only party that can finish the gap. "Owner" is the repository owner or a founder.

## Close these before a pilot

### The product does not finish the job yet

| ID | Gap | How we know | Who | Closed when |
|---|---|---|---|---|
| G-05 | **Answers miss the 90% target.** The app gets 17 of 26 right (65.4%) on the one tender it was not developed on. Expect two right answers in three on a new tender | `cargo run -p kotev-eval -- --set full` ends with exit code 1 ([results](../eval/README.md)) | Engineering | At least 90% in the blind test on tenders the engine has not seen |
| G-06 | **No real tender has been tried.** The three test tenders are synthetic and have one author. The specification asks for 10 or more real ones, some scanned and some lost | [Model card](MODEL_CARD.md#evaluation-data) | Owner | 10 real tenders with reference lists are in a protected folder, and the evaluation has run on them |

### Nobody can install it yet

| ID | Gap | How we know | Who | Closed when |
|---|---|---|---|---|
| G-07 | **No installer exists.** The release workflows have never run. The `release` environment and its signing keys do not exist | GitHub shows 0 runs, 0 environments and 0 secrets | Owner, then Engineering | A tag builds the installers, and a person checks them with [How to verify a release](runbooks/verify-a-release.md) |
| G-08 | **No run of the window on Windows is on record.** CI tests the core there, not the window. The folder dialog, printing, notifications, the scheduled reminder and an update are unproven | [README](../README.md#status) | Engineering, with a Windows PC | One person installs the app on a clean Windows PC and takes a tender from setup to a saved bid pack that opens in Word |
| G-09 | **The installer holds no local AI.** The build leaves out `llama-server` and the model files. Without them the app searches past bids by words only, and sorts requirements by rules. A person has to place the files by hand | `.github/workflows/release-build.yml` bundles only the worker. `apps/desktop/src-tauri/src/mode_a.rs` looks for the server beside the app | Owner decides, Engineering builds | The pilot agreement says that local AI is absent, or a signed pack installs it |

### Decisions and reviews that only people can give

| ID | Gap | How we know | Who | Closed when |
|---|---|---|---|---|
| G-11 | **No review of the security design by a person is on record.** An AI agent made most recorded decisions, key handling and recovery included | The "Decided by" column of the [decision records](adr/README.md) | Owner | A security engineer has reviewed key handling, recovery and the event fold |
| G-12 | **The pilot country and the retention period are open.** They fix the data protection law and when a tender is destroyed. The 90 days in the code is a placeholder, and the app now deletes by it. A close fixes the date of a tender | [Security specification](security/security-specification.md#open-items), items 1 and 2 | Owner, with counsel | Both are decided and written in the specification |
| G-13 | **There is no address for vulnerability reports.** The response times and the support period are not set either | [`SECURITY.md`](../SECURITY.md), [disclosure policy](security/disclosure-policy.md) | Owner | The three values are set and the policy is published |

## Close these before general sale

| ID | Gap | How we know | Who | Closed when |
|---|---|---|---|---|
| G-14 | **No outside security test.** The target is OWASP ASVS 5.0.0 Level 2, and nobody has assessed it. The `hpke` and `vsss-rs` crates state no paid audit | [Security specification](security/security-specification.md#standards) | Owner | An outside firm has tested the app and the hosted API, and its serious findings are fixed |
| G-15 | **Windows will warn about the publisher.** There is no Authenticode certificate | [How to publish a release](runbooks/publish-a-release.md) | Owner | The installers carry the signature |
| G-16 | **No terms and no third-party notices.** The repository has no customer licence agreement, and no list of the open-source licences that the installer ships. Counsel has not reviewed the licence CDLA-Permissive-2.0 of the model that reads tables | No such file exists outside the test fixtures | Owner with counsel, Engineering | The installer shows the terms and includes the notices |
| G-17 | **Counsel has not answered** how Article 50 of the EU AI Act and the EU Cyber Resilience Act apply | [Model card](MODEL_CARD.md), [disclosure policy](security/disclosure-policy.md) | Owner with counsel | The answers are recorded |
| G-18 | **No second person approves a change to `main`.** Since 29 December 2026 a merge or a push needs the nine CI jobs to pass, for administrators too, and nobody can force-push or delete the branch | The protection of `main` on GitHub names the nine jobs and requires no approval. [`CODEOWNERS`](../CODEOWNERS) names two accounts | Owner | `main` also requires a review by a second person |
| G-19 | **One laptop of three is measured.** The 16 GB laptop wrote 5.43 tokens a second, below the estimate of 8 to 15. The 8 GB and 32 GB laptops are not measured | [AI risk manifest](../governance/ai_risk_manifest.yaml) | Engineering, with the laptops | All three are measured, and each supported size has a pinned model or a statement that it has none |
| G-20 | **The hosted Work Pack has no operations guide.** The one deployment guide uses an ngrok tunnel. Nothing covers backup, restore or alerts. The server program keeps everything in memory when `KOTEV_STORE` is not set; the container image sets it | [Docker and ngrok](runbooks/docker-and-ngrok.md), `services/workpack-api/src/main.rs` | Engineering | A guide covers these, a restore has been tried, and the server refuses to start without a named store. A pilot on a shared folder does not need this |
| G-21 | **A folder of past bids cannot be taken off the list.** A person can mark it as left out, or wipe the whole index. As we read the code, marking it keeps what was already indexed; nobody has run that case | Nothing calls `remove_heritage_folder` in `crates/kotev-store/src/pilot.rs` | Engineering | Removing a folder removes its files from the index, and a test proves it |
| G-22 | **Accessibility is checked by tools only.** No test with a screen reader, in the Windows web view, or with text at 200% in the current layout is on record | [ADR-0059](adr/ADR-0059-the-window-reads-a-time-in-its-own-zone-asks-before-an-act-it-cannot-take-back-and-asks-the-core-before-every-screen.md) | Engineering | A person has finished the main tasks with NVDA on Windows, in English and in French |
| G-23 | **A French window still shows some English**: details of alerts, layout findings and win themes | [ADR-0064](adr/ADR-0064-rare-acts-name-people-and-files-shared-by-the-team-carry-a-signature.md) | Engineering | The core sends codes, and the window words them |
| G-24 | **No user guide.** The runbooks cover setup, recovery and incidents, not a key holder's daily work | [Documentation index](README.md) | Engineering | A guide takes a new key holder through their first tender |
| G-25 | **The slow tests never run.** Mutation tests and fuzzing start only by hand, and have 0 runs on GitHub | `.github/workflows/nightly.yml` | Engineering. A public repository pays no minutes | They run on a schedule, and someone reads the result |
| G-26 | **One accepted vulnerability lacks approval.** The founders have not approved the statement on `pillow` | [VEX statements](security/vex/README.md) | Owner | Both founders have approved it |
| G-29 | **Search by meaning is slow in a very large archive.** At 200,000 passages a search takes 3.3 to 3.9 seconds, and the target is one second. The app records each search, and SQLite then empties the reader's page cache, so the next search decrypts every vector again. Search by words is not affected. A build without local AI (G-09) has no search by meaning | Measured on one Linux PC, 8 searches with an audit entry written before each. The speed test writes nothing between its searches, takes 0.4 seconds and passes | Engineering | A speed test that writes between its searches stays under one second |
| G-30 | **The Authority cannot list other clients.** The check that keeps their names out of a suggestion knows only the buyers of tenders in KotevIQ. The screen asks the Authority to look for other names | `known_tenders` in `apps/desktop/src-tauri/src/polish_drafts.rs` reads buyers and nothing else | Engineering | The Authority keeps a list of names, and a suggestion that holds one of them is discarded |
| G-32 | **Heritage Search does not warn about a file.** Identity documents, non-disclosure terms and material of past clients carry no flag, and no result says that a document expired (FR-16) | Only tests call `privacy_flags` and `rank`, which applies `validity_flags`, in `crates/kotev-heritage`, and `heritage_search` in `apps/desktop/src-tauri/src/views.rs` answers "not expired" for every file | Engineering | A search flags such files and expired ones, from the rules to the screen |
| G-33 | **The index keeps the old text of a file that can no longer be read.** When a file is replaced by one that is damaged, too large or without text, its old passages stay. Heritage Search shows them, and Final Polish can draft from them, although the file does not hold them any more | `index_one_file` in `apps/desktop/src-tauri/src/indexer.rs` returns early when the parser refuses a file or finds no text | Engineering | Such a file leaves the index, and a file that could not be read for a passing reason, such as a stopped worker, stays |
| G-35 | **The app does not quote a draft that is a Word or PDF file.** Beside a suggestion, the Authority reads the closest paragraph of a typed draft. For a file, the screen says that it cannot quote it, and the Authority has to open it | `passage` in `apps/desktop/src-tauri/src/lead_passage.rs` reads typed text and nothing else | Engineering | The worker reads such a draft, and the paragraph closest to the clause stands beside the suggestion |
| G-36 | **With the hosted service, a Bid Manager's reminders stay in the app, and a Bid Manager can offer no passage.** The address for alerts, the standby PC, what the standby sent and the offered passages travel as files in the shared folder, and the hosted service carries none of them. The Authority gets its reminders as before, and the screen says that passages need a shared folder | `alert_address_path` and `STANDBY_PC_FILE` in `apps/desktop/src-tauri/src/reminders.rs` and `offers_path` in `apps/desktop/src-tauri/src/offers.rs` write to the Work Pack folder, and `crates/kotev-sync/src/hosted.rs` has no object for them | Engineering | A test with the hosted service sends a reminder to the address that a Bid Manager saved, and another drafts from a passage that the Bid Manager offered |
| G-37 | **Requirements are read in English only.** The rules that find them know English words of obligation, lead-ins and table headings, and no French ones. A French tender gives few requirements or none, so its list of mandatory components finds little, and the score rests on what somebody else noticed | `crates/kotev-sectionalizer/src/candidates.rs`; [MODEL_CARD](MODEL_CARD.md) | Product and engineering | A French tender with known requirements gives as many of them as an English one, in a test |
| G-38 | **The trail of decisions does not move to a new PC of the Authority.** What the Authority rejected or took back, and what was accepted since the last release, stands only on the PC where it was decided. The texts of a release and their reasons are in the signed event and move with the tender | `suggestion_decision` in `crates/kotev-store/migrations/0025_why_a_suggestion_was_decided.sql` is a local table; [how to replace the Authority's PC](runbooks/replace-the-authority-pc.md) copies no store | Engineering | A test hands the role over, and the list of changes on the new PC shows a text that was rejected on the old one |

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

On 27 December 2026, #17 to #25 were merged together on one Linux PC, with these results. CI ran on each pull
request on Linux and Windows before its merge.

| Check | Result |
|---|---|
| Rust workspace | 1,449 passed, 0 failed, 10 ignored |
| Desktop core with no network | 296 passed, 0 failed |
| Interface | 275 passed, 0 failed |
| Parsing worker, without Docling and text recognition | 121 passed, 0 failed |
| PDFs that the tests make, typed and scanned | 13 passed, 0 failed, on Linux and Windows |
| Hosted Work Pack API and client | 116 passed, 0 failed |
| Accuracy evaluation | **Fails**: G-05 |

These tests did not show that Final Polish was always empty (G-02, closed since). The requirements report
counts a requirement as covered when a test names it, and those tests call the core directly.

## The order that saves the most time

1. Build one installer and use it on Windows (G-07, G-08), and decide on local AI (G-09).
2. Collect real tenders (G-06), then work on accuracy (G-05).
3. Start the reviews and decisions now, beside this work (G-11 to G-13). They wait for people, not for
   code.

## Check the state again

```
gh run list --workflow release.yml
gh api repos/landwind22/KotevIQ/environments --jq .total_count
gh api repos/landwind22/KotevIQ/branches/main/protection
cargo run -p kotev-eval -- --set full
```

When a gap closes, delete its row in the pull request that closes it, and keep the other IDs as they are.
G-10 (GitHub started no CI job) is closed: the account runs jobs again since 27 December 2026.
G-34 (a suggestion could be saved without its audit entry) is closed by
[ADR-0075](adr/ADR-0075-every-change-after-the-leads-keeps-its-source-its-reason-and-what-the-lead-wrote.md),
G-31 (every file was labelled "Ours") by
[ADR-0071](adr/ADR-0071-the-authority-enters-the-names-of-the-organisation-and-a-file-that-holds-none-of-them-is-no-proof.md),
G-02 (Final Polish was always empty) is closed by
[ADR-0070](adr/ADR-0070-final-polish-drafts-one-suggestion-at-a-time-from-the-authoritys-own-files.md),
G-28 (four acts had no screen) by
[ADR-0069](adr/ADR-0069-the-people-who-run-the-bid-steer-its-open-work-from-the-screens-that-show-it.md),
G-27 (a released bid could not be corrected) by
[ADR-0068](adr/ADR-0068-each-owner-answers-a-release-and-one-section-sent-back-opens-the-bid-again.md),
G-04 (no PDF had been read) by
[ADR-0067](adr/ADR-0067-the-worker-carries-the-models-that-read-a-pdf-and-downloads-none.md),
G-03 (a closed tender was never deleted) by
[ADR-0066](adr/ADR-0066-the-authoritys-pc-asks-for-a-due-deletion-by-itself-after-a-week-of-warning.md), and
G-01 (the finished bid could not leave the app) by
[ADR-0065](adr/ADR-0065-a-release-is-one-bid-pack-that-the-authority-saves-and-a-file-section-travels-whole.md).
