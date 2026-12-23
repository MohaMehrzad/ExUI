# Local test output

## ExUI 0.4.0 · web build `80d13c9a791f`

Selected local output on 23 December 2026. The [verification record](VERIFICATION.md) explains the fixtures and coverage. Each of the two ignored Rust tests appears again in its own installed-CLI run. The browser counts cover the offline suite and native loopback suite respectively.

```text
visible GPT 9 efforts 53 matches snapshot True
Direct Gemini 15 Opus 3 Sonnet 3 composites 2 matches snapshot True
test result: ok. 183 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 2.42s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.58s
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 74 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.30s
test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.86s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.76s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 183 filtered out; finished in 0.66s
Tests  211 passed (211)
PASS trust and validation, Astra plan → Gemini report → Codex workspace → Astra review, exact history match
PASS resume, switch to Neon XHigh, GPT worker, handoff and Markdown export
PASS fixed roster, quoted file mention and peer review
PASS idempotent ratings, clearing, persistence, relevant planner feedback and native workspace edits
PASS native approval, denial and no stale review after changed instructions
PASS no workspace after worker failure, review fallback without replay, recorded outcomes
PASS Astra auto-assigns Sonnet and Opus via Antigravity, Neon uses pinned GPT and Claude, peer review and ratings
PASS six distinct specialists, five independent assignments in parallel and one review of all five
PASS blocked and unable outcomes cannot authorize a workspace turn
PASS multi-part work gets two producers, independent critique, one workspace and verification across three families
PASS repeated GPT assignments, effort variants and separate feedback
PASS checkpoint, independent peer consultation and evidence-driven resume
PASS dispatcher adds independent review to a one-worker plan and preserves objections through execution and verification
PASS a withheld workspace answer never reaches later advisors
PASS a project grant never admits an unapproved custom Codex provider
PASS Neon outage stops by default and switches to Astra only with explicit fallback
PASS over 200 KiB of mixed Unicode reaches reviewer, native workspace, lead and restored history
PASS withdrawing trust stops workspace submission and blocks subsequent delegation
PASS stop in final review retains the original workspace response
PASS stop and cancel, queued lead change and solo follow-up
81 passed (1.8m)
3 passed (18.8s)
PASS 80d13c9a791f · health, embedded web, CLI login, replay and CSRF rejection, workspace and login persistence across replacement, graceful stop
PASS 6aad50584cee 0.3.1 disposable login, replay and CSRF rejection, untrusted pinned workspace, graceful stop
PASS 80d13c9a791f 0.4.0 upgrade retains login and pin, enforces trust gate, previewed and saved synthetic note, stale write rejected
PASS 80d13c9a791f 0.4.0 restart retained original login, pin, trust and exact local ledger; changed anchor marked stale, trust withdrawal blocked access
PASS invalid manifest, CSRF, unknown fields, disabled setting across restart, manual check only
PASS real terminal blocked activation, automatic upgrade and health checks on original port, sign-in and pinned workspace retained
PASS managed cold start, local discovery, failed real release rollback, data restored and bad release quarantined
```

## ExUI build `ced5c7013697`

Selected output from the usage update. The first browser run used `51313e4ac4a8`. The terminal case is shown before and after its correction.

```text
test claude::codex::tests::codex_quota_notifications_stay_out_of_thread_and_clear_on_logout ... ok
test control::usage::tests::codex_quota_clears_on_failure_and_rejects_an_old_account ... ok
test control::usage::tests::codex_quota_coalesces_reads_and_protects_newer_push ... ok
test control::usage::tests::codex_quota_ignores_recent_cache_at_window_boundary ... ok
test control::usage::tests::codex_quota_uses_only_valid_windows_and_public_fields ... ok
test codex_quota_requires_login_and_clears_connected_tabs_on_logout ... ok
Test Files  25 passed (25)
Tests  175 passed (175)
✘  29 [desktop] › e2e/session.spec.ts:49:3 › sessions › terminal in the dock: open, resize, hide, show, close (14.6s)
✓  35 [desktop] › e2e/usage-bar.spec.ts:26:1 › both Codex windows stay visible across chat, rotation and settings scroll (5.6s)
✓  36 [desktop] › e2e/usage-bar.spec.ts:50:3 › local plan timing › the short limit crosses midnight, while the weekly reset wins (1.8s)
✓  37 [desktop] › e2e/usage-bar.spec.ts:78:1 › a live usage update and subsequent refresh keep Control Center in sync (2.1s)
✓  38 [desktop] › e2e/usage-bar.spec.ts:134:1 › a single weekly limit survives polling, expires and recovers without a made-up allowance (2.1s)
71 passed (6.6m)
✓  1 [desktop] › e2e-native/smoke.spec.ts:8:1 › native Codex turns survive reload, resume and full-text search without duplicates (23.5s)
✓  2 [desktop] › e2e-native/smoke.spec.ts:146:1 › the picker follows every visible model in the installed CLI catalog (14.4s)
2 passed (43.8s)
```

