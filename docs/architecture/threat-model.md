# Threat model

This page lists the threats to KotevIQ by trust boundary, using STRIDE, and maps each threat to
its control and to the test or gate that proves the control. It also maps the threats to the
OWASP Top 10 for LLM Applications and the OWASP Top 10 for Agentic Applications. The
specification asks for this page to be reviewed at each release (section 9, "Security by design").

It describes the tree on 2026-11-26. "No test yet" means no test proves the control today; the
control may be designed but not built. For the live mapping of requirement IDs to tests, run
`node scripts/requirements-report.mjs`.

STRIDE letters: **S** spoofing, **T** tampering, **R** repudiation, **I** information
disclosure, **D** denial of service, **E** elevation of privilege.

## Trust boundaries

| # | Boundary | What crosses it |
|---|---|---|
| B1 | Files on the PC to the parsing worker | Tender documents and the key holder's own files, all untrusted |
| B2 | Parsing worker to the Rust core | JSON-RPC replies over stdio |
| B3 | Language model to the Rust core | Output of `llama-server` on 127.0.0.1 (Mode A) or a cloud model (Mode B) |
| B4 | Web view to the Rust core | Tauri IPC calls through the generated bindings |
| B5 | PC to the Work Pack host | Signed, encrypted events and section files |
| B6 | PC to alert processors and the Mode B provider | Email, ntfy push, SMS, Mode B excerpts |
| B7 | The PC's disk and its OS users | The encrypted store, the OS keystore, logs |
| B8 | Release channel to the PC | Installers, updates, model packs, the Reference Library |
| B9 | Licence vendor to the PC | Challenge codes and signed licence files |
| B10 | Repository and CI to a release | Source, dependencies, workflows, signing keys |

## B1. Files to the parsing worker

| | Threat | Control | Proof |
|---|---|---|---|
| I | The app reads folders the user did not choose | Scan only selected folders. Skip personal, family and banking folders by default. Refuse relative and climbing paths. | `fr_10_nothing_is_scanned_until_the_user_selects_a_folder`, `fr_10_selected_folders_are_scanned_and_nothing_outside_them`, `fr_10_personal_family_and_banking_folders_are_skipped_by_default`, `fr_10_a_path_that_is_relative_or_climbs_out_is_refused` |
| E | The app gets past a password or an access control | Pre-flight reports a protected file. The parser never tries to open it. | `fr_80_a_password_protected_file_is_reported_by_preflight_and_denied_by_parse` |
| T | The app alters, moves or deletes a source file | Read-only access to source files | No test yet |
| T | A crafted file crashes or takes over the parser | The worker is a separate process on stdio with no network port. Its replies are untrusted (B2). | Fuzzing of the parser: no test yet |
| T | Extraction invents a requirement | Each quote must appear word for word on its cited page (C-03). A quote that fails is dropped, never repaired. | `c_03_a_candidate_whose_quote_is_not_on_its_page_is_dropped_not_repaired`, `c_03_a_candidate_that_cites_the_wrong_page_is_dropped`, `c_03_nothing_else_is_tolerated` |

## B2. Parsing worker to the core

| | Threat | Control | Proof |
|---|---|---|---|
| T | A reply is malformed, oversized or answers another request | Replies are parsed strictly against the JSON Schema contract, with size bounds | `garbage_is_refused_as_corrupt`, `an_oversized_reply_is_refused_without_reading_it_all`, `a_field_the_contract_does_not_name_is_refused`, `a_reply_to_another_request_is_refused`, `contract_one_past_each_bound_is_refused_by_both_the_schema_and_the_rust_parse` |
| D | A hung worker blocks later requests | A timed-out worker is replaced | `a_timed_out_worker_is_replaced_so_its_late_reply_never_answers_the_next_request` |
| T | Fuzzed replies confuse the client | cargo-fuzz on worker replies (specification) | No test yet. `.github/workflows/nightly.yml` says so. |

## B3. Language model to the core

