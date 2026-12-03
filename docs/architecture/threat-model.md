# Threat model

This page lists the threats to KotevIQ by trust boundary, using STRIDE, and maps each threat to
its control and to the test or gate that proves the control. It also maps the threats to the
OWASP Top 10 for LLM Applications and the OWASP Top 10 for Agentic Applications. The
specification asks for this page to be reviewed at each release (section 9, "Security by design").

It describes the tree on 2026-11-27. "No test yet" means no test proves the control today; the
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
| I | The app reads folders the user did not choose | Scan only selected folders. Skip personal, family and banking folders by default. Folder names compare folded for case, accents and Unicode form, and a name that looks personal is skipped until the user selects it. Refuse relative and climbing paths. | `fr_10_nothing_is_scanned_until_the_user_selects_a_folder`, `fr_10_selected_folders_are_scanned_and_nothing_outside_them`, `fr_10_personal_family_and_banking_folders_are_skipped_by_default`, `fr_10_an_exclusion_holds_whatever_the_case_or_unicode_form_of_the_path`, `fr_10_a_folder_whose_name_looks_personal_is_skipped_until_the_user_selects_it`, `fr_10_a_path_that_is_relative_or_climbs_out_is_refused` |
| E | The app gets past a password or an access control | Pre-flight reports a protected file. The parser never tries to open it. | `fr_80_a_password_protected_file_is_reported_by_preflight_and_denied_by_parse` |
| T | The app alters, moves or deletes a source file | Read-only access to source files | No test yet |
| T | A crafted file crashes or takes over the parser | The worker is a separate process on stdio with no network port. Its replies are untrusted (B2). The Word reader refuses XML nested deeper than 256 elements. | `test_a_small_file_of_unclosed_paragraphs_is_refused_before_it_fills_memory`, `test_xml_nested_deeper_than_any_word_document_is_refused`. Fuzzing of the parser: no test yet |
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
| T | The engine claims evidence it does not have | "Met" needs attached, unexpired evidence (C-04). Decoys answer "not found". A question gets a status only from a clause about the same kind of document. | `c_04_met_without_evidence_scores_zero`, `t_wrong_met_a_question_about_another_kind_of_the_same_document_is_not_found`, `t_wrong_met_met_with_only_expired_evidence_answers_not_met`, `uc_14_a_decoy_question_is_answered_not_found` |
| T | A suggestion inserts a fact its source does not hold | Every suggestion needs a source it was given. Every figure with its multiplier and unit, every named body or client, and at least half the key words of every claim must appear in a cited source (C-09, ADR-0025). The check is rule-based: a sentence that reuses a source's words to say something else passes it. | `c_09_a_suggestion_with_no_source_or_a_source_it_was_not_given_is_discarded`, `fr_34_a_suggestion_whose_figure_is_not_in_its_source_fails_coverage`, `fr_34_a_body_or_client_named_in_no_cited_source_fails_coverage`, `fr_34_a_claim_whose_key_words_are_in_no_cited_source_fails_coverage`, `fr_34_a_figure_keeps_its_multiplier`, `c_09_a_suggestion_that_failed_a_check_is_never_accepted` |
| S | Another local process poses as `llama-server`, or calls it | Loopback only, a random port and a per-session key | `the_sidecar_listens_on_loopback_at_the_given_port_and_serves_the_verified_model`. That `llama-server` refuses a caller without the key: no test yet. |
| T | A tampered model file is loaded | Each model file is pinned by size and SHA-256. An unset hash refuses to load. | `owasp_llm03_a_tampered_model_is_refused`, `owasp_llm03_a_model_of_the_wrong_size_is_refused_before_hashing`, `owasp_llm03_an_unset_hash_refuses_to_load_instead_of_skipping_the_check` |
| E | Model output takes an action | The model calls no tools and decides nothing. Only the Authority key decides a suggestion (C-10). | `c_10_only_the_authority_decides_a_suggestion` |

## B4. Web view to the core