Targeted checks on the corrected package

```text
✓  1 [desktop] › e2e/keyboard.spec.ts:55:3 › keyboard › ⌃. moves into the session panel and back; ⌃` into the terminal and back (5.1s)
✓  2 [desktop] › e2e/session.spec.ts:49:3 › sessions › terminal in the dock: open, resize, hide, show, close (7.3s)
✓  3 [desktop] › e2e/session.spec.ts:93:3 › sessions › a failed terminal close leaves the terminal usable until a successful retry (4.4s)
✓  4 [desktop] › e2e/usage-bar.spec.ts:26:1 › both Codex windows stay visible across chat, rotation and settings scroll (6.2s)
✓  5 [desktop] › e2e/usage-bar.spec.ts:50:3 › local plan timing › the short limit crosses midnight, while the weekly reset wins (1.7s)
✓  6 [desktop] › e2e/usage-bar.spec.ts:78:1 › a live usage update and subsequent refresh keep Control Center in sync (2.0s)
✓  7 [desktop] › e2e/usage-bar.spec.ts:134:1 › a single weekly limit survives polling, expires and recovers without a made-up allowance (2.1s)
7 passed (39.9s)
PASS ced5c7013697 · health, embedded web, CLI login, replay and CSRF rejection, workspace and login persistence across replacement, graceful stop
```

## ExUI build `cbd30c88560d`

Selected checks from the reasoning effort update. The final Chrome run included all 68 fixture scenarios and both installed CLI scenarios. Earlier failures and corrections are recorded in [verification](VERIFICATION.md).

### Rust

```text
test claude::codex::tests::approved_effort_is_sent_on_both_codex_settings_and_next_turn ... ok
test claude::codex::tests::effort_ids_are_checked_against_the_selected_model ... ok
test result: ok. 109 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 1.34s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.67s
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s
test result: ok. 64 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.23s
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.77s
test history::tests::codex_archive_round_trip_with_installed_cli ... ok
test native_control_center ... ok
```

### Vitest

```text
Test Files  24 passed (24)
Tests  164 passed (164)
```

### Chrome

```text
✓   1 [desktop] › e2e/accessibility.spec.ts:25:3 › accessibility › every control on the main screens has a name (1.8s)
✓   2 [desktop] › e2e/accessibility.spec.ts:46:3 › accessibility › more contrast turns the glass solid; reduced motion stills the signal (484ms)
✓   3 [desktop] › e2e/attempts.spec.ts:21:3 › try several ways › two attempts side by side; keeping one puts its change in the working tree (1.5s)
✓   4 [desktop] › e2e/attempts.spec.ts:47:3 › try several ways › cleanup retry leaves a later working tree edit intact (1.5s)
✓   5 [desktop] › e2e/attention.spec.ts:7:3 › waiting for you › a session waiting for an answer shows from elsewhere and takes you there (864ms)
✓   6 [desktop] › e2e/attention.spec.ts:45:3 › board › shows each session by what it needs, and opens it (1.0s)
✓   7 [desktop] › e2e/efforts.spec.ts:29:1 › Home offers each model's effort levels and launches Astra with Ultra (2.4s)
✓   8 [desktop] › e2e/efforts.spec.ts:64:1 › Control Center saves Ultra, then clears the incompatible override for Luna (1.4s)
✓   9 [desktop] › e2e/efforts.spec.ts:88:1 › agent editor saves an explicit Ultra effort for Sol (1.7s)
✓  10 [desktop] › e2e/keyboard.spec.ts:13:3 › keyboard › ? shows the shortcuts; c goes back to the message box without typing a c (222ms)
✓  11 [desktop] › e2e/keyboard.spec.ts:33:3 › keyboard › j / k move between messages, ] to the next tool call (786ms)
✓  12 [desktop] › e2e/keyboard.spec.ts:55:3 › keyboard › ⌃. moves into the session panel and back; ⌃` into the terminal and back (878ms)
✓  13 [desktop] › e2e/keyboard.spec.ts:82:3 › keyboard › ⌃1 opens the first session in the sidebar (737ms)
✓  14 [desktop] › e2e/panel.spec.ts:10:3 › session panel › changes list what Codex wrote; rewind previews, then puts the file back (1.2s)
✓  15 [desktop] › e2e/panel.spec.ts:35:3 › session panel › todos show only when the session has a list (688ms)
✓  16 [desktop] › e2e/panel.spec.ts:48:3 › session panel › subagents show their progress (736ms)
✓  17 [desktop] › e2e/panel.spec.ts:62:3 › session panel › the plan waits for you, then shows as approved (730ms)
✓  18 [desktop] › e2e/panel.spec.ts:75:3 › session panel › context usage, and the chosen tab survives a reload (928ms)
✓  19 [desktop] › e2e/reuse.spec.ts:11:3 › search and reuse › search finds words Codex said, with the passage (1.6s)
✓  20 [desktop] › e2e/reuse.spec.ts:28:3 › search and reuse › editing a message starts a new branch and keeps the original (1.2s)
✓  21 [desktop] › e2e/reuse.spec.ts:58:3 › search and reuse › export downloads the conversation as Markdown (972ms)
✓  22 [desktop] › e2e/reuse.spec.ts:76:3 › search and reuse › archived sessions can be found and brought back (1.3s)
✓  23 [desktop] › e2e/reuse.spec.ts:100:3 › trust that scales › an edit in the project points to rewind availability and changes offer review, commit and PR (1.3s)
✓  24 [desktop] › e2e/scroll.spec.ts:34:3 › transcript scrolling › follows Codex's answer to the end, and stays put when you scroll up (9.2s)
✓  25 [desktop] › e2e/scroll.spec.ts:59:3 › transcript scrolling › stays at the end of a finished conversation (5.4s)
✓  26 [desktop] › e2e/session.spec.ts:5:3 › sessions › new session streams, then survives a reload (934ms)
✓  27 [desktop] › e2e/session.spec.ts:18:3 › sessions › permission card: allow and deny (832ms)
✓  28 [desktop] › e2e/session.spec.ts:38:3 › sessions › Enter on a focused Deny button opens the deny form; it never allows (883ms)
✓  29 [desktop] › e2e/session.spec.ts:49:3 › sessions › terminal in the dock: open, resize, hide, show, close (941ms)
✓  30 [desktop] › e2e/session.spec.ts:78:3 › sessions › plan approval switches to accept-edits (709ms)
✓  31 [desktop] › e2e/session.spec.ts:87:3 › sessions › AskUserQuestion card (732ms)
✓  32 [desktop] › e2e/session.spec.ts:95:3 › sessions › stop a long answer, then reload mid-stream (2.6s)
✓  33 [desktop] › e2e/session.spec.ts:107:3 › sessions › command palette finds sessions (220ms)
✓  34 [desktop] › e2e/session.spec.ts:115:1 › a delayed send acknowledgement preserves the next draft (839ms)
✓  35 [desktop] › e2e/control.spec.ts:19:3 › control center › permissions: add a rule, then undo it (936ms)
✓  36 [desktop] › e2e/control.spec.ts:39:3 › control center › model: change effort and see it saved (399ms)
✓  37 [desktop] › e2e/control.spec.ts:50:3 › control center › agents: create, edit with the form, keep the file intact (751ms)
✓  38 [desktop] › e2e/control.spec.ts:72:3 › control center › mcp: add with a connection test, then turn off in the original scope (1.1s)
✓  39 [desktop] › e2e/control.spec.ts:97:3 › control center › plugins: install from the catalog as a job (1.4s)
✓  40 [desktop] › e2e/control.spec.ts:111:3 › control center › slash commands open the matching page (576ms)
✓  41 [desktop] › e2e/control.spec.ts:121:3 › control center › appearance: glass, code size and single-letter keys apply at once and survive a reload (561ms)
✓  42 [desktop] › e2e/control.spec.ts:137:3 › control center › old settings links land in the Control Center (594ms)
✓  43 [mobile] › e2e/mobile.spec.ts:6:1 › phone layout: drawer, composer and permission card (1.5s)
✓  44 [mobile] › e2e/mobile.spec.ts:27:1 › phone layout: Control Center list, a section and back (1.3s)
✓  45 [mobile] › e2e/shapes.spec.ts:42:5 › light theme › home (297ms)
✓  46 [mobile] › e2e/shapes.spec.ts:51:5 › light theme › session waiting for permission (1.3s)
✓  47 [mobile] › e2e/shapes.spec.ts:64:5 › light theme › control center (667ms)
✓  48 [mobile] › e2e/shapes.spec.ts:42:5 › dark theme › home (329ms)
✓  49 [mobile] › e2e/shapes.spec.ts:51:5 › dark theme › session waiting for permission (1.3s)
✓  50 [mobile] › e2e/shapes.spec.ts:64:5 › dark theme › control center (1.2s)
✓  51 [wide] › e2e/shapes.spec.ts:42:5 › light theme › home (301ms)
✓  52 [wide] › e2e/shapes.spec.ts:51:5 › light theme › session waiting for permission (1.3s)
✓  53 [wide] › e2e/shapes.spec.ts:64:5 › light theme › control center (631ms)
✓  54 [wide] › e2e/shapes.spec.ts:42:5 › dark theme › home (302ms)
✓  55 [wide] › e2e/shapes.spec.ts:51:5 › dark theme › session waiting for permission (1.3s)
✓  56 [wide] › e2e/shapes.spec.ts:64:5 › dark theme › control center (654ms)
✓  57 [tall] › e2e/shapes.spec.ts:42:5 › light theme › home (319ms)
✓  58 [tall] › e2e/shapes.spec.ts:51:5 › light theme › session waiting for permission (1.2s)
✓  59 [tall] › e2e/shapes.spec.ts:64:5 › light theme › control center (652ms)
✓  60 [tall] › e2e/shapes.spec.ts:42:5 › dark theme › home (315ms)
✓  61 [tall] › e2e/shapes.spec.ts:51:5 › dark theme › session waiting for permission (1.3s)
✓  62 [tall] › e2e/shapes.spec.ts:64:5 › dark theme › control center (382ms)
✓  63 [short] › e2e/shapes.spec.ts:42:5 › light theme › home (294ms)
✓  64 [short] › e2e/shapes.spec.ts:51:5 › light theme › session waiting for permission (1.3s)
✓  65 [short] › e2e/shapes.spec.ts:64:5 › light theme › control center (671ms)
✓  66 [short] › e2e/shapes.spec.ts:42:5 › dark theme › home (321ms)
✓  67 [short] › e2e/shapes.spec.ts:51:5 › dark theme › session waiting for permission (1.3s)
✓  68 [short] › e2e/shapes.spec.ts:64:5 › dark theme › control center (702ms)
68 passed (1.4m)
```

