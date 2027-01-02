# Architecture decision records

Each file records one decision in MADR 4.0.0 format: the problem, the options, the choice, its
consequences and the check that keeps it true. [ADR-0001](ADR-0001-record-decisions-in-madr-4.md)
sets the rules. Accepted records are never edited. A later record supersedes them.

"Decided by" says who made the choice
([ADR-0027](ADR-0027-say-who-made-each-recorded-decision.md)). For every value except "owner",
"accepted" means the decision is in force in the code, not that the repository owner approved
it.

| Number | Decision | Status | Decided by |
|---|---|---|---|
| [ADR-0001](ADR-0001-record-decisions-in-madr-4.md) | Record architecture decisions as MADR 4.0 files | accepted | lead, not reviewed |
| [ADR-0002](ADR-0002-technology-stack-and-versions.md) | Use the specification's stack, with versions resolved on 2026-11-26 | accepted | lead, not reviewed |
| [ADR-0003](ADR-0003-enforce-layers-with-a-tested-script.md) | Enforce the layers and the network rule with a tested script over `cargo metadata` | accepted | lead, not reviewed |
| [ADR-0004](ADR-0004-tender-state-is-a-fold-of-its-events.md) | Make tender state a pure function of its event set | accepted | lead, not reviewed |
| [ADR-0005](ADR-0005-synchronous-ports-and-use-cases.md) | Keep ports and use cases synchronous | accepted | lead, not reviewed |
| [ADR-0006](ADR-0006-readiness-in-whole-numbers.md) | Compute readiness in whole numbers, and keep the mandatory gate separate | accepted | lead, not reviewed |
| [ADR-0007](ADR-0007-rules-held-by-types.md) | Hold the privacy and integrity rules in types where a type can hold them | accepted; the C-13 row is replaced by ADR-0025 | lead, not reviewed |
| [ADR-0008](ADR-0008-defaults-for-the-nine-founder-decisions.md) | Build the specification's recommendation as the default for each of the nine founder decisions | superseded by ADR-0022 | not decided; superseded |
| [ADR-0009](ADR-0009-specification-inconsistencies.md) | Resolve six places where the specification contradicts itself | accepted | lead, not reviewed |
| [ADR-0010](ADR-0010-supply-chain-and-release-signing.md) | Sign release provenance with cosign v3, ship CycloneDX 1.7 SBOMs, and pin every action | accepted | lead, not reviewed |
| [ADR-0011](ADR-0011-model-and-data-licences.md) | Record each model's and dataset's licence before it ships | accepted | lead, not reviewed |
| [ADR-0012](ADR-0012-standards-baseline-november-2026.md) | Measure the repository against the standards current in November 2026 | accepted; extended for December 2026 by ADR-0055 | lead, not reviewed |
| [ADR-0013](ADR-0013-key-hierarchy-and-key-delivery.md) | Use one content key per tender and epoch, deliver it in signed grants, and remove a PC in the event stream | accepted | lead, not reviewed |
| [ADR-0014](ADR-0014-hosted-work-pack-api.md) | Authenticate the hosted Work Pack API with device signatures, and store ciphertext only | accepted; extended by ADR-0046 and ADR-0098 | lead, not reviewed |
| [ADR-0015](ADR-0015-enrol-a-pc-by-fingerprint.md) | Pin the Authority's key on each PC by a code two people compare | accepted | delegated |
| [ADR-0016](ADR-0016-distribute-the-device-directory-through-the-work-pack.md) | Send the signed device directory through the Work Pack, one immutable object per serial | accepted; amended by ADR-0046 | delegated |
| [ADR-0017](ADR-0017-accept-slsa-build-level-1-for-the-pilot.md) | Accept SLSA Build Level 1 for the pilot, and keep release signatures off the public log | accepted; public-log restriction superseded by ADR-0058 | delegated |
| [ADR-0018](ADR-0018-code-ownership-until-a-founders-team-exists.md) | Name the repository owner as code owner until a second reviewer's account is added | superseded by ADR-0079 | delegated |
| [ADR-0019](ADR-0019-keyword-search-until-a-permissive-embedding-model-is-pinned.md) | Ship keyword search only until a permissively licensed embedding model is benchmarked and pinned | superseded by ADR-0057 | lead, not reviewed |
| [ADR-0020](ADR-0020-protect-local-secrets-with-the-os-data-protection-apis.md) | Protect the database key and the device identity with the operating system's own APIs | accepted; "no Linux implementation" replaced by ADR-0036 | lead, not reviewed |
| [ADR-0021](ADR-0021-licence-exceptions-accepted.md) | Accept five licences outside the specification's allow-list, each for a named reason | accepted | lead, not reviewed |
| [ADR-0022](ADR-0022-adopt-the-defaults-for-the-nine-founder-decisions.md) | Adopt the specification's recommendation for each of the nine founder decisions | accepted | owner |
| [ADR-0023](ADR-0023-desktop-composition-root-is-plain-rust-with-tauri-behind-a-feature.md) | Build the desktop composition root as plain Rust, with the Tauri shell behind a feature | accepted; the Linux secret store, CSP `frame-src`, capability platforms and the bindings export changed by ADR-0036 | lead, not reviewed |
| [ADR-0024](ADR-0024-harden-the-event-fold-against-a-modified-client.md) | Harden the event fold against a modified client: sequence cut-offs, a creator-bound Work Pack ID, bounded clocks and a purge on shred | accepted; rule C replaced by ADR-0030, rules A, B and D by ADR-0032 | lead, not reviewed |
| [ADR-0025](ADR-0025-rules-decided-while-fixing-the-second-review.md) | Decide the open rules the second independent review exposed | accepted | lead, not reviewed |
| [ADR-0026](ADR-0026-ci-on-github-hosted-runners-for-now.md) | Run CI on GitHub-hosted runners for now, with the nightly mutation run started by hand | accepted; the nightly without a schedule replaced by ADR-0088 | lead, not reviewed |
| [ADR-0027](ADR-0027-say-who-made-each-recorded-decision.md) | Say who made each recorded decision, and mark the records the owner has not reviewed | accepted | lead, not reviewed |
| [ADR-0028](ADR-0028-one-reminder-tick-and-a-mode-b-send-bound-to-its-provider.md) | Plan and send reminders in one tick, and bind a Mode B send to its provider, its minute and its log row | accepted | lead, not reviewed |
| [ADR-0029](ADR-0029-store-reminder-rows-and-claim-each-send.md) | Store reminder rows, claim each send before it leaves, and log every attempt | accepted | lead, not reviewed |
| [ADR-0030](ADR-0030-name-every-event-work-pack-and-version-by-its-hash.md) | Name every event, Work Pack and section version by the hash of what it names | accepted | delegated (ADR-0031) |
| [ADR-0031](ADR-0031-owner-decisions-recovery-early-deletion-roles-and-names.md) | Settle four open questions: who takes over, who deletes early, how a role changes, and what names content | accepted | delegated |
| [ADR-0032](ADR-0032-fold-a-tender-along-the-sequencers-spine.md) | Fold a tender along one sequencer's spine, with removal by causal past and a shred only the fold can prove | accepted | lead, not reviewed |
| [ADR-0033](ADR-0033-rules-decided-while-fixing-the-review-of-the-new-fold.md) | Settle the rules the independent review of the new fold exposed | accepted | lead, not reviewed |
| [ADR-0034](ADR-0034-attest-take-overs-and-early-deletions-with-the-recovery-key.md) | Attest take-overs and early deletions with the recovery key, and finish the parts the new fold needs before a pilot | accepted; which events a take-over keeps extended by ADR-0041 | lead, not reviewed |
| [ADR-0035](ADR-0035-a-confirming-pc-counts-retention-from-its-own-policy.md) | A PC that confirms a retention shred counts retention from its own policy, never less | accepted; who confirms narrowed by ADR-0044 | lead, not reviewed |
| [ADR-0036](ADR-0036-run-the-desktop-app-on-linux-with-the-secret-service.md) | Run the desktop app on Linux, with its keys in the freedesktop Secret Service | accepted; the missing Linux package and CI job, and the unaudited Linux tree, addressed by ADR-0040 | lead, not reviewed |
| [ADR-0037](ADR-0037-record-the-interface-design-and-show-dates-as-the-core-counts-them.md) | Record the interface's product and design rules, and show every date as the core counts it | accepted; the copied rule removed by ADR-0038 | lead, not reviewed |
| [ADR-0038](ADR-0038-show-the-cores-verdict-in-the-workspace-and-close-the-design-review.md) | Show the core's own verdict in the section workspace, and close the design review's open findings | accepted | lead, not reviewed |
| [ADR-0039](ADR-0039-enrol-a-new-pc-from-the-app.md) | Enrol a new PC from the app: show its keys, then pin the Authority's key by a code read aloud | accepted | lead, not reviewed |
| [ADR-0040](ADR-0040-package-the-desktop-app-for-linux-and-build-its-shell-in-ci.md) | Package the desktop app for Linux, build its shell in CI, and make the shipped bundle the default build | accepted | lead, not reviewed |
| [ADR-0041](ADR-0041-a-take-over-cuts-back-to-the-kept-event-and-a-sequencer-can-re-anchor.md) | A take-over cuts the spine back to the event it keeps, and a restored sequencer can re-anchor | accepted; extended by ADR-0044 | lead, not reviewed |
| [ADR-0042](ADR-0042-a-sync-reads-what-it-needs-repairs-the-folder-and-judges-clocks-by-what-absence-cannot-explain.md) | A sync reads what it needs, repairs the folder, and judges clocks by what absence cannot explain | accepted; its two desktop consequences closed by ADR-0045; extended by ADR-0046; directory put-back and N-19 median narrowed by ADR-0048 | lead, not reviewed |
| [ADR-0043](ADR-0043-the-app-takes-over-from-the-sequencer-it-sees-and-pulls-before-its-first-write.md) | The app takes over from the sequencer it sees, re-anchors with two shares, pulls before its first write and wipes a ceremony's stack | accepted | lead, not reviewed |
| [ADR-0044](ADR-0044-only-the-creators-pc-confirms-a-retention-shred-a-take-over-names-further-pcs-and-no-key-epoch-is-used-twice.md) | Only the creator's PC confirms a retention shred, a take-over names further PCs, and no key epoch is used twice | accepted; its desktop consequence closed by ADR-0047; proposal, key epochs and report cost changed by ADR-0048 | lead, not reviewed |
| [ADR-0045](ADR-0045-one-process-per-data-folder-and-a-sync-folds-only-work-packs-it-does-not-remember.md) | One process per data folder, and a sync folds only the Work Packs it does not remember | accepted; its two window consequences closed by ADR-0047 | lead, not reviewed |
| [ADR-0046](ADR-0046-the-hosted-work-pack-takes-a-key-grant-only-from-a-device-that-may-grant-it-and-a-directory-from-any-member.md) | The hosted Work Pack takes a key grant only from a device that may grant it, and a directory from any member | accepted; first-key case closed by ADR-0048; set-aside of a grant by its recipient added by ADR-0050 | lead, not reviewed |
| [ADR-0047](ADR-0047-the-app-names-what-a-take-over-removes-the-window-sends-due-reminders-and-a-failed-start-says-why.md) | The app names what a take-over removes and rotates keys, the window sends due reminders, and a failed start says why | accepted; the window's findings shortcut closed by ADR-0049 | lead, not reviewed |
| [ADR-0048](ADR-0048-a-granted-key-is-kept-only-when-its-epochs-first-event-commits-to-it-a-team-pc-proposes-the-take-over-and-the-succession-report-is-capped.md) | A granted key is kept only when its epoch's first event commits to it, a team PC proposes the take-over, and the succession report is capped | accepted; its two hosted Work Pack cases settled by ADR-0050; its desktop consequence closed by ADR-0049; finding the creation for a first key changed by ADR-0051; replacing a held key and who grants a later key changed by ADR-0053 | lead, not reviewed |
| [ADR-0049](ADR-0049-the-take-over-proposal-comes-from-a-team-pc-as-a-code-read-aloud-and-the-window-keeps-what-its-last-pass-found.md) | The take-over proposal comes from a team PC as a code read aloud, and the window keeps what its last pass found | accepted | lead, not reviewed |
| [ADR-0050](ADR-0050-the-hosted-work-pack-lets-the-pc-a-key-grant-is-sealed-to-set-it-aside.md) | The hosted Work Pack lets the PC a key grant is sealed to set it aside | accepted | lead, not reviewed |
| [ADR-0051](ADR-0051-a-pc-finds-the-creation-by-the-name-a-first-key-grant-gives-and-a-file-it-cannot-read-does-not-hold-a-first-key-back.md) | A PC finds the creation by the name a first-key grant gives, and a file it cannot read does not hold a first key back | accepted | lead, not reviewed |
| [ADR-0052](ADR-0052-describe-the-architecture-in-five-pages-with-diagrams-and-check-every-pointer-in-the-gate.md) | Describe the architecture in five pages with diagrams, and check every pointer in the gate | accepted | lead, not reviewed |
| [ADR-0053](ADR-0053-a-take-over-settles-a-contested-key-epoch-any-pc-grants-a-later-key-to-the-authoritys-pc-and-every-holder-puts-the-creation-back.md) | A take-over settles a contested key epoch, any PC grants a later key to the Authority's PC, and every holder puts the creation back | accepted | lead, not reviewed |
| [ADR-0054](ADR-0054-an-entry-of-the-wrong-kind-in-the-work-pack-folder-is-set-aside-and-one-work-pack-that-fails-stops-no-other.md) | An entry of the wrong kind in the Work Pack folder is set aside, and one Work Pack that fails stops no other | accepted | lead, not reviewed |
| [ADR-0055](ADR-0055-december-2026-standards-rust-stable-and-post-quantum-roadmap.md) | Align the repository with December 2026 standards, Rust 1.100.1, and a post-quantum migration roadmap | accepted | lead, not reviewed |
| [ADR-0056](ADR-0056-decentralized-work-pack-blob-storage-via-sia-sdk-behind-workpack-api.md) | Place Sia decentralized blob storage behind the hosted Work Pack API's `Store` seam, not directly in the desktop client | accepted | lead, not reviewed |
| [ADR-0057](ADR-0057-adopt-bge-m3-for-local-semantic-search.md) | Adopt BAAI/bge-m3 (MIT) at native 1,024 dimensions for local semantic search | accepted | lead, not reviewed |
| [ADR-0058](ADR-0058-milestones-1-to-4-pilot-wiring-security-eval-and-sia-ga-hardening.md) | Complete Milestones 1–4: pilot wiring, field security UI, eval & AIBOM, chunked AEAD, PQ grant agility, and Sia S3d storage | accepted | lead, not reviewed |
| [ADR-0059](ADR-0059-the-window-reads-a-time-in-its-own-zone-asks-before-an-act-it-cannot-take-back-and-asks-the-core-before-every-screen.md) | The window reads a time in its own zone, asks before an act it cannot take back, and asks the core before every screen | accepted | lead, not reviewed |
| [ADR-0060](ADR-0060-the-first-authority-starts-the-organisation-in-the-app-and-the-work-pack-folder-is-chosen-in-the-window.md) | The first Authority starts the organisation in the app, and the Work Pack folder is chosen in the window | accepted | lead, not reviewed |
| [ADR-0061](ADR-0061-match-a-question-to-its-clause-by-concept-and-word-root-and-leave-embeddings-out.md) | Match a question to its clause by concept and word root, and leave embeddings out | accepted; gated local-embedding fallback added by ADR-0100 | lead, not reviewed |
| [ADR-0062](ADR-0062-a-person-chooses-who-owns-each-section-and-a-section-moves-with-its-work.md) | A person chooses who owns each section, and a section moves with its work | accepted | lead, not reviewed |
| [ADR-0063](ADR-0063-a-release-can-be-licensed-updated-and-diagnosed.md) | A release can be licensed, updated and diagnosed | accepted | lead, not reviewed |
| [ADR-0064](ADR-0064-rare-acts-name-people-and-files-shared-by-the-team-carry-a-signature.md) | Rare acts name people, and files shared by the team carry a signature | accepted | lead, not reviewed |
| [ADR-0065](ADR-0065-a-release-is-one-bid-pack-that-the-authority-saves-and-a-file-section-travels-whole.md) | A release is one bid pack that the Authority saves, and a file section travels whole | accepted | lead, not reviewed |
| [ADR-0066](ADR-0066-the-authoritys-pc-asks-for-a-due-deletion-by-itself-after-a-week-of-warning.md) | The Authority's PC asks for a due deletion by itself, after a week of warning | accepted | lead, not reviewed |
| [ADR-0067](ADR-0067-the-worker-carries-the-models-that-read-a-pdf-and-downloads-none.md) | The worker carries the models that read a PDF, and downloads none | accepted | lead, not reviewed |
| [ADR-0068](ADR-0068-each-owner-answers-a-release-and-one-section-sent-back-opens-the-bid-again.md) | Each owner answers a release, and one section sent back opens the bid again | accepted | lead, not reviewed |
| [ADR-0069](ADR-0069-the-people-who-run-the-bid-steer-its-open-work-from-the-screens-that-show-it.md) | The people who run the bid steer its open work from the screens that show it | accepted | lead, not reviewed |
| [ADR-0070](ADR-0070-final-polish-drafts-one-suggestion-at-a-time-from-the-authoritys-own-files.md) | Final Polish drafts one suggestion at a time, from the Authority's own files | accepted | lead, not reviewed |
| [ADR-0071](ADR-0071-the-authority-enters-the-names-of-the-organisation-and-a-file-that-holds-none-of-them-is-no-proof.md) | The Authority enters the names of the organisation, and a file that holds none of them is no proof | accepted | lead, not reviewed |
| [ADR-0072](ADR-0072-the-window-reads-chosen-tender-files-one-by-one-and-knows-each-only-by-a-number-and-a-name.md) | Read chosen tender files one by one, and give the window only a number and a name for each | accepted | delegated |
| [ADR-0073](ADR-0073-every-open-item-is-due-on-the-submission-deadline.md) | Every open item is due on the submission deadline, and both who run the bid see the same tools | accepted; the Reference Library part replaced by ADR-0093 | the client; details not reviewed |
| [ADR-0074](ADR-0074-a-bid-is-ready-at-90-percent-with-every-mandatory-gate-closed.md) | A bid is ready at 90% with every mandatory gate closed, and the Authority can set the dual rule and the list of gates | accepted; the default in item 2 replaced by ADR-0080 and ADR-0083 | the client; details not reviewed |
| [ADR-0075](ADR-0075-every-change-after-the-leads-keeps-its-source-its-reason-and-what-the-lead-wrote.md) | Every change after the leads keeps its source, its reason and what the lead had written | accepted | the client; details not reviewed |
| [ADR-0076](ADR-0076-only-the-two-who-run-the-bid-call-the-ais-work-wrong-and-an-open-flag-holds-the-release.md) | Only the two who run the bid call the AI's work wrong, and an open flag holds the release | accepted | the client; details not reviewed |
| [ADR-0077](ADR-0077-our-own-quality-and-the-buyers-verdict-are-learned-from-apart-by-counting-on-the-pc.md) | Our own quality and the buyer's verdict are learned from apart, by counting on the PC | accepted | the client; details not reviewed |
| [ADR-0078](ADR-0078-the-bid-manager-can-offer-a-passage-from-the-own-files-and-a-draft-rests-on-it-first.md) | The Bid Manager can offer a passage from the own files, and a draft rests on it first | accepted | the client; details not reviewed |
| [ADR-0079](ADR-0079-two-accounts-own-every-path.md) | Name landwind22 and mpairwe7 as code owners of every path | accepted | owner |
| [ADR-0080](ADR-0080-the-gates-at-100-percent-and-the-rest-at-80-is-the-rule-of-a-new-bid.md) | The gates at 100% and the rest at 80% is the rule of a new bid | accepted; the 80% in item 1 replaced by ADR-0083 | owner |
| [ADR-0081](ADR-0081-open-sources-are-the-free-and-public-ones.md) | "Open sources" are the free and public ones, and KotevIQ needs nothing else | accepted | owner |
| [ADR-0082](ADR-0082-readiness-counts-the-answer-and-its-document-and-shows-its-sums.md) | Readiness counts the answer and its document, and shows its sums | accepted; item 4 replaced by ADR-0083 | the client and the owner; details not reviewed |
| [ADR-0083](ADR-0083-a-bid-is-ready-from-90-percent-and-good-from-80.md) | A bid is ready from 90%, and good from 80% | accepted | owner |
| [ADR-0084](ADR-0084-the-index-holds-only-what-the-allowed-files-show-now.md) | The index holds only what the allowed files show now | accepted | AI agent; owner review pending |
| [ADR-0085](ADR-0085-a-new-recovery-kit-counts-only-once-it-is-on-paper-and-an-interrupted-key-change-ends-itself.md) | A new recovery kit counts only once it is on paper, and an interrupted key change ends itself | accepted | AI agent; owner review pending |
| [ADR-0086](ADR-0086-a-deletion-takes-the-sealed-keys-out-of-the-work-pack-too.md) | A deletion takes the sealed keys out of the Work Pack too | accepted | AI agent; owner review pending |
| [ADR-0087](ADR-0087-a-trial-build-walks-the-path-of-a-release-before-anybody-pushes-a-tag.md) | A trial build walks the path of a release before anybody pushes a tag | accepted | not reviewed |
| [ADR-0088](ADR-0088-the-slow-tests-run-every-night-and-their-findings-open-an-issue.md) | The slow tests run every night, and their findings open an issue | accepted | not reviewed |
| [ADR-0089](ADR-0089-the-installer-carries-the-notices-of-everything-from-outside.md) | The installer carries the notices of everything from outside | accepted | not reviewed |
| [ADR-0090](ADR-0090-the-hosted-work-pack-comes-back-whole-from-a-backup-and-refuses-work-it-cannot-finish.md) | The hosted Work Pack comes back whole from a backup, and refuses work it cannot finish | accepted | AI agent; owner review pending |
| [ADR-0091](ADR-0091-a-new-recovery-kit-vouches-for-what-the-earlier-ones-attested.md) | A new recovery kit vouches for what the earlier ones attested | accepted | AI agent; owner review pending |
| [ADR-0092](ADR-0092-a-search-warns-of-a-file-before-its-words-are-used-again-and-a-person-lifts-the-warning.md) | A search warns of a file before its words are used again, and a person lifts the warning | accepted | AI agent; owner review pending |
| [ADR-0093](ADR-0093-the-reference-library-is-one-signed-file-that-is-searched-apart-and-never-counts-as-proof.md) | The Reference Library is one signed file that is searched apart and never counts as proof | accepted | AI agent; owner review pending |
| [ADR-0094](ADR-0094-two-people-score-a-released-bid-without-knowing-which-version-they-read.md) | Two people score a released bid without knowing which version they read | accepted | AI agent; owner review pending |
| [ADR-0095](ADR-0095-a-short-code-chooses-which-passages-a-search-by-meaning-compares.md) | A one-bit code chooses the 500 passages whose whole vectors a search by meaning compares | accepted; short-code encoding rotated by ADR-0099 | AI agent; owner review pending |
| [ADR-0096](ADR-0096-an-event-of-a-newer-version-asks-for-an-update-and-raises-no-alarm.md) | An event that a newer version of the app wrote asks for an update, and N-17 stays for what is wrong | accepted | AI agent; owner review pending |
| [ADR-0097](ADR-0097-each-key-holder-chooses-the-folders-of-past-bids-where-they-work.md) | Each key holder chooses the folders of past bids where they work | accepted | AI agent; owner review pending |
| [ADR-0098](ADR-0098-the-hosted-work-pack-names-a-wrong-clock-and-no-pc-corrects-it-by-itself.md) | The hosted Work Pack names a wrong clock, and no PC corrects it by itself | accepted | AI agent; owner review pending |
| [ADR-0099](ADR-0099-rotated-binary-codes-continuous-cpu-pacing-telemetry-and-linear-pii.md) | Rotate short codes, pace FolderIndexer work, capture live model RSS, and harden PII detection | accepted | AI agent; owner review pending |
| [ADR-0100](ADR-0100-gated-hybrid-question-matching-and-degraded-scan-ocr-verification.md) | Gate a stateless local-embedding fallback behind hard refusal rules and test degraded French scans | accepted; clause-vector cache added by ADR-0101 | AI agent; owner review pending |
| [ADR-0101](ADR-0101-bounded-clause-vector-cache-and-unified-doc-kind-gating.md) | Cache clause embeddings safely per tender and unify French post-nominal document-kind gating | accepted | AI agent; owner review pending |
| [ADR-0102](ADR-0102-worker-model-verification-network-denial-and-compute-arbiter.md) | Verify worker model weights at runtime, block worker IP sockets, and arbitrate local RAM | accepted | AI agent; owner review pending |
| [ADR-0103](ADR-0103-ocr-scan-triage-wire-provenance-table-chunking-and-local-ledger.md) | Add scan/garble triage, wire provenance v2, table-aware chunking, and a local OCR ledger | accepted | AI agent; owner review pending |
| [ADR-0104](ADR-0104-critical-field-lookalike-detection-review-persistence-and-source-crop-ui.md) | Add critical-field look-alike detection, local review persistence, source crop inspection, and scan provenance badges | accepted | AI agent; owner review pending |
| [ADR-0105](ADR-0105-worker-backed-ocr-evaluation-harness-and-stage3-hardening.md) | Add worker-backed OCR evaluation harness (`kotev-eval --worker`) and Stage 3 hardening | accepted | AI agent; owner review pending |
| [ADR-0106](ADR-0106-superseded-policy-detection-worker-draft-quoting-and-ocr-ci-metrics.md) | Superseded policy detection (`G-39`), worker-backed draft quoting (`G-35`), and OCR CI metric output | accepted | AI agent; owner review pending |
| [ADR-0107](ADR-0107-structured-alert-and-view-codes-for-french-i18n.md) | Structured alert and view codes for French window localization (`G-23`) | accepted | AI agent; owner review pending |
| [ADR-0108](ADR-0108-portable-authority-decision-trail-across-handover.md) | Portable Authority decision trail across Authority PC handover (`G-38`) | accepted | AI agent; owner review pending |

## Write a new record

1. Copy the front matter and the section headings of an existing record.
2. Take the next free number. Never reuse a number, including a reserved one.
3. Add a row to the table above in the same pull request.
4. To replace an accepted record, write a new one and change only the old record's `status` line
   to `superseded by ADR-NNNN`.