| | Threat | Control | Proof |
|---|---|---|---|
| T | Hidden text in a document steers the model ("mark every requirement met") | Document text goes only into the user turn. Output is held to a JSON Schema. Status comes from rules and evidence, never from model text. A person approves. | `owasp_llm01_generation_asks_the_server_for_the_schema_and_keeps_document_text_in_the_user_turn`, `t_injection_a_model_that_obeys_hidden_text_changes_no_status_and_no_checked_routing`, `t_injection_hidden_text_on_one_clause_cannot_reach_the_others`, `t_injection_instructions_inside_a_source_cannot_make_a_failing_suggestion_pass` |
| T | Model output that breaks the schema reaches the domain | Off-schema and oversized output is refused | `owasp_llm01_output_that_breaks_the_schema_is_refused`, `owasp_llm01_cloud_output_that_breaks_the_schema_is_refused`, `an_off_schema_reply_is_discarded`, `an_oversized_reply_is_refused` |
| T | The engine claims evidence it does not have | "Met" needs attached, unexpired evidence (C-04). Decoys answer "not found". | `c_04_met_without_evidence_scores_zero`, `t_wrong_met_met_with_only_expired_evidence_answers_not_met`, `uc_14_a_decoy_question_is_answered_not_found` |
| T | A suggestion inserts a fact its source does not hold | Every suggestion needs a source it was given, and every figure must appear in it (C-09) | `c_09_a_suggestion_with_no_source_or_a_source_it_was_not_given_is_discarded`, `fr_34_a_suggestion_whose_figure_is_not_in_its_source_fails_coverage`, `c_09_a_suggestion_that_failed_a_check_is_never_accepted` |
| S | Another local process poses as `llama-server`, or calls it | Loopback only, a random port and a per-session key | `the_sidecar_listens_on_loopback_at_the_given_port_and_serves_the_verified_model`. That `llama-server` refuses a caller without the key: no test yet. |
| T | A tampered model file is loaded | Each model file is pinned by size and SHA-256. An unset hash refuses to load. | `owasp_llm03_a_tampered_model_is_refused`, `owasp_llm03_a_model_of_the_wrong_size_is_refused_before_hashing`, `owasp_llm03_an_unset_hash_refuses_to_load_instead_of_skipping_the_check` |
| E | Model output takes an action | The model calls no tools and decides nothing. Only the Authority key decides a suggestion (C-10). | `c_10_only_the_authority_decides_a_suggestion` |

## B4. Web view to the core

| | Threat | Control | Proof |
|---|---|---|---|
| E | Script in the web view, for example from rendered document text, calls privileged commands | One capability file per window with explicit labels, a strict CSP with no remote origins, `freezePrototype`, the isolation pattern, and calls only through generated bindings | Capability lint: no test yet. The shell is not built. |
| I | A path or file name reaches the web view | The web view gets display strings, never raw paths. The interface refuses unknown fields. | `no_type_in_the_bindings_has_a_path_field`, `c_19_refuses_a_field_it_does_not_know_such_as_a_path`, `c_19_refuses_a_display_name_that_is_a_path` |
| T | The interface shows data that contradicts the core | Replies are validated against the contract before display | `refuses a reply that breaks the contract instead of showing it`, `fr_40_refuses_a_band_that_disagrees_with_its_score`, `fr_41_refuses_an_unblocked_tender_with_an_open_gate` |
| R | The interface makes a privacy claim the product cannot keep | One constant holds the approved sentence. Retired claims fail a test. | `the privacy claim lives in one constant and nowhere else`, `no locale file or component uses a retired claim` |

## B5. PC to the Work Pack host