### Chrome with installed CLI

```text
✓  1 [desktop] › e2e-native/smoke.spec.ts:8:1 › native Codex turns survive reload, resume and full-text search without duplicates (5.9s)
✓  2 [desktop] › e2e-native/smoke.spec.ts:146:1 › the picker follows every visible model in the installed CLI catalog (6.0s)
2 passed (13.6s)
```

### Native turn context (model and effort only)

```text
[
  [
    "gpt-6.3-astra",
    "ultra"
  ],
  [
    "gpt-6.3-astra",
    "max"
  ],
  [
    "gpt-6.3-astra",
    "ultra"
  ],
  [
    "gpt-6.3-astra",
    "ultra"
  ],
  [
    "gpt-6.3-astra",
    "ultra"
  ]
]
```

### Sol driver

```text
Codex session: ultra. Local provider request: {"model":"gpt-6.2-sol","effort":"xhigh"}
PASS create, Ultra routing, stream, permission switch, stop, resume, fork, file creation, rewind, denial
```

## Previous build

Selected test result lines for ExUI build `ef9bb4ae6f86`. Server logs, login links, device information and machine paths are excluded.

## Rust

```text
test attempts::tests::numstat_lines_become_file_stats ... ok
test claude::manager::tests::fixture_fork_args_cut_and_rename ... ok
test claude::manager::tests::rejects_flag_injection_through_options ... ok
test claude::codex::tests::decisions_use_server_request_and_only_once ... ok
test claude::codex::tests::reads_question_by_id_and_avoids_mixing_questions ... ok
test claude::codex::tests::queued_message_never_runs_after_interrupt ... ok
test claude::codex::tests::denial_steers_the_current_turn_without_starting_another ... ok
test claude::codex::tests::streams_native_frames_with_distinct_turn_and_message_ids ... ok
test claude::codex::tests::settings_barrier_waits_for_the_confirmed_policy_and_fails_closed ... ok
test attempts::export_bindings_filestat ... ok
test claude::types::export_bindings_inputkind ... ok
test claude::types::export_bindings_launchoptions ... ok
test claude::types::export_bindings_queuedmessage ... ok
test claude::types::export_bindings_livestatus ... ok
test attempts::export_bindings_attempt ... ok
test attempts::export_bindings_attemptgroup ... ok
test control::cli::tests::strips_ansi ... ok
test control::cli::tests::finds_json_after_progress_lines ... ok
test control::compat::tests::native_shapes_are_checked ... ok
test claude::types::export_bindings_exitinfo ... ok
test claude::types::export_bindings_runstate ... ok
test control::jobs::tests::queued_cancellation_never_starts_the_command ... ok
test claude::types::export_bindings_turnresult ... ok
test control::mcp::tests::masks_secrets_and_parses_status ... ok
test control::mcp::tests::validates_names_and_configs ... ok
test control::jobs::export_bindings_jobstatus ... ok
test control::plugins::tests::plugin_ids_are_safe ... ok
test control::plugins::tests::plugin_lists_accept_both_envelopes_and_reject_malformed_results ... ok
test control::mcp::export_bindings_mcptool ... ok
test claude::types::export_bindings_pendinginput ... ok
test claude::rewind::tests::reverses_sequential_edits_to_the_same_file ... ok
test claude::rewind::tests::protects_newer_edits_then_restores ... ok
test control::ops::export_bindings_usagerow ... ok
test control::jobs::export_bindings_jobinfo ... ok
test control::resources::tests::parses_listing_frontmatter ... ok
test control::resources::tests::supports_system_temporary_directory ... ok
test control::resources::export_bindings_resourcecontent ... ok
test control::mcp::export_bindings_mcpserver ... ok
test control::settings::export_bindings_historyentry ... ok
test control::resources::export_bindings_resourcesource ... ok
test control::resources::export_bindings_resourcekind ... ok
test control::settings::export_bindings_scope ... ok
test control::settings::tests::ops_preserve_order_and_unknown_keys ... ok
test control::settings::tests::invalid_toml_is_never_overwritten_by_ops ... ok
test control::settings::export_bindings_settingsfile ... ok
test control::settings::tests::project_scopes_need_a_project ... ok
test control::resources::tests::fixed_files_and_scoped_rules ... ok
test control::resources::export_bindings_resourceitem ... ok
test control::settings::export_bindings_patchop ... ok
test claude::types::export_bindings_sessionsnapshot ... ok
test doctor::tests::tested_version_has_fixtures ... ok
test env::tests::parses_output_after_marker_only ... ok
test env::tests::strips_parent_session_variables ... ok
test control::settings::tests::conflict_history_and_validation ... ok
test history::export::tests::exports_prompts_answers_and_tool_lines ... ok
test doctor::export_bindings_check ... ok
test history::export::tests::file_names_are_safe ... ok
test control::resources::tests::writes_only_inside_allowed_roots ... ok
test control::settings::tests::writes_through_symlinks ... ok
test history::indexer::tests::injected_blocks_and_tool_results_are_not_prompts ... ok
test doctor::export_bindings_clistatus ... ok
test history::indexer::tests::search_box_text_becomes_a_safe_fts_query ... ok
test doctor::export_bindings_doctorreport ... ok
test claude::types::export_bindings_sessionevent ... ok
test history::indexer::tests::get_fresh_indexes_a_session_the_watcher_has_not_reported ... ok
test history::indexer::tests::finds_sessions_by_what_was_said_with_a_snippet ... ok
test history::indexer::export_bindings_sessionsummary ... ok
test history::indexer::export_bindings_scanstats ... ok
test history::live::export_bindings_externalsession ... ok
test history::indexer::tests::incremental_append_and_title_precedence ... ok
test history::tests::live_app_server_items_share_the_persisted_display_schema ... ok
test history::transcript::export_bindings_transcriptpage ... ok
test history::indexer::tests::search_rows_follow_the_file ... ok
test history::tests::codex_legacy_messages_deduplicate_and_ignore_injected_context_and_subagents ... ok
test history::transcript::tests::follows_leaf_and_skips_abandoned_branch ... ok
test history::indexer::tests::truncated_file_is_reparsed_and_deleted_file_removed ... ok
test history::transcript::tests::includes_parallel_tool_results_and_follows_compaction ... ok
test history::transcript::tests::pages_backwards_with_cursor ... ok
test locks::tests::exclusive_between_chat_and_terminal ... ok
test history::transcript::tests::truncates_huge_tool_output ... ok
test paths::tests::long_data_dirs_get_a_short_socket_path ... ok
test procutil::tests::current_process_is_alive_with_start_time ... ok
test pty::export_bindings_ptyinfo ... ok
test history::tests::codex_zstd_archived_moved_and_unarchived_without_duplicate_or_lost_fts_rows ... ok
test history::tests::codex_partial_appends_and_rollback_keep_search_and_transcript_in_sync ... ok
test pty::export_bindings_ptykind ... ok
test pty::tests::terminal_and_chat_are_exclusive ... ok
test sleep::tests::holds_while_any_session_is_busy ... ok
test history::tests::codex_paginated_history_is_searchable_and_safe_to_export ... ok
test history::transcript::tests::a_partial_last_line_waits_for_the_next_page ... ok
test store::tests::index_db_rebuilds_on_version_mismatch ... ok
test store::tests::app_db_migrates_and_reopens ... ok
test workspaces::export_bindings_direntryinfo ... ok
test pty::tests::shell_round_trip ... ok
test workspaces::export_bindings_gitstatus ... ok
test workspaces::tests::iso_from_ms ... ok
test pty::tests::retains_exit_when_no_browser_is_attached ... ok
test workspaces::export_bindings_workspace ... ok
test workspaces::export_bindings_dirlisting ... ok
test workspaces::tests::lists_only_directories ... ok
test history::transcript::tests::a_replaced_transcript_is_parsed_again ... ok
test history::transcript::tests::a_growing_large_transcript_is_extended_not_reparsed ... ok
test history::live::tests::stale_and_non_thread_files_do_not_mark_sessions_as_busy ... ok
test attempts::tests::worktrees_diff_and_apply ... ok
test procutil::tests::finds_descendants_of_a_shell ... ok
test attempts::tests::locked_sibling_blocks_apply_and_cleanup_retry_preserves_unrelated_files ... ok
test env::tests::captures_real_login_shell ... ok
test result: ok. 107 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 1.35s
test plan_and_question_cards ... ok
test permission_allow_and_deny ... ok
test replay_after_reconnect_and_resync_when_too_old ... ok
test streams_a_turn_and_returns_to_idle ... ok
test since_from_another_process_resyncs ... ok
test stop_and_crash_are_reported ... ok
test interrupt_and_queue ... ok
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.67s
test permission::tests::deny_serializes_like_the_sdk ... ok
test permission::tests::allow_serializes_like_the_sdk ... ok
test inbound::tests::classifies_control_error_reply ... ok
test outbound::tests::control_request_merges_body ... ok
test inbound::tests::unknown_types_are_other ... ok
test outbound::tests::user_message_shape_matches_fixture ... ok
test inbound::tests::unknown_and_unreadable_messages_are_named ... ok
test permission::export_bindings_permissiondecision ... ok
test inbound::tests::all_fixture_lines_parse_and_classify ... ok
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test api::auth::export_bindings_startcoderesponse ... ok
test api::auth::export_bindings_approvecoderequest ... ok
test api::auth::export_bindings_startcoderequest ... ok
test api::auth::export_bindings_exchangerequest ... ok
test api::control::export_bindings_replacesettings ... ok
test api::control::export_bindings_purgerequest ... ok
test api::control::export_bindings_policyrequest ... ok
test api::control::export_bindings_auditentry ... ok
test api::attempts::export_bindings_attemptdiff ... ok
test api::extend::export_bindings_marketplaceadd ... ok
test api::extend::export_bindings_mcpaction ... ok
test api::extend::export_bindings_mcpsave ... ok
test api::extend::export_bindings_mcptest ... ok
test api::extend::export_bindings_pluginaction ... ok
test api::extend::export_bindings_plugininstall ... ok
test api::control::export_bindings_patchsettings ... ok
test api::attempts::export_bindings_newattemptsrequest ... ok
test api::extend::export_bindings_resourcesave ... ok
test api::push::export_bindings_pushinfo ... ok
test api::sessions::export_bindings_answerrequest ... ok
test api::sessions::export_bindings_controlrequest ... ok
test api::sessions::export_bindings_exportedsession ... ok
test api::sessions::export_bindings_imageinput ... ok
test api::sessions::tests::content_validation ... ok
test api::auth::export_bindings_meresponse ... ok
test api::control::export_bindings_savedsettings ... ok
test api::control::export_bindings_settingsview ... ok
test api::sessions::export_bindings_patchsession ... ok
test api::system::tests::fuzzy_prefers_file_name_prefix ... ok
test assets::tests::csp_hash_matches_browser_algorithm ... ok
test assets::tests::finds_inline_scripts_only ... ok
test assets::tests::maps_paths ... ok
test api::sessions::export_bindings_startedsession ... ok
test api::sessions::export_bindings_forkrequest ... ok
test api::extend::export_bindings_resourcecreate ... ok
test api::system::export_bindings_addworkspace ... ok
test api::system::export_bindings_filesuggestion ... ok
test auth::tests::reads_cookies ... ok
test api::system::export_bindings_openterminal ... ok
test policy::tests::body_dependent_capabilities ... ok
test policy::tests::every_route_has_an_explicit_rule ... ok
test policy::tests::public_rules_match_the_auth_layer ... ok
test policy::tests::view_only_watches_and_stops_and_nothing_more ... ok
test push::tests::a_device_can_decrypt_a_message ... ok
test api::system::export_bindings_patchworkspace ... ok
test auth::export_bindings_device ... ok
test push::tests::derives_the_rfc_8291_key_and_nonce ... ok
test push::tests::seals_the_rfc_8291_record_and_header ... ok
test security::tests::allowlist ... ok
test push::tests::only_known_push_services_are_accepted ... ok
test security::tests::other_ports_are_other_origins ... ok
test security::tests::fetch_metadata ... ok
test push::tests::the_vapid_token_is_a_signed_es256_jwt_for_the_push_service ... ok
test security::tests::parses_hosts ... ok
test ws::tests::frames_are_valid_json ... ok
test auth::tests::rate_limit_kicks_in ... ok
test auth::export_bindings_pendingcodeinfo ... ok
test api::sessions::export_bindings_newsessionrequest ... ok
test policy::export_bindings_capability ... ok
test api::sessions::export_bindings_sendrequest ... ok
test auth::tests::login_token_works_once ... ok
test auth::tests::device_code_flow_is_single_use ... ok
test api::sessions::export_bindings_sessionitem ... ok
test api::sessions::export_bindings_sessiondetail ... ok
test result: ok. 64 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.23s
test terminal_round_trip ... ok
test access_policy ... ok
test security_rules ... ok
test push_subscriptions ... ok
test claude_terminal_right_after_a_turn ... ok
test session_lifecycle ... ok
test new_cli_versions_are_checked_automatically ... ok
test try_several_ways ... ok
test control_center ... ok
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.47s
```

