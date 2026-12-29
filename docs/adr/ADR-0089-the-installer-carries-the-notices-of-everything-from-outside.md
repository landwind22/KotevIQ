---
status: accepted
date: 2026-12-29
decision-makers: engineering lead (an AI agent), requested by the repository owner, who has not reviewed this record. Counsel has not read it.
---

# The installer carries the notices of everything from outside

## Context and Problem Statement

KotevIQ ships the work of others: about 400 Rust crates, 45 packages in the interface, 135 Python packages with their C
libraries, and the models that read PDFs. MIT, BSD and Apache-2.0 ask that each copy carries their text and the names of
the authors. CDLA-Permissive-2.0, the licence of the model that reads tables, asks for its text beside the model. The
installer carried none of it (G-16).

`cargo deny` keeps the licences of the crates within a list. Nothing looked at the licences of the npm and Python packages.

## Considered Options

- One script that reads the licence files of the packages that are installed for the build.
- [cargo-about](https://docs.rs/crate/cargo-about) for the crates, and a tool of its own for npm and for Python.
- A list that somebody writes by hand.

## Decision Outcome

Chosen option: one script, `scripts/third-party-notices.mjs`.

1. **It writes `THIRD-PARTY-NOTICES.txt` during each installer build**, from the versions that this installer holds. The
   file lies beside the program. A trial build checks that the installed app has it.
2. **It covers the crates that are linked in**, also the C source of OpenSSL and SQLCipher, the packages of the
   interface, Python and the packages of the worker, and the models that were packed with it. A model that the
   [AI inventory](../../governance/ai_risk_manifest.yaml) does not name stops the build.
3. **It stops the build** for a part that names no licence, that has no text, or whose licence is the GPL, the AGPL or one
   that forbids a commercial use. A choice such as "MIT or GPL" passes, and "MIT and GPL" does not.
4. **Two packing tools are named exceptions.** PyInstaller is under the GPL, and
   [an exception allows its boot program in any program](https://pyinstaller.org/en/stable/license.html). Of its community
   hooks, only those that run in the packed program ship, and they are under Apache-2.0.
5. **A part without a licence file gets the standard text**, with its authors as the holder. About 30 parts need this today.

## Consequences

- Good, because a new dependency with a licence that KotevIQ cannot honour stops the pull request that changes the
  packaging, and any release.
- Good, because no second tool has to be pinned and kept up to date.
- Bad, because the file also names some crates that only help to compile. It says too much rather than too little.
- Bad, because the worker holds libraries under the LGPL, such as GEOS, and FFmpeg within OpenCV. They lie beside the
  program as files of their own, which a person can replace. Counsel has to confirm that this and the notice are enough.
- The licence agreement with the customer is still missing. Only the owner and counsel can write it (G-16).

## Confirmation

- `scripts/third-party-notices.test.mjs`.
- The step "Install it" of `trial-build.yml` looks for the notice of OpenSSL in the installed app.