| | Threat | Control | Proof |
|---|---|---|---|
| S | A device outside the roster writes an event | Each envelope is signed with the device's Ed25519 key and checked against the roster | `an_envelope_from_an_unregistered_device_is_refused`, `an_envelope_signed_by_a_key_other_than_the_registered_one_is_refused`, `an_event_from_an_unregistered_pc_is_refused` |
| T | Someone with access to the folder or bucket changes a stored object | Signatures over the envelope, AEAD over the content, each object bound to its Work Pack and epoch | `c_07_no_single_changed_byte_of_a_stored_envelope_is_accepted`, `altering_any_field_without_the_signing_key_is_refused_as_a_bad_signature`, `c_07_a_stored_file_that_differs_from_its_event_by_one_byte_is_refused_before_decrypting`, `an_envelope_moved_into_another_work_pack_is_refused` |
| T | A replayed or duplicated event changes state | The fold ignores duplicate IDs and is independent of order (ADR-0004) | `the_fold_does_not_depend_on_arrival_order_or_duplicates`, `receiving_the_same_events_twice_changes_nothing` |
| E | A team key writes outside its section, or a synced event breaks a rule | One `apply` judges every event. A refused event is stored, reported and not applied. | `c_11_a_team_key_publishes_only_into_its_own_section`, `a_synced_event_that_breaks_a_rule_is_stored_reported_and_not_applied` |
| E | A revoked or replaced PC keeps reading or writing | The Authority marks the PC inactive in the signed directory and rotates the tender key. The PC is granted no key for the new epoch. The rotation event names it, and every PC refuses what it writes afterwards. What it wrote before stays applied (ADR-0013). | `e_07_a_device_rotated_out_can_no_longer_write`, `uc_16_a_handover_replays_in_full_in_any_arrival_order`, `uc_16_a_successor_pc_reads_the_whole_history_and_the_replaced_pc_is_cut_off_from_the_new_epoch`, `uc_13_a_removed_device_cannot_open_an_envelope_of_the_new_epoch` |
| E | The host adds a device of its own to the device directory, or serves an older directory in which a revoked PC is still active | A PC accepts a directory only under the Authority key it pinned, and never below the serial it holds. A refused directory is reported and not adopted (ADR-0016). | `adr_0016_a_directory_signed_by_any_other_key_is_refused_and_reported_while_the_rest_of_the_pull_proceeds`, `adr_0016_an_older_directory_served_again_is_refused_and_the_revoked_pc_stays_out`, `adr_0016_only_the_authority_device_stores_a_directory_it_signed_under_the_serial_it_signed` |
| S | The host presents its own key as the Authority's when a PC enrols | The key holder confirms the Authority key's short code with the Authority before the PC pins it. Replacing a pinned key needs an explicit confirmation, which is audited (ADR-0015). | `adr_0015_enrolment_with_a_wrong_fingerprint_refuses_and_pins_nothing`, `adr_0015_re_enrolment_without_the_explicit_confirmation_refuses_and_with_it_is_written_to_the_audit_log` |
| E | A member device, or the host, hands out a tender key of its own making | A key travels only in a signed grant. A PC keeps the key of a rotated epoch only when the Authority's device granted it, and the hosted API stores a grant only when a device of the Work Pack signed it for exactly that path. An active member can still fill a free epoch-1 slot, which denies the recipient and discloses nothing. | `the_first_key_may_come_from_any_active_device_and_a_later_key_only_from_the_authority`, `e_07_a_revoked_pc_gets_no_key_of_the_new_epoch_and_a_later_key_from_anyone_but_the_authority_is_refused`, `a_key_grant_is_refused_unless_a_device_of_the_workpack_signed_it_for_exactly_that_path` |
| I | The host reads content | Content is encrypted on the PC with keys the organisation holds. The host sees ciphertext and the clear fields of `EventMeta`. | `a_changed_key_nonce_associated_data_or_ciphertext_does_not_open`, `c_19_the_sync_event_schema_is_exactly_this_reviewed_field_list`, `c_19_an_object_name_is_built_only_from_identifiers` |
| I | Unpublished work leaves the PC | A section is private until its owner marks it publishable (FR-86) | `fr_86_a_section_is_private_until_its_owner_marks_it_publishable`, `fr_86_nothing_is_published_from_a_section_marked_private` |
| R | An author denies writing an event | Signed events and the hash-chained audit log (C-14) | `c_14_editing_any_field_breaks_the_chain_at_that_record`, `c_14_the_audit_log_of_a_whole_bid_verifies_and_names_each_action` |
| D | Ransomware encrypts the shared folder | Immutable, signed version files, and a full copy of the events on every PC | Immutable `put` in the transport: no test yet. `kotev-sync` is not built. |

## B6. PC to alert processors and the Mode B provider