## Vitest

```text
 Test Files  23 passed (23)
      Tests  155 passed (155)
```

## Chrome

```text
  ✓   1 [desktop] › e2e/accessibility.spec.ts:25:3 › accessibility › every control on the main screens has a name (1.8s)
  ✓   2 [desktop] › e2e/accessibility.spec.ts:46:3 › accessibility › more contrast turns the glass solid; reduced motion stills the signal (477ms)
  ✓   3 [desktop] › e2e/attempts.spec.ts:21:3 › try several ways › two attempts side by side; keeping one puts its change in the working tree (1.5s)
  ✓   4 [desktop] › e2e/attempts.spec.ts:47:3 › try several ways › cleanup retry leaves a later working tree edit intact (1.5s)
  ✓   5 [desktop] › e2e/attention.spec.ts:7:3 › waiting for you › a session waiting for an answer shows from elsewhere and takes you there (837ms)
  ✓   6 [desktop] › e2e/attention.spec.ts:45:3 › board › shows each session by what it needs, and opens it (1.0s)
  ✓   7 [desktop] › e2e/keyboard.spec.ts:13:3 › keyboard › ? shows the shortcuts; c goes back to the message box without typing a c (238ms)
  ✓   8 [desktop] › e2e/keyboard.spec.ts:33:3 › keyboard › j / k move between messages, ] to the next tool call (823ms)
  ✓   9 [desktop] › e2e/keyboard.spec.ts:54:3 › keyboard › ⌃. moves into the session panel and back; ⌃` into the terminal and back (851ms)
  ✓  10 [desktop] › e2e/keyboard.spec.ts:81:3 › keyboard › ⌃1 opens the first session in the sidebar (756ms)
  ✓  11 [desktop] › e2e/panel.spec.ts:10:3 › session panel › changes list what Codex wrote; rewind previews, then puts the file back (1.1s)
  ✓  12 [desktop] › e2e/panel.spec.ts:35:3 › session panel › todos show only when the session has a list (697ms)
  ✓  13 [desktop] › e2e/panel.spec.ts:48:3 › session panel › subagents show their progress (717ms)
  ✓  14 [desktop] › e2e/panel.spec.ts:62:3 › session panel › the plan waits for you, then shows as approved (705ms)
  ✓  15 [desktop] › e2e/panel.spec.ts:75:3 › session panel › context usage, and the chosen tab survives a reload (939ms)
  ✓  16 [desktop] › e2e/reuse.spec.ts:11:3 › search and reuse › search finds words Codex said, with the passage (1.5s)
  ✓  17 [desktop] › e2e/reuse.spec.ts:28:3 › search and reuse › editing a message starts a new branch and keeps the original (1.4s)
  ✓  18 [desktop] › e2e/reuse.spec.ts:58:3 › search and reuse › export downloads the conversation as Markdown (1.0s)
  ✓  19 [desktop] › e2e/reuse.spec.ts:76:3 › search and reuse › archived sessions can be found and brought back (1.3s)
  ✓  20 [desktop] › e2e/reuse.spec.ts:100:3 › trust that scales › an edit in the project points to rewind availability and changes offer review, commit and PR (1.3s)
  ✓  21 [desktop] › e2e/scroll.spec.ts:34:3 › transcript scrolling › follows Codex's answer to the end, and stays put when you scroll up (8.6s)
  ✓  22 [desktop] › e2e/scroll.spec.ts:59:3 › transcript scrolling › stays at the end of a finished conversation (4.1s)
  ✓  23 [desktop] › e2e/session.spec.ts:5:3 › sessions › new session streams, then survives a reload (921ms)
  ✓  24 [desktop] › e2e/session.spec.ts:18:3 › sessions › permission card: allow and deny (816ms)
  ✓  25 [desktop] › e2e/session.spec.ts:38:3 › sessions › Enter on a focused Deny button opens the deny form; it never allows (869ms)
  ✓  26 [desktop] › e2e/session.spec.ts:49:3 › sessions › terminal in the dock: open, resize, hide, show, close (888ms)
  ✓  27 [desktop] › e2e/session.spec.ts:78:3 › sessions › plan approval switches to accept-edits (685ms)
  ✓  28 [desktop] › e2e/session.spec.ts:87:3 › sessions › AskUserQuestion card (727ms)
  ✓  29 [desktop] › e2e/session.spec.ts:95:3 › sessions › stop a long answer, then reload mid-stream (2.6s)
  ✓  30 [desktop] › e2e/session.spec.ts:107:3 › sessions › command palette finds sessions (193ms)
  ✓  31 [desktop] › e2e/control.spec.ts:19:3 › control center › permissions: add a rule, then undo it (1.2s)
  ✓  32 [desktop] › e2e/control.spec.ts:39:3 › control center › model: change effort and see it saved (1.1s)
  ✓  33 [desktop] › e2e/control.spec.ts:50:3 › control center › agents: create, edit with the form, keep the file intact (1.5s)
  ✓  34 [desktop] › e2e/control.spec.ts:72:3 › control center › mcp: add with a connection test, then turn off in the original scope (1.1s)
  ✓  35 [desktop] › e2e/control.spec.ts:97:3 › control center › plugins: install from the catalog as a job (1.4s)
  ✓  36 [desktop] › e2e/control.spec.ts:111:3 › control center › slash commands open the matching page (554ms)
  ✓  37 [desktop] › e2e/control.spec.ts:121:3 › control center › appearance: glass, code size and single-letter keys apply at once and survive a reload (1.2s)
  ✓  38 [desktop] › e2e/control.spec.ts:137:3 › control center › old settings links land in the Control Center (1.1s)
  ✓  39 [mobile] › e2e/mobile.spec.ts:6:1 › phone layout: drawer, composer and permission card (1.5s)
  ✓  40 [mobile] › e2e/mobile.spec.ts:27:1 › phone layout: Control Center list, a section and back (1.2s)
  ✓  41 [mobile] › e2e/shapes.spec.ts:42:5 › light theme › home (267ms)
  ✓  42 [mobile] › e2e/shapes.spec.ts:51:5 › light theme › session waiting for permission (1.2s)
  ✓  43 [mobile] › e2e/shapes.spec.ts:64:5 › light theme › control center (634ms)
  ✓  44 [mobile] › e2e/shapes.spec.ts:42:5 › dark theme › home (295ms)
  ✓  45 [mobile] › e2e/shapes.spec.ts:51:5 › dark theme › session waiting for permission (1.3s)
  ✓  46 [mobile] › e2e/shapes.spec.ts:64:5 › dark theme › control center (354ms)
  ✓  47 [wide] › e2e/shapes.spec.ts:42:5 › light theme › home (268ms)
  ✓  48 [wide] › e2e/shapes.spec.ts:51:5 › light theme › session waiting for permission (1.2s)
  ✓  49 [wide] › e2e/shapes.spec.ts:64:5 › light theme › control center (346ms)
  ✓  50 [wide] › e2e/shapes.spec.ts:42:5 › dark theme › home (277ms)
  ✓  51 [wide] › e2e/shapes.spec.ts:51:5 › dark theme › session waiting for permission (1.2s)
  ✓  52 [wide] › e2e/shapes.spec.ts:64:5 › dark theme › control center (337ms)
  ✓  53 [tall] › e2e/shapes.spec.ts:42:5 › light theme › home (283ms)
  ✓  54 [tall] › e2e/shapes.spec.ts:51:5 › light theme › session waiting for permission (1.3s)
  ✓  55 [tall] › e2e/shapes.spec.ts:64:5 › light theme › control center (647ms)
  ✓  56 [tall] › e2e/shapes.spec.ts:42:5 › dark theme › home (317ms)
  ✓  57 [tall] › e2e/shapes.spec.ts:51:5 › dark theme › session waiting for permission (1.3s)
  ✓  58 [tall] › e2e/shapes.spec.ts:64:5 › dark theme › control center (366ms)
  ✓  59 [short] › e2e/shapes.spec.ts:42:5 › light theme › home (299ms)
  ✓  60 [short] › e2e/shapes.spec.ts:51:5 › light theme › session waiting for permission (1.2s)
  ✓  61 [short] › e2e/shapes.spec.ts:64:5 › light theme › control center (650ms)
  ✓  62 [short] › e2e/shapes.spec.ts:42:5 › dark theme › home (303ms)
  ✓  63 [short] › e2e/shapes.spec.ts:51:5 › dark theme › session waiting for permission (1.3s)
  ✓  64 [short] › e2e/shapes.spec.ts:64:5 › dark theme › control center (665ms)
  64 passed (1.3m)
```

## Chrome with native CLI

```text
  ✓  1 [desktop] › e2e-native/smoke.spec.ts:8:1 › native Codex turns survive reload, resume and full-text search without duplicates (4.7s)
  1 passed (6.5s)
```

## Native driver

```text
PASS create, stream, permission switch, stop, resume, fork, file creation, rewind, denial
```

## Second full Chrome run after the scroll fix

```text
  ✓  21 [desktop] › e2e/scroll.spec.ts:34:3 › transcript scrolling › follows Codex's answer to the end, and stays put when you scroll up (8.8s)
  ✓  22 [desktop] › e2e/scroll.spec.ts:59:3 › transcript scrolling › stays at the end of a finished conversation (4.6s)
  64 passed (1.3m)
```
