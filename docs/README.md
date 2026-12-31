# KotevIQ documentation

The documents are grouped by what you need from them. If you work on bids with KotevIQ, begin with the
[user guide](user-guide.md). There is no tutorial yet, because nobody can install a release.

## Explanation: how the system works and why

- [Architecture overview](architecture/overview.md): the layers, the event fold, how a command
  runs, and the conventions.
- [System context](architecture/context.md): the people, the neighbouring systems, what each
  party is trusted for, and the parts of one PC.
- [Flows](architecture/flows.md): how data, an event, a content key and a tender move, and what
  one round of sync does.
- [Sequences](architecture/sequences.md): who calls whom, in order, for eleven operations, each
  with its code, its decisions, its tests and its runbook.
- [Threat model](architecture/threat-model.md): STRIDE by trust boundary and the OWASP LLM and
  agentic risks, each mapped to a control and a test.
- [Decision records](adr/README.md): one MADR 4.0 record per decision, with its options and the
  check that keeps it true.
- [The client's eight refinements](client-refinements.md): what became of each one, and the four answers
  that only the client can give.

## Reference: facts to look up

- [Production gaps](production-gaps.md): what is missing before a pilot and before general sale, who can
  close each gap, and what closes it.
- [Setup](architecture/setup.md): the processes, the files in the data folder, the secrets, the
  layout of a Work Pack, the build variants and the CI jobs.
- [Traceability](architecture/traceability.md): from a requirement, a decision, a threat or an
  operation to its code and its tests, which record changed which, and the limits still open.
- [Standards, compliance and traceability ledger](architecture/standards-and-traceability.md):
  live-verified industry standards, effective deadlines, PR #30 metrics snapshot, and open external
  blockers.
- [Local store data model](architecture/data-model.md): the encrypted SQLite file, its tables,
  triggers and migrations.
- [Security specification](security/security-specification.md): the encryption standard, where
  keys live, what leaves the PC, processors and data residency.
- [Model card](MODEL_CARD.md): each model role, its licence, its hard limits and its evaluation
  plan.
- [AI risk register and AI bill of materials](../governance/ai_risk_manifest.yaml), with
  [how to keep it current](../governance/README.md).
- [How readiness is counted](reference/readiness-model.md): the formula, a worked example and what is kept for an audit.
- [Requirement IDs](reference/requirement-ids.txt): every ID from the specification, read by
  `scripts/requirements-report.mjs`.
- [Coordinated disclosure policy](security/disclosure-policy.md) and the
  [VEX statements](security/vex/README.md) for accepted vulnerabilities.

## How-to guides: runbooks

- [How to take a tender from its documents to a finished bid](user-guide.md), the daily work of each role.
- [How to verify a release](runbooks/verify-a-release.md) before you approve it.
- [How to start an organisation](runbooks/start-an-organisation.md), on the first PC that runs KotevIQ.
- [How to enrol a PC](runbooks/enrol-a-pc.md), so that it trusts the Authority's key.
- [How to respond when a laptop is lost or a key holder leaves](runbooks/lost-or-departed-laptop.md).
- [How to replace the Authority's PC](runbooks/replace-the-authority-pc.md).
- [How to recover with the recovery kit](runbooks/recover-with-the-recovery-kit.md).
- [How to issue a licence](runbooks/issue-a-licence.md), for the vendor.
- [How to make a Reference Library](runbooks/make-a-reference-library.md), for the vendor.
- [How to publish a release](runbooks/publish-a-release.md), for the vendor.
- [How to read the nightly report](runbooks/read-the-nightly-report.md), for the vendor.
- [How to pin a model](runbooks/pin-a-model.md) so the app will load it.
- [How to change a key holder's role](runbooks/change-a-key-holders-role.md).
- [How to score a released bid blind](runbooks/score-a-bid-blind.md), to see whether Final Polish made it better.
- [How to delete a tender early](runbooks/delete-a-tender-early.md), with two shares of the
  recovery kit.
- [How to operate the hosted Work Pack](runbooks/operate-the-hosted-work-pack.md), for the person who runs the server.
- [How to respond to an escalated reminder](runbooks/respond-to-an-escalated-reminder.md).
- [How to respond to a sync alert or a clock alert](runbooks/respond-to-a-sync-or-clock-alert.md).
- [How to run the desktop app on a Linux workstation](runbooks/run-the-desktop-app-on-linux.md),
  a developer build with its keys in the login keyring.
- [Docker, ngrok tunneling, and installable packaging](runbooks/docker-and-ngrok.md), running the
  hardened container stack behind ngrok with verified OCI revision labels.

## For contributors

- [CONTRIBUTING.md](../CONTRIBUTING.md): commits, the merge gate, test names, dependencies and
  keeping these documents current.