| | Threat | Control | Proof |
|---|---|---|---|
| E | Script in the web view, for example from rendered document text, calls privileged commands | One capability file per window with explicit labels, a strict CSP with no remote origins and no `frame-src` of its own (frames fall back to `default-src` plus Tauri's isolation origin, ADR-0036), `freezePrototype`, the isolation pattern, and calls only through generated bindings. The enrolment commands `this_pc` and `pin_authority` are granted to the main window only; the isolation hook passes `pin_authority` only with a JSON array of at most 65,536 integers from 0 to 255 and a code of 32 letters and digits, and `pin_authority` refuses a directory over 64 KiB before the core reads it (ADR-0039) | `adr_0039_passes_the_enrolment_commands_with_directory_bytes_and_a_32_symbol_code`, `adr_0039_reroutes_a_directory_that_is_not_bytes_or_is_over_64_kib_and_a_code_of_another_shape`, `adr_0015_a_file_over_the_directory_size_limit_is_refused_as_invalid_and_pins_nothing`. Capability lint: no test yet. The shell has run only on Linux (ADR-0036); on Windows and macOS it is not built. |
| S | Script in the web view pins a directory of its choosing by computing the code from the directory's own key | Only the CSP, `freezePrototype`, the isolation pattern and the navigation lock keep foreign script out. The core cannot tell a typed code from a computed one, so this is a residual risk (ADR-0039) | None: the threat is inherent to a code typed into the web view |
| I | A path or file name reaches the web view | The web view gets display strings, never raw paths. The interface refuses unknown fields. | `no_type_in_the_bindings_has_a_path_field`, `c_19_refuses_a_field_it_does_not_know_such_as_a_path`, `c_19_refuses_a_display_name_that_is_a_path` |
| T | The interface shows data that contradicts the core | Replies are validated against the contract before display. The section workspace receives its section's score lines from the core, exactly as the desk does, and derives no reason of its own (ADR-0038) | `refuses a reply that breaks the contract instead of showing it`, `fr_40_refuses_a_band_that_disagrees_with_its_score`, `fr_41_refuses_an_unblocked_tender_with_an_open_gate`, `c_05_a_lead_sees_their_section_scored_exactly_as_the_desk_scores_it`, `c_05_the_workspace_shows_the_cores_verdict_even_where_a_date_looks_expired`, `c_11_refuses_a_workspace_scored_for_another_section` |
| R | The interface makes a privacy claim the product cannot keep | One constant holds the approved sentence. Retired claims fail a test. | `the privacy claim lives in one constant and nowhere else`, `no locale file or component uses a retired claim` |

## B5. PC to the Work Pack host

| | Threat | Control | Proof |
|---|---|---|---|
| S | A device outside the directory writes an event, or claims another key or office | Each envelope is signed with the device's Ed25519 key. `open` refuses an author the signed directory does not list with exactly that device, key and office, and entries never change once listed (ADR-0032) | `an_envelope_from_an_unregistered_device_is_refused`, `an_envelope_signed_by_a_key_other_than_the_registered_one_is_refused`, `open_refuses_an_author_the_directory_does_not_list_with_exactly_that_key_and_office`, `a_newer_directory_may_change_only_the_status_of_a_listed_entry` |
| T | Someone with access to the folder or bucket changes a stored object, or files a second validly signed event under an existing name | Every name is the hash of what it names (ADR-0030). `open` refuses a body that does not hash to its name and a name that does not hash from the clear fields, before any key is used. A section object's name is the SHA-256 of its bytes, checked on push, on pull and by the host. Signatures over the envelope and AEAD over the content remain | `c_07_no_single_changed_byte_of_a_stored_envelope_is_accepted`, `altering_any_field_without_the_signing_key_is_refused`, `f3_open_refuses_a_validly_signed_body_under_a_name_it_does_not_hash_to`, `f3_an_overwritten_file_in_the_shared_folder_is_refused_and_no_name_holds_two_events`, `f6_an_object_is_refused_under_a_version_id_it_does_not_hash_to`, `f6_f3_a_host_refuses_bytes_under_a_name_that_is_not_their_hash`, `an_envelope_moved_into_another_work_pack_is_refused` |
| D | A key holder reuses a real event's or version's name in a decoy Work Pack so a PC that pulls the decoy first can never store the real one | Names cover the Work Pack, and the store keys events, section files and every read model by Work Pack (ADR-0030) | `f5_an_event_name_held_in_another_work_pack_never_keeps_the_real_event_out`, `f5_a_decoy_work_pack_reusing_a_tenders_ids_keeps_none_of_the_real_tender_out`, `f6_a_version_name_kept_in_another_work_pack_never_shows_that_packs_draft` |
| T | A replayed or duplicated event, or a different arrival order, changes state | The state is a function of the set of events held: one name is one content (ADR-0030), and any order or split gives the same fold, store rows and tombstone (ADR-0032) | `i1_convergence_holds`, `receiving_the_same_events_twice_changes_nothing` |
| E | A team key writes outside its section, or a synced event breaks a rule | One `apply` judges every event. A refused event is stored, reported and not applied. | `c_11_a_team_key_publishes_only_into_its_own_section`, `a_synced_event_that_breaks_a_rule_is_stored_reported_and_not_applied` |
| E | A revoked or replaced PC keeps reading or writing | The Authority marks the PC inactive in the signed directory and the sequencer rotates the tender key. The PC is granted no key for the new epoch. It keeps exactly the events in the rotation's causal past, refused or applied, and every later event of it is `Removed` on every PC (ADR-0013, ADR-0032) | `e_07_a_device_rotated_out_can_no_longer_write`, `i5_removal_keeps_the_past_holds`, `f1_rotating_out_a_pc_that_once_had_an_event_refused_keeps_everything_it_wrote`, `uc_16_a_successor_pc_reads_the_whole_history_and_the_replaced_pc_is_cut_off_from_the_new_epoch`, `uc_13_a_removed_device_cannot_open_an_envelope_of_the_new_epoch` |
| T | A removed or stolen PC dates an event, a withdrawal, a shred or a rotation before the rotation that removed it, or before its own earlier events | Removal is by causal past, not by clock or count: an event the rotation had not seen is `Removed` whatever time it claims. Only the sequencer rotates, so a stolen non-sequencer PC cannot rotate at all, and a stolen sequencer is replaced by a take-over attested by the recovery key that removes its events after `keep` (ADR-0031, ADR-0032) | `i5_removal_keeps_the_past_holds`, `n6_a_take_over_keeps_what_keep_names_and_removes_the_thiefs_later_rotation`, `n7_a_stolen_authority_pc_cannot_seize_the_tender_without_the_recovery_key_and_can_be_removed`, `n8_a_stolen_non_sequencer_authority_pc_cannot_close_the_tender` |
| R | A removed PC writes on, naming an event nobody holds so its events wait instead of counting as removed | A waiting event of a removed device is reported as removed, and N-17 rises (ADR-0042) | `n_17_a_removed_pc_that_names_a_missing_event_is_still_reported` |
| T | A PC writes a second continuation of its own history to put a new event in place of one another PC relied on | There are no sequence numbers to reuse. Both continuations are events; inside a batch the sequencer's order decides, and nothing a non-sequencer PC adds changes a batch. The fork is reported with both events (ADR-0032) | `f2_a_fork_of_one_pcs_history_leaves_no_honest_event_waiting_and_never_silences_the_authority`, `f2_a_late_fork_named_by_the_insiders_other_pc_or_its_own_next_event_withdraws_nothing`, `f7_a_copy_an_honest_pc_was_made_to_build_on_never_takes_the_originals_place`, `i4_no_self_serving_choice_holds` |
| D | A key holder writes an event with an extreme time to freeze the tender or move a deadline | No clock value orders anything. An event's time is its own claim bounded by the spine events around it, so a claim moves only its own event. A wrong sequencer clock can still move deadlines until the clock alert is acted on (ADR-0032). The clock alert discounts a PC's own absence and raises on every PC when the Authority's clock is more than a day behind or ten minutes ahead (ADR-0042) | `n4_a_sequencer_clock_a_month_ahead_bounds_later_events_below_and_the_creation_bounds_none`, `n9_the_spine_event_that_closes_a_batch_bounds_its_events_above`, `n10_an_offline_members_event_keeps_its_own_time_when_no_later_spine_event_is_in_its_past`, `n_19_one_wrong_clock_cannot_move_the_median_but_the_authoritys_raises_the_alert`, `f5_n_19_is_not_raised_on_a_pc_with_a_right_clock_that_takes_events_late` |
| E | A key holder writes a second `TenderCreated`, dated before the real one, that names itself owner of every section | The Work Pack ID is the full SHA-256 name of the creation event (ADR-0030). A second, different creation event has another Work Pack ID, and `seal` and `open` refuse a creation event outside its own Work Pack | `f7_a_second_creation_event_cannot_be_sealed_or_opened_into_the_first_ones_work_pack`, `f7_a_second_creation_event_opens_another_work_pack_and_cannot_take_over_the_tender`, `c_a_second_creation_event_opens_a_work_pack_of_its_own_never_the_first_ones` |
| E | A department lead supersedes or withdraws another department's requirement, so a pass/fail gate opens | Only the Bid Manager or the Authority may supersede or withdraw a requirement, and only for an addendum document (`AddendumRequired`, kept from ADR-0024 rule E). Any key holder still adds documents and requirements (FR-01). | `e_only_those_who_run_the_bid_take_a_requirement_off_the_list_and_only_for_an_addendum` |
| T | Two PCs judge one event differently because their operating systems hold different time-zone databases | A zone name parses, and a date is computed, from the zone database bundled with the app only (ADR-0024, rule G) | `g_zone_rules_come_from_the_database_bundled_with_the_app_not_from_the_operating_system` |
| E | The host adds a device of its own to the device directory, or serves an older directory in which a revoked PC is still active | A PC accepts a directory only under the Authority key it pinned, and never below the serial it holds. A refused directory is reported and not adopted (ADR-0016). | `adr_0016_a_directory_signed_by_any_other_key_is_refused_and_reported_while_the_rest_of_the_pull_proceeds`, `adr_0016_an_older_directory_served_again_is_refused_and_the_revoked_pc_stays_out`, `adr_0016_only_the_authority_device_stores_a_directory_it_signed_under_the_serial_it_signed` |
| S | The host presents its own key as the Authority's when a PC enrols | The key holder confirms the Authority key's short code with the Authority before the PC pins it. Replacing a pinned key needs an explicit confirmation, which is audited (ADR-0015). | `adr_0015_enrolment_with_a_wrong_fingerprint_refuses_and_pins_nothing`, `adr_0015_re_enrolment_without_the_explicit_confirmation_refuses_and_with_it_is_written_to_the_audit_log` |
| E | A member device, or the host, hands out a tender key of its own making | A key travels only in a signed grant. A PC keeps the key of epoch 1 only from the device the Work Pack ID is derived from, whose grant carries the creation nonce, or from the Authority's device. It keeps the key of a rotated epoch only when the Authority's device granted it. A slot filled by anyone else is refused and reported. The hosted API stores a grant only when a device of the Work Pack signed it for exactly that path (ADR-0024, rule C). | `c_the_first_key_comes_from_the_creator_or_the_authority_and_a_later_key_only_from_the_authority`, `c_a_key_of_an_insiders_own_making_in_another_pcs_first_slot_is_refused_and_reported`, `e_07_a_revoked_pc_gets_no_key_of_the_new_epoch_and_a_later_key_from_anyone_but_the_authority_is_refused`, `a_key_grant_is_refused_unless_a_device_of_the_workpack_signed_it_for_exactly_that_path` |
| I | The host reads content | Content is encrypted on the PC with keys the organisation holds. The host sees ciphertext and the clear fields of `EventMeta`. | `a_changed_key_nonce_associated_data_or_ciphertext_does_not_open`, `c_19_the_sync_event_schema_is_exactly_this_reviewed_field_list`, `c_19_an_object_name_is_built_only_from_identifiers` |
| I | Unpublished work leaves the PC | A section is private until its owner marks it publishable (FR-86) | `fr_86_a_section_is_private_until_its_owner_marks_it_publishable`, `fr_86_nothing_is_published_from_a_section_marked_private` |
| R | An author denies writing an event | Signed events and the hash-chained audit log (C-14) | `c_14_editing_any_field_breaks_the_chain_at_that_record`, `c_14_the_audit_log_of_a_whole_bid_verifies_and_names_each_action` |
| D | Ransomware encrypts the shared folder | Immutable, signed version files, and a full copy of the events on every PC | Immutable `put` in the transport: no test yet. `kotev-sync` is not built. |

[ADR-0032](../adr/ADR-0032-fold-a-tender-along-the-sequencers-spine.md) leaves these limits on
what a key holder with a modified client can do. An executable model attacked each one before the
fold was built and could not remove it:

- An author that shows different copies of a statement to different PCs before they sync can
  cause honest work built on the losing copy to be refused. It cannot do so once another PC's
  reliance on one copy is in a batch, and every PC reports the fork with both signed events.
- The sequencer chooses the order inside every batch it closes, and so which of two conflicting
  statements stands. A sequencer that forks its own chain can change verdicts already marked
  Final on the losing branch; every PC reports it.
- Two concurrent changes of sequencer can change Final verdicts; every PC reports it.
- Whoever can delete from the shared folder can delay finality on other PCs for as long as they
  keep deleting.
- A wrong sequencer clock can move deadlines until someone acts on the clock alert.
- A compromised recovery key can take over or delete any tender.
- Until the envelope reads the recovery attestation (the next unit), a lost sequencer PC cannot be
  replaced across PCs.
- "Met needs evidence" rests on an evidence pointer that other PCs cannot check. This is by
  design, because evidence never leaves the PC.
- The creator is known by derivation and not by its status in the directory. A removed creator
  PC that can still write to the Work Pack can fill the first key slot of a PC added afterwards,
  for the tenders it created, before the Authority does. That PC then cannot read those tenders.
  This denies access and discloses nothing.
- The cap on the directory at signing is the Authority client's own check. Other PCs can only
  refuse more than seven active devices.
- A UUIDv7 leaves 74 bits for the digest in a Work Pack ID. Writing a creation event for someone
  else's Work Pack needs a second preimage of those bits.
- Any key holder may still add a requirement to any section (FR-01). A lead can add a pass/fail
  requirement to another section and so block its gate until the Authority acknowledges it.
  Every PC sees it.

## B6. PC to alert processors and the Mode B provider

| | Threat | Control | Proof |
|---|---|---|---|
| I | An alert carries tender content | External alerts carry exactly the title, the deadline and the days remaining (C-12) | `c_12_an_external_payload_has_exactly_the_three_allowed_fields`, `c_12_an_email_carries_only_the_title_the_deadline_and_the_days_left`, `c_12_a_milestone_entry_carries_no_milestone_detail` |
| T | The app and the headless reminder run send one reminder twice, or a crash leaves a reminder unsent | Each send is claimed by a compare-and-swap in the store before it leaves, only the claim holder records it, and a claim lapses after five minutes so a crashed run is taken over. A duplicate after a crash is accepted; a miss is not (ADR-0029) | `e_10_two_senders_on_one_store_file_claim_a_reminder_and_exactly_one_wins`, `e_10_a_crash_between_the_claim_and_the_record_sends_the_reminder_again_after_the_claim_lease` |
| I | The reminder log keeps a message or an address | The log has no column for either, and the attempt type has no field for them | `c_12_the_reminder_tables_have_no_column_for_a_message_or_an_address`, `c_12_the_reminder_log_holds_neither_the_message_nor_the_address` |
| I | Mode B sends a CV or another client's price | Mode B needs the lock off, a verified no-retention provider, no "never send" item, redaction passed and the preview confirmed (C-13). The permit holds the hash of the confirmed excerpt and the verified provider record, cannot be copied, lives 60 seconds and is spent by one send. Only the excerpt hash is logged. | `c_13_each_missing_condition_refuses_the_send`, `c_13_a_permit_older_than_its_lifetime_or_dated_ahead_of_the_clock_sends_nothing`, `c_13_a_permit_for_another_provider_sends_nothing`, `c_13_a_permit_covers_only_the_excerpt_the_user_confirmed`, `c_13_the_send_log_record_holds_the_excerpt_hash_and_never_the_excerpt`, `fr_71_the_mode_a_lock_overrides_everything`, `fr_102_a_provider_without_a_verified_contract_is_refused` |
| I | Document text leaves in the system prompt or the schema, outside what the user confirmed | A `CloudRequest` takes the system prompt and schema as compile-time text only. A deliberate `String::leak` still gets past the type. | The `compile_fail` examples on `CloudRequest` in `crates/kotev-ai/src/cloud.rs` |
| I | A Mode B send goes to an address the verified contract does not cover | The provider record holds its address and model. The client is built from the record, and the permit must equal it. DNS and TLS still decide where the host name leads. | `fr_102_a_permit_sends_only_to_the_address_and_model_its_verified_record_names`, `fr_102_a_client_is_built_only_for_a_provider_verified_with_its_address_and_model` |
| R | A Mode B send leaves no record | The send writes its row through `ExternalSendLog` before the request leaves, and a failed write stops the send. The log adapter is trusted, and the store does not implement it yet. | `c_13_no_row_no_send_a_send_log_that_cannot_be_written_stops_the_request`, `c_13_a_send_the_provider_failed_still_has_its_record` |
| I | Mode A sends anything off the PC | Mode A refuses any address that is not on this PC | `fr_71_mode_a_refuses_any_address_off_this_pc` |
| I | Credentials or recipients appear in an error | Errors carry a kind and a fixed string | `route_a_never_puts_the_password_or_the_recipient_in_an_error`, `a_refused_login_is_reported_without_the_password`, `owasp_llm02_the_key_never_appears_in_errors_or_debug_output` |
| T | A phone number or topic injects into a command or URL | E.164 numbers only, one path segment for ntfy topics, no shell | `route_b_never_puts_an_unchecked_number_on_the_command_line`, `route_a_refuses_a_number_that_is_not_e164`, `ntfy_refuses_a_topic_or_sequence_id_that_is_not_one_path_segment`; Opengrep rule `kotev-no-shell-command` |
| I | Mail or Mode B text crosses the network in clear | TLS off the loopback address | `plaintext_smtp_is_refused_off_the_loopback_address`, `mode_b_needs_https_except_on_this_pc` |
| I | A gateway password leaves through a proxy, or in clear to a public host | The notify client ignores system proxies. Plain `http` goes only to a loopback or private-network IP address, never to a host name. A private address is not proof of the office network. | `routes_never_send_through_a_system_proxy`, `plain_http_goes_only_to_this_pc_or_an_office_network_address` |
| I | Any other outgoing traffic | An automated test that watches outgoing traffic on every build (NFR Privacy) | No test yet |

## B7. The PC's disk and its OS users

| | Threat | Control | Proof |
|---|---|---|---|
| I | A stolen laptop exposes the store | SQLCipher store with a key from the OS keystore (DPAPI, the macOS Keychain, or on a Linux developer build the login keyring through the Secret Service, ADR-0036), plus OS disk encryption (FR-101) | `the_file_on_disk_is_unreadable_without_the_key`, `a_key_survives_the_keystore_round_trip`. Disk-encryption check at activation: no test yet. App lock: no test yet. |
| I | Another program of the same Linux user reads the store key or the device identity, from the login keyring or from the unencrypted hop on the session bus | Accepted, as ADR-0020 accepts it for DPAPI: the keyring answers any program of the user anyway. Items are filed under the data folder, so two data folders never share a key. Disk encryption and the app lock remain necessary (ADR-0036) | `adr_0020_on_linux_the_app_starts_with_its_keys_in_the_secret_service_and_none_in_a_file`, `adr_0020_on_linux_with_no_secret_service_the_app_refuses_to_start` |
| I | Keys leak through memory dumps or debug output | Keys print as redacted, are wiped on drop, and the rebuilt recovery key and its shares are held on the heap so a move leaves no copy (ADR-0042) | `a_content_key_is_wiped_when_dropped`, `keys_and_shares_print_as_redacted_and_are_wiped_on_drop`, `a_private_key_prints_as_redacted`, `a_rebuilt_key_and_its_shares_keep_their_bytes_in_one_place_when_moved` |
| I | A copy of the rebuilt recovery key stays in the stack memory of the PC after a ceremony | Every ceremony runs through one function that wipes the key and overwrites 64 KB of the stack below its caller when the ceremony returns (ADR-0043). Registers and heap copies inside the share library are not covered | `uc_13_and_fr_88_a_ceremony_leaves_no_copy_of_the_recovery_key_or_a_share_on_its_stack`, `uc_13_a_key_recovery_that_fails_with_the_folder_out_of_reach_leaves_no_copy_of_the_recovery_key_on_its_stack` (Linux only) |
| I | Tender content, file names or paths reach a log | Logs carry identifiers only | Opengrep rules `kotev-no-content-in-log-fields` and `kotev-instrument-must-skip-all`; `print_stdout` and `print_stderr` denied by the workspace lints |
| T | Someone edits the local audit log or event store | Triggers refuse edits, and the hash chain catches a forced edit | `c_14_a_direct_edit_is_refused_and_a_forced_one_is_caught`, `t_01_a_stored_event_cannot_be_edited_or_deleted`, `t_02_an_audit_row_that_does_not_extend_the_chain_is_refused` |
| I | A departing key holder keeps their index | Revoke the key, rotate tender keys, wipe the local index ([runbook](../runbooks/lost-or-departed-laptop.md)) | Rotation: `uc_13_after_a_rotation_the_remaining_pcs_read_the_new_epoch`. Index wipe: no test yet. |
| I | A closed tender stays readable, from the Work Pack or from the store on a PC | Destroying the tender key shreds the Work Pack (C-15). Each PC also removes the tender. Once none of its events waits in the outbox, one store transaction deletes its events, outbox rows, read models, content keys and section files, and writes a tombstone of the Work Pack ID and the shred time. The store purges only with the `Shredded` proof that the fold makes, so the purge cannot depend on which events arrived first (ADR-0032). The PC that writes the shred keeps the tender until that event is uploaded, because it is sealed under the tender's key. Section versions, sealed and decrypted, live in the encrypted store, never in plain files. The store zeroes deleted rows and empties its write-ahead log. A tombstoned Work Pack takes no event, key or file again (ADR-0024, rule F). Blocks the file system freed, and earlier backups of the store file, are outside this control. | `uc_12_fr_88_deleting_a_tenders_keys_makes_its_events_and_files_unreadable`, `fr_23_after_a_shred_no_page_of_the_store_file_and_no_log_frame_holds_the_key`, `fr_23_fr_88_after_a_shred_no_page_of_the_store_holds_the_title_a_requirement_quote_a_draft_or_a_key`, `fr_23_fr_88_after_a_shred_a_pull_cannot_decrypt_the_work_pack_and_the_pc_holds_no_key_event_or_draft_of_it` |
| D | One person, or a stolen Authority PC, destroys a tender before it is due | A retention shred is final only with a confirmation from the PC that wrote the tender's creation, never one that held the sequencer role on the request's spine, with another key, written at or after the retention date by its own clock (ADR-0044); a stolen Authority PC can list a PC under any key but cannot change the creation. An honest PC confirms only after a pull and when its own clock is past the longer of the close's retention and its own policy's, counted from when it first held the close (ADR-0035). An early shred needs the recovery key from two of three shares (ADR-0031, ADR-0032, ADR-0034) | `c15_a_retention_shred_needs_a_confirmation_from_another_person_not_only_another_device`, `a_back_dated_close_by_the_sequencer_does_not_get_this_pcs_confirmation`, `fr_88_a_stolen_authority_pc_alone_cannot_destroy_an_open_tender_with_a_zero_day_close`, `fr_88_an_early_shred_with_two_shares_purges_on_every_pc_and_one_without_them_purges_nowhere`, `c2_a_retention_shred_is_not_final_while_the_confirmation_is_written_before_retention`, `c1_a_lost_authority_pcs_early_shred_after_the_take_over_is_removed_and_shreds_nothing`, `i2_monotone_shred_holds`, `s1_a_thiefs_zero_day_shred_confirmed_by_a_puppet_it_listed_purges_no_pc`, `s1_a_puppets_confirmation_of_the_thiefs_zero_day_shred_purges_nothing_before_the_take_over`, `s1_a_puppets_confirmation_of_the_thiefs_zero_day_shred_purges_nothing_after_the_take_over`, `s1_only_the_pc_that_created_the_tender_writes_a_retention_confirmation` |
| D | The Authority's PC is lost | 2-of-3 Shamir recovery kit. Every tender key is also granted to the recovery slot, so two shares give back every epoch on a new PC. The new PC takes over each tender with a take-over the recovery key attests; the thief's later events then count for nothing on any PC ([runbook](../runbooks/replace-the-authority-pc.md), ADR-0034) | `uc_13_any_two_of_the_three_shares_rebuild_the_key`, `uc_13_one_share_alone_rebuilds_nothing`, `two_good_shares_are_refused_against_another_keys_fingerprint`, `uc_13_two_shares_of_the_recovery_kit_reopen_every_epoch_of_a_tender_on_a_new_authority_pc`, `uc_13_a_lost_sequencer_is_replaced_with_two_shares_and_the_thiefs_later_events_change_nothing_on_any_pc` |
| E | A thief holding the stolen sequencer hands the role to a puppet Authority device, takes it back, or rotates the successor's device out before the take-over, so its acts after the loss keep counting | A take-over's `keep` may be any spine event in its own past; the spine is cut back to it, every device that held the role after it is removed, and a removal the take-over cuts back over does not count against its writer. A take-over belongs to `from`'s tenure in its own past (ADR-0041) The app takes over from the sequencer of its own view, with one take-over (ADR-0043). Admitted: a cut back also removes an honest Authority device the thief handed the role to (ADR-0044, H1). | `uc_13_a_take_over_keeping_the_stolen_pcs_last_event_cuts_its_hand_over_to_a_puppet_and_all_after_it`, `uc_13_a_thief_that_rotates_the_successors_device_out_first_cannot_stop_the_take_over`, `f2_a_take_over_belongs_to_the_tenure_of_from_in_its_own_past`, `uc_13_a_take_over_from_the_sequencer_this_pc_sees_cuts_a_thiefs_hand_over_to_a_puppet_on_every_pc`, `uc_13_a_thief_that_rotates_the_new_pc_out_first_still_loses_everything_after_the_kept_event`, `h1_admitted_a_cut_back_removes_an_authority_device_the_thief_handed_the_role_to` |
| E | A thief holding the stolen Authority PC lists a puppet member whose events after the loss keep counting after the take-over | A take-over names further PCs to remove with the same cut; the successor's software proposes the lost PC and every PC whose first event came after the loss, and the person confirms (ADR-0044) | `p1_a_take_over_removes_the_puppet_member_its_software_proposed_with_its_document`, `p1_a_cut_back_removes_the_puppet_member_it_names_as_well` |
| I | A take-over cuts the thief's key rotation and the successor's rotation reuses its epoch, so the thief reads what the team writes | A rotation never names an epoch any held event, key grant or vault key used, and makes a fresh key (ADR-0044) | `k1_after_a_take_over_cut_the_thiefs_rotation_the_successors_rotation_skips_its_epoch`, `k2_a_rotation_skips_an_epoch_that_only_key_grants_or_this_pcs_vault_used`, `k1_a_rotation_never_names_the_epoch_of_a_rotation_the_take_over_cut` |
| D | A thief or a puppet Authority writes thousands of hand-overs, so every fold on every PC takes seconds | The succession report skips changes a take-over saw and walks nothing with no take-over or fork held; walks search a device's own chain; walk work counts in invariant 9 (ADR-0044) | `c1_a_change_of_sequencer_an_accepted_change_saw_is_no_succession_conflict` |
| D | An Authority PC restored from a backup, whose last own event was lost everywhere, can never write again | A re-anchor: a take-over from itself, attested with two shares, keeps the spine tip; its lost event changes nothing if it returns (ADR-0041) The app offers it as `App::reanchor`, and refuses the sequencer's `continue_without_own_event` with `REANCHOR_INSTEAD` (ADR-0043). | `f9_a_restored_sequencer_whose_last_event_is_lost_everywhere_re_anchors_and_writes_on`, `f9_the_sequencer_re_anchors_with_two_shares_and_every_pc_accepts_it`, `f9_a_restored_sequencer_whose_last_event_is_lost_everywhere_re_anchors_with_two_shares_and_writes_on` |
| S | A thief holding the Authority's PC and its directory-signing key lists a recovery kit of its own and attests its own take-over or early deletion | The recovery key is pinned with the directory: adopting, enrolling again and a confirmed re-pin all refuse a directory that changes it. An attestation verifies only under the listed kit and only for its own event (ADR-0034). Consequence: the organisation cannot change its kit either | `uc_13_no_directory_after_the_pin_changes_the_recovery_key_even_under_the_pinned_key`, `fr_88_an_attestation_verifies_only_under_its_own_kit_and_only_for_its_own_event` |
| D | Someone deletes or overwrites events, section files, key grants, recovery grants or the directory in the shared folder | After each listing, every PC puts back the exact bytes it holds that the listing lacks, and the directory it holds. A PC that fetches bytes no registered device signed for their name sets them aside, so a holder puts them back. The Authority's PC grants again every key grant the listing lacks, after setting aside recovery grants no device signed. A PC that lacks the tender's key with no grant of it listed raises N-17 (ADR-0034, ADR-0042) | `an_object_deleted_from_the_folder_comes_back_at_the_next_sync_of_any_pc_that_holds_it`, `f7_one_deleted_key_grant_is_reported_and_granted_again`, `f8_one_overwritten_event_file_is_set_aside_and_put_back_whole`, `f8_an_overwritten_event_file_is_set_aside_by_the_pc_that_fetches_it_and_put_back_by_its_holder`, `a_deleted_or_overwritten_directory_is_put_back_by_a_pc_that_holds_it`, `a_deleted_or_overwritten_recovery_grant_is_granted_again_before_the_kit_is_needed` |
| T | A PC restored from a backup writes again over history it had already uploaded | The OS key store records the last own event a listing showed as uploaded; a write is refused until the store holds it again. Every PC also pulls a tender once after it starts, before its first write there, when the folder can be reached, so a record restored with the data folder on Windows no longer hides the PC's later events. A PC that cannot reach the folder still writes; every PC then reports the fork, and both branches count. On Windows a restored sequencer whose last event is lost everywhere is not refused; the runbook says to re-anchor (ADR-0034, ADR-0043) | `a_pc_restored_from_a_backup_does_not_fork_its_own_history`, `f10_a_restored_pc_whose_record_came_back_with_its_folder_pulls_before_its_first_write_and_does_not_fork`, `f10_the_sequencer_after_a_restart_writes_once_it_has_pulled_and_never_before`, `f10_a_restored_pc_that_cannot_reach_the_folder_still_writes_and_every_pc_reports_the_fork` |
| T | The window and the headless reminder run open one data folder at once, and one process's write of the own-history record undoes the other's, so the record moves back or is forgotten until the next pull | `App::open` takes an exclusive operating-system lock on `kotev.lock` in the data folder for as long as the app runs, and refuses a second process with `StartError::DataFolderInUse`. The lock ends with its process, a crash included (ADR-0045) | `adr_0045_a_second_app_on_one_data_folder_is_refused_until_the_first_closes`, `adr_0045_another_process_is_refused_while_one_holds_the_data_folder_and_a_crash_frees_it` |

## B8. Release channel to the PC

| | Threat | Control | Proof |
|---|---|---|---|
| T | A tampered update installs | The Tauri updater refuses an unsigned update | No test yet. CI builds the shell on Linux (`linux-shell`, ADR-0040), but no test signs or applies an update. |
| T | A tampered Linux package reaches a PC | KotevIQ releases no Linux package. The .deb and AppImage are unsigned debug builds for the builder's own machine, and the AppImage's tools download with no checksum check (ADR-0040) | None. Linux is not a release channel until a release job, pinned tool checksums, signing and a reachability analysis for glib exist. |
| T | A tampered model pack or Reference Library bundle loads | Signed manifests with pinned hashes. The app refuses an unsigned pack or a hash mismatch. | Model files: the `owasp_llm03_*` tests in B3. Pack manifest signatures: no test yet. |
| S | A client cannot tell who built an installer | Authenticode signatures, SHA-256 checksums, CycloneDX SBOMs and cosign-signed provenance ([ADR-0010](../adr/ADR-0010-supply-chain-and-release-signing.md)) | No release has been built. The cosign step is unconfirmed. |

## B9. Licence vendor to the PC

| | Threat | Control | Proof |
|---|---|---|---|
| S | A forged or edited licence | Ed25519-signed licence bound to one key and one device hash | `a_licence_signed_by_anyone_but_the_vendor_is_refused`, `changing_any_signed_field_breaks_the_signature`, `fr_70_a_licence_for_one_device_is_refused_on_another` |
| I | Activation leaks more than a key ID and a PC ID | The challenge code carries only the key ID and the device hash | `fr_70_the_challenge_code_carries_only_the_key_id_and_the_device_hash` |
| D | A malformed licence file crashes the app | Strict parsing that never panics | `arbitrary_bytes_never_panic_and_are_never_a_licence`, `a_good_file_with_any_stretch_overwritten_never_panics_and_is_never_accepted` |
| E | An organisation hands tender keys to more devices than its package has keys | `directory::sign` takes the licence package and refuses a list with more active devices than the package has keys (C-01). Each active device is one key (C-02). A directory does not name its package, so `directory::verify` refuses more than seven active devices (ADR-0024, rule H). | `c_01_a_directory_with_more_active_devices_than_the_package_has_keys_cannot_be_signed` |

## B10. Repository and CI to a release

| | Threat | Control | Proof |
|---|---|---|---|
| T | The shell or its Secret Service store breaks unseen | The linux-shell job runs clippy and the tests of `kotev-desktop --features shell`, then the Secret Service tests against a throwaway GNOME Keyring (ADR-0040) | CI job `linux-shell` |
| T | A tampered CLDR download changes the French city names | The generator pins cldr-dates-full 49.0.0 and its npm SHA-512 and refuses any other tarball; it reads JSON in memory, runs nothing, and its output is committed for review (ADR-0038) | `refuses a tarball whose hash is not the pinned one` |
| T | A compromised action or dependency enters the build | Actions pinned by commit SHA. cargo-deny over the Windows and macOS targets and over Linux with every feature, the shell's GTK tree included (ADR-0040), OSV-Scanner over three lockfiles, monthly reviewed updates. | CI jobs `supply-chain` and `static-analysis` (zizmor, actionlint) |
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
