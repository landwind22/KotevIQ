---
status: accepted
date: 2026-12-29
decision-makers: engineering lead (an AI agent), requested by the repository owner, who has not reviewed this record.
---

# A trial build walks the path of a release before anybody pushes a tag

## Context and Problem Statement

The release workflows have never run (G-07). A review on 29 December 2026 read them against the documentation and found
that the first tag would have failed, or worse, would have built something wrong:

- **Every signing key was empty.** `release.yml` called `release-build.yml` without naming its secrets. GitHub then hands
  the called workflow an empty text for each secret of the environment, and
  [the run shows no error](https://docs.github.com/en/actions/how-tos/reuse-automations/reuse-workflows).
- **`tauri build` refused the versions.** The interface used `@tauri-apps/api` 2.12 beside version 2.13 of the crate, and
  [both must have the same minor version](https://v2.tauri.app/develop/updating-dependencies/).
- **The Linux builder could not finish.** It lacked the public key that licences are checked with, which a release build
  requires, and had an older Tauri command line.
- **A tag on any commit was enough.** Nothing asked whether the commit was merged, or whether CI had passed on it.

How do such faults show before a release, when a release needs keys that only the owner has?

## Considered Options

- A trial build without secrets, on the same steps as the release.
- Test the release with a tag in a copy of the repository.
- Correct the four faults and wait for the first tag.

## Decision Outcome

Chosen option: a trial build on the same steps.

1. **`trial-build.yml` packs the installer for Windows and for Linux**, by hand and for each pull request that changes the
   packaging. It then installs the result on the clean runner and lets the installed worker read PDFs.
2. **The release and the trial share their steps**: the action `installer-parts` and `scripts/bundle-config.mjs`. The Linux
   builder uses the script too.
3. **A trial holds no secret.** Its update key and its licence key are made in the job and thrown away, and its update
   address cannot exist. So it takes no licence and no update. Its file name begins with `TRIAL-`, and GitHub deletes it
   after a week.
4. **`scripts/check-release.mjs` runs with the merge gate.** It fails when the release build reads a secret that it does
   not get, or when the Tauri versions differ.
5. **A release needs a commit that is on `main` and on which CI passed there.**
6. **The first step of a release checks every key**, before an hour of building. Without the command that signs for
   Windows it goes on with a warning, because that certificate is still open (G-08).

## Consequences

- Good, because a fault in the packaging shows in the pull request that brings it.
- Good, because people can try a real installer on a test PC before the keys exist.
- Bad, because the trial cannot show that the owner's keys are right, nor that an update installs. The first release still
  needs the steps of [the runbook](../runbooks/publish-a-release.md).
- Bad, because whoever is signed in to GitHub can download a trial for a week. It holds nothing that the public
  repository does not hold, and Windows warns that it is not signed.

## Confirmation

- `scripts/check-release.mjs` named all 14 faults of the kinds above on the commit before this change.
- `scripts/check-release.test.mjs` and `scripts/bundle-config.test.mjs`.
- The first run of `trial-build.yml`, in the pull request of this record.