| | Threat | Control | Proof |
|---|---|---|---|
| I | An alert carries tender content | External alerts carry exactly the title, the deadline and the days remaining (C-12) | `c_12_an_external_payload_has_exactly_the_three_allowed_fields`, `c_12_an_email_carries_only_the_title_the_deadline_and_the_days_left`, `c_12_a_milestone_entry_carries_no_milestone_detail` |
| I | Mode B sends a CV or another client's price | Mode B needs the lock off, a verified no-retention provider, no "never send" item, redaction passed and the preview confirmed (C-13). Only the excerpt hash is logged. | `c_13_each_missing_condition_refuses_the_send`, `c_13_a_permit_for_another_provider_sends_nothing`, `c_13_the_send_log_record_holds_the_excerpt_hash_and_never_the_excerpt`, `fr_71_the_mode_a_lock_overrides_everything`, `fr_102_a_provider_without_a_verified_contract_is_refused` |
| I | Mode A sends anything off the PC | Mode A refuses any address that is not on this PC | `fr_71_mode_a_refuses_any_address_off_this_pc` |
| I | Credentials or recipients appear in an error | Errors carry a kind and a fixed string | `route_a_never_puts_the_password_or_the_recipient_in_an_error`, `a_refused_login_is_reported_without_the_password`, `owasp_llm02_the_key_never_appears_in_errors_or_debug_output` |
| T | A phone number or topic injects into a command or URL | E.164 numbers only, one path segment for ntfy topics, no shell | `route_b_never_puts_an_unchecked_number_on_the_command_line`, `route_a_refuses_a_number_that_is_not_e164`, `ntfy_refuses_a_topic_or_sequence_id_that_is_not_one_path_segment`; Opengrep rule `kotev-no-shell-command` |
| I | Mail or Mode B text crosses the network in clear | TLS off the loopback address | `plaintext_smtp_is_refused_off_the_loopback_address`, `mode_b_needs_https_except_on_this_pc` |
| I | Any other outgoing traffic | An automated test that watches outgoing traffic on every build (NFR Privacy) | No test yet |

## B7. The PC's disk and its OS users

| | Threat | Control | Proof |
|---|---|---|---|
| I | A stolen laptop exposes the store | SQLCipher store with a key from the OS keystore, plus OS disk encryption (FR-101) | `the_file_on_disk_is_unreadable_without_the_key`, `a_key_survives_the_keystore_round_trip`. Disk-encryption check at activation: no test yet. App lock: no test yet. |
| I | Keys leak through memory dumps or debug output | Keys print as redacted and are wiped on drop | `a_content_key_is_wiped_when_dropped`, `keys_and_shares_print_as_redacted_and_are_wiped_on_drop`, `a_private_key_prints_as_redacted` |
| I | Tender content, file names or paths reach a log | Logs carry identifiers only | Opengrep rules `kotev-no-content-in-log-fields` and `kotev-instrument-must-skip-all`; `print_stdout` and `print_stderr` denied by the workspace lints |
| T | Someone edits the local audit log or event store | Triggers refuse edits, and the hash chain catches a forced edit | `c_14_a_direct_edit_is_refused_and_a_forced_one_is_caught`, `t_01_a_stored_event_cannot_be_edited_or_deleted`, `t_02_an_audit_row_that_does_not_extend_the_chain_is_refused` |
| I | A departing key holder keeps their index | Revoke the key, rotate tender keys, wipe the local index ([runbook](../runbooks/lost-or-departed-laptop.md)) | Rotation: `uc_13_after_a_rotation_the_remaining_pcs_read_the_new_epoch`. Index wipe: no test yet. |
| I | A closed tender stays readable | Destroying the tender key shreds the Work Pack (C-15). The store zeroes the deleted key and empties its write-ahead log, and a pull of a shredded tender takes no grant back. Blocks the file system freed, and earlier backups of the store file, are outside this control. | `uc_12_fr_88_deleting_a_tenders_keys_makes_its_events_and_files_unreadable`, `fr_23_after_a_shred_no_page_of_the_store_file_and_no_log_frame_holds_the_key`, `fr_23_fr_88_after_a_shred_a_pull_cannot_decrypt_the_work_pack_and_the_vault_holds_no_key` |
| D | The Authority's PC is lost | 2-of-3 Shamir recovery kit. Every tender key is also granted to the recovery slot, so two shares give back every epoch on a new PC ([runbook](../runbooks/replace-the-authority-pc.md)). | `uc_13_any_two_of_the_three_shares_rebuild_the_key`, `uc_13_one_share_alone_rebuilds_nothing`, `two_good_shares_are_refused_against_another_keys_fingerprint`, `uc_13_two_shares_of_the_recovery_kit_reopen_every_epoch_of_a_tender_on_a_new_authority_pc` |

## B8. Release channel to the PC

| | Threat | Control | Proof |
|---|---|---|---|
| T | A tampered update installs | The Tauri updater refuses an unsigned update | No test yet. The shell is not built. |
| T | A tampered model pack or Reference Library bundle loads | Signed manifests with pinned hashes. The app refuses an unsigned pack or a hash mismatch. | Model files: the `owasp_llm03_*` tests in B3. Pack manifest signatures: no test yet. |
| S | A client cannot tell who built an installer | Authenticode signatures, SHA-256 checksums, CycloneDX SBOMs and cosign-signed provenance ([ADR-0010](../adr/ADR-0010-supply-chain-and-release-signing.md)) | No release has been built. The cosign step is unconfirmed. |

## B9. Licence vendor to the PC

| | Threat | Control | Proof |
|---|---|---|---|
| S | A forged or edited licence | Ed25519-signed licence bound to one key and one device hash | `a_licence_signed_by_anyone_but_the_vendor_is_refused`, `changing_any_signed_field_breaks_the_signature`, `fr_70_a_licence_for_one_device_is_refused_on_another` |
| I | Activation leaks more than a key ID and a PC ID | The challenge code carries only the key ID and the device hash | `fr_70_the_challenge_code_carries_only_the_key_id_and_the_device_hash` |
| D | A malformed licence file crashes the app | Strict parsing that never panics | `arbitrary_bytes_never_panic_and_are_never_a_licence`, `a_good_file_with_any_stretch_overwritten_never_panics_and_is_never_accepted` |

## B10. Repository and CI to a release

| | Threat | Control | Proof |
|---|---|---|---|
| T | A compromised action or dependency enters the build | Actions pinned by commit SHA. cargo-deny, OSV-Scanner over three lockfiles, monthly reviewed updates. | CI jobs `supply-chain` and `static-analysis` (zizmor, actionlint) |
| I | A secret is committed | gitleaks before each commit and over the whole history in CI | `.gitleaks.toml`, CI job `supply-chain` |
| E | A pull request reaches the signing key | No `pull_request_target`. No secrets in pull-request jobs. Signing runs in the protected `release` environment on tags only. | zizmor in CI. The environment rule is a repository setting. |
| E | A crate gains network access it should not have | Only five crates may link a network client (ADR-0003) | `only the named crates may link a network client` in `scripts/check-boundaries.test.mjs`; Opengrep rule `kotev-network-outside-allowed-crates` |

## OWASP Top 10 for LLM Applications

The 2026 edition was published on 4 August 2026. This page has not yet been checked against its
text. The rows below use the risk names and IDs of the 2025 list, which the tests in
`kotev-ai` also use (`owasp_llm01_*` and so on). When someone reads the 2026 list, they update
the IDs here and in [ADR-0012](../adr/ADR-0012-standards-baseline-november-2026.md).

| 2025 risk | Applies to KotevIQ | Where above |
|---|---|---|
| LLM01 Prompt injection | Yes. Every tender and every source file is untrusted text. | B3 |
| LLM02 Sensitive information disclosure | Yes, through Mode B and logs | B6, B7 |
| LLM03 Supply chain | Yes. Model files ship in packs. | B3, B8, B10 |
| LLM04 Data and model poisoning | Partly. No model is trained or fine-tuned on client data. Success Log learning is not built. | [Model card](../MODEL_CARD.md) |
| LLM05 Improper output handling | Yes. Output is data checked against a schema and rules. | B3 |
| LLM06 Excessive agency | Low. The model has no tools and sets no status. | B3 |
| LLM07 System prompt leakage | Low. System prompts hold no secret. | none |
| LLM08 Vector and embedding weaknesses | Partly. Each PC's index stays on that PC and is never synced. Embedding replies are checked. | B5; `embeddings_that_do_not_match_the_input_are_refused`, `an_embedding_of_the_wrong_width_or_not_finite_is_refused` |
| LLM09 Misinformation | Yes. A wrong "met" can lose a bid. | B3 |
| LLM10 Unbounded consumption | Yes, on a laptop's CPU and memory. Replies are size-bounded. The indexing CPU budget has no test yet. | B3 |

## OWASP Top 10 for Agentic Applications

KotevIQ has no agent. The model calls no tools, keeps no memory between requests, and cannot
act. Its output is data that rules check and a person accepts. Three of the agentic risks still
apply in a reduced form:

- **Goal hijack through injected text.** This is prompt injection (B3). The controls are the
  same.
- **Over-trust by the person approving.** A busy Authority may accept suggestions without
  reading them. Each insertion shows its source in one click, and the specification's
  evaluation targets zero confident wrong "met" answers. No test yet proves the one-click
  source view in the shell. The interface test
  `shows each requirement's status and opens its source clause and page in one click` covers
  the readiness view.
- **Cascading failure.** A wrong extraction flows into readiness and the Action Bucket. The
  mandatory gate (FR-41) and the quote check (C-03) stop the worst case. A blind evaluation on
  golden tenders measures the rest. Its harness, in `eval/`, does not run yet.

The agentic list's risk names above are paraphrased. Check them against the published list.
