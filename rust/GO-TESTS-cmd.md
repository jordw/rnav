# Go tests of the command/edit side → Rust

One row per Go test file: what it tested, where its coverage went. Paths are
`rust/crates/rnav/`: `src/<module>::<tests module>::<test>` are unit tests,
`tests/<file>.rs::<test>` are CLI tests on the built binary (scratch HOME,
USERPROFILE and RNAV_HOME; every native command switched on; RNAV_GO at a
missing file, so a hand-off fails instead of running Go: `tests/common/mod.rs`).

`tests/cmd_rename.rs` holds the rename / drop --match ports. Rust hands both
to Go until fair-gull's native port lands, so all 22 are
`#[ignore = "needs native rename (fair-gull)"]` (or `… drop --match …`):
switch them on when it lands. Every CLI port, the ignored ones included, was
run against the Go rnav too (`RNAV_IT_NATIVE= RNAV_IT_GO=<go rnav> cargo test
--test cmd_… -- --include-ignored`: all pass), so they encode what Go did.

"Golden" means the frozen Go outputs of `scripts/rs-ci-diff --check`
(rust/golden/README.md). They are cited only where an output is all the Go
test checked.

## Root package (go test .)

| Go file | What it tests | Where it went |
|---|---|---|
| `e2e_test.go` | TestMain (the test binary as rnav), the scratch-repo harness, `goFiles` | Harness only, no tests: `tests/common/mod.rs` (`Repo::git_repo`, `go_files`, `Repo::rnav`). |
| `main_test.go` | TestHelpTopicsMatchCheatsheet, TestCheatsheetCoversSurface, TestCommandHelpListsFlags; TestVersionString | `src/front.rs::tests::{help_topics_match_cheatsheet, cheatsheet_covers_surface, command_help_lists_flags}`. TestVersionString: the ldflags case → `src/buildvcs.rs::tests::ldflags_wins`. Rust derives the version from git itself (`pseudo_versions`, `semver_canonical_and_compare`), and the `rnav version` output is checked by the front golden (rs-version-check). The `debug.BuildInfo` shapes (module version, "(devel)", no build info) are dropped: Go-only. |
| `concurrency_e2e_test.go` | TestConcurrent_CommitsToDifferentFiles, _CommitsToOneFile, _CommitRacesIndexRebuild, _CommitsWithVerify (Go-vs-Go; with RNAV_E2E_RUST, Go and Rust interleaved) | **sibling b: Rust-only concurrency harness** (Rust-vs-Rust for all four). The Go-vs-Go runs and the Go/Rust interleaving are dropped: Go-only. Nothing else in the file. |
| `concurrency_set_e2e_test.go` | TestConcurrent_SetsToOneFile | **sibling b: Rust-only concurrency harness**. Go-only parts dropped as above. |
| `index_compat_e2e_test.go` | An untrusted index (other version, bad magic, truncated, scribbled, incomplete symbol table; garbage beside it) is rebuilt, never misread | `tests/index_e2e.rs::incompatible_or_corrupt_index_is_rebuilt`. The same 13 damages and 3 garbage files. The header is decoded by the test itself, not by `store`. |
| `index_textonly_e2e_test.go` | A symbol-less repo's index is built once, reused, ticked rather than rebuilt; its first source file is indexed by a tick | `tests/index_e2e.rs::symbol_less_repo_is_built_once_then_reused` |
| `rustfront_e2e_test.go` | Go's hidden `__ensure-index` entry for the Rust front (RNAV_FROM_RS) | Dropped: it tests Go's side of the Go/Rust hand-off and goes with Go. Rust's own writer is checked by the index goldens (rsdiff-index, rs-writer-ticks). |

## internal/dispatch (25)

| Go file | What it tests | Where it went |
|---|---|---|
| `addr_test.go` | TestCutAddr; TestAbsoluteAddrOutsideRepo | `src/edit/cmd.rs::go_tests::cut_addr_cases`; `tests/cmd_read.rs::focus_absolute_addr_outside_repo`, `tests/cmd_edit.rs::absolute_addr_outside_repo_edits` |
| `ambiguity_test.go` | TestAmbiguityBallot; TestDefinitionSites_StemsAndAmbiguity | `src/readcmd.rs::go_tests::ambiguity_ballot_lists_candidates`, `tests/cmd_read.rs::focus_ambiguous_name_ballots`; `tests/cmd_rename.rs::code_rename_definition_sites` (ignored) |
| `changed_test.go` | TestChangedSingleCommit, _SinceIncludesWorktree, _DefaultIsWorktreeVsHEAD, _RootCommit, _BadRevision, _CommandOutput, _MoveAcrossFiles, _CRLF; TestLineDiff | `tests/cmd_changed.rs::{changed_single_commit, changed_since_includes_worktree, changed_default_is_worktree_vs_head, changed_root_commit, changed_bad_revision, changed_in_and_json, changed_move_across_files, changed_crlf}` (symbol sets read back from the text output); `src/changed.rs::go_tests::line_diff_counts` |
| `code_rename_test.go` | `--code`: classifier repros, refusing a doubtful split / unclosed string, a trailing comment that is not doubtful | `tests/cmd_rename.rs::{code_rename_classifier_repros, code_rename_refuses_doubtful_split, code_rename_trailing_comment_and_unclosed_string}` (ignored) |
| `crlf_display_test.go` | focus shows a CRLF file without \r | `tests/cmd_read.rs::focus_crlf_display` |
| `dispatch_test.go` | arg helpers, ranges, verify priority, isTestish, padSpan, mergeWindows, symbolRange, hitSymbol, spanSymbols, excerpt, loadArg, rebaseArgFrom, parseIDs, parseRenameIntent | TestTakeFlagValue, TestTakeFlag, TestFirstPositional, TestIsLineRange, TestParseRangeTarget, TestInNote, TestExcerpt, TestLoadArg → `src/edit/cmd.rs::go_tests::*` (+ `tests/cmd_edit.rs::load_arg_missing_file_exits_2` for the exiting path). TestIsTestish, TestPadSpan, TestParseLineRange → `src/readcmd.rs::go_tests::*`. TestVerifyCommand_Priority → `tests/cmd_verify.rs::verify_command_priority` (it reads the real environment). TestSymbolRange → `tests/cmd_read.rs::focus_symbol_range`. TestHitSymbolNamesFreeFunction, TestSpanSymbols, TestMergeWindows → `tests/cmd_read.rs::files_hit_symbols_and_regions` (the windows' merging is checked through the regions `files --context` prints) plus the rsdiff files golden lists. TestRebaseArgFrom → `src/files.rs::go_tests::rebase_arg_from_cases`. TestParseIDs → `tests/cmd_rename.rs::rename_expand_ids` (ignored). TestParseRenameIntent → `tests/cmd_rename.rs::rename_intent_forms` (ignored). |
| `files_test.go` | TestWordOnly | `src/files.rs::go_tests::word_only_cases`, `tests/cmd_read.rs::files_word` |
| `flags_test.go` | TestHelpFlagsMatchAcceptedFlags; TestCheckCmdFlags | `tests/cmd_edit.rs::help_flags_match_accepted_flags`. Help's flag table is compared with each subcommand's "(accepts …)" list; the rename-only flags are checked in `tests/cmd_rename.rs::rename_flags`, which is ignored. `tests/cmd_edit.rs::check_cmd_flags_exit_codes`; the `--include-text` case is in `rename_flags`. |
| `guards_test.go` | TestCheckMask; TestCheckFlags; TestRepoRootAndRebase; TestIsLineNumber; TestTakeScope_Several | `tests/cmd_rename.rs::rename_mask_rules` (ignored); `tests/cmd_edit.rs::check_cmd_flags_exit_codes`; `src/edit/cmd.rs::go_tests::repo_root_cases` + `tests/cmd_edit.rs::args_rebased_from_subdirectory`; `src/edit/cmd.rs::go_tests::line_range_and_number`; `tests/cmd_edit.rs::args_rebased_from_subdirectory` + `src/edit/plan.rs::go_tests::in_scope_comma_list` |
| `install_test.go` | TestSpliceBlockEOL_CRLF | `src/install.rs::tests::splice_block_eol_crlf` |
| `json_schema_test.go` | `--json` carries schema 1, repo-relative slash paths, from a subdirectory | `tests/cmd_read.rs::json_outputs_schema_and_relative_paths` (files, files glob, refs, changed) |
| `looptag_test.go` | TestLoopTagger; TestMatchColumns | `tests/cmd_read.rs::files_erb_loop_tags`; `src/files.rs::go_tests::match_columns_cases` |
| `main_test.go` | testhome.Main (keeps test data out of ~/.rnav) | Harness: every Rust test uses a scratch HOME/RNAV_HOME (`tests/common`). |
| `mask_fuzz_test.go` | FuzzMaskProblem | Its seed masks and verdicts → `tests/cmd_rename.rs::rename_mask_rules` (ignored). The random-ballot property belongs with fair-gull's mask check; Rust has no such module yet, so no proptest was added. |
| `member_test.go` | TestMemberSymbol | `tests/cmd_read.rs::focus_container_member` |
| `plan_summary_test.go` | The plan summary prints no opaque hash | `tests/cmd_rename.rs::rename_plan_summary_has_no_opaque_hash` (ignored) |
| `recordplan_test.go` | An unwritable plan cache is warned about | `tests/cmd_rename.rs::rename_warns_when_plan_cache_unwritable` (ignored) |
| `replace_target_test.go` | `replace --in file:Symbol` with blocks on stdin; no --new refuses; an explicit empty --new deletes | `tests/cmd_edit.rs::{replace_symbol_target_blocks_on_stdin, replace_target_no_new_refuses, replace_symbol_target_explicit_empty_new_deletes}` |
| `report_test.go` | reportTouched, showChanges, renameSummary, srcSymbol, files --in | `tests/cmd_edit.rs::{commit_reports_touched_symbols_and_runs, commit_report_says_what_it_omits}`; `tests/cmd_rename.rs::rename_summary_lists_what_is_left` (ignored); `src/edit/cmd.rs::go_tests::src_symbol_cases`; `tests/cmd_read.rs::files_in_scope` |
| `scoped_test.go` | YAML/ERB focus addresses and outline; file-scoped names stay out of the index; shellAddr | `tests/cmd_read.rs::{focus_yaml_addresses, focus_yaml_outline, focus_erb_addresses, orient_skips_file_scoped_names}`; `src/verify.rs::go_tests::shell_addr_cases` |
| `symdoc_test.go` | TestReplaceSymbol_DocComment; TestStartsWithLeadingLine | `tests/cmd_edit.rs::replace_symbol_doc_comment`; `src/edit/cmd.rs::go_tests::starts_with_leading_line_cases` |
| `symedit_test.go` | TestInsertPoint; TestLeadingStart_StopsAtPreprocessor | `src/edit/cmd.rs::go_tests::{insert_point_cases, leading_start_stops_at_preprocessor}` |
| `verify_effects_test.go` | TestVerifySideEffects, TestGeneratedWhy, TestParseFailures, TestLogTail | `src/verify.rs::go_tests::{verify_side_effects, generated_why_cases, parse_failures_cases, log_tail_cases}` |
| `verify_shell_test.go` | TestFindShell, TestPlatformArgv, TestCmdExeLine; TestRunSteps | Already ported: `src/verify.rs::tests::find_shell_and_platform_argv`. TestRunSteps → `src/verify.rs::go_tests::run_steps_stops_at_first_failure` (Unix; sh stands in for Go's test binary). TestVerifyStepHelper is a Go subprocess helper. |
| `verify_test.go` | TestTakeVerify, TestDetectVerify, TestRelatedTests, TestGoPackages, TestRegexSyntax, TestWhere | `src/verify.rs::go_tests::{take_verify_modes, detect_verify_cases, related_tests_cases, go_packages_case}`; `src/files.rs::go_tests::regex_syntax_cases`; `src/refscmd.rs::go_tests::where_cases` |

## internal/edit (8)

| Go file | What it tests | Where it went |
|---|---|---|
| `diff_test.go` | DiffPreview; UnifiedDiff on a large file; ChangedRuns | `src/edit/diff.rs::go_tests::{unified_diff_headers_and_hunks, unified_diff_large_file_small_edit, changed_runs_cases}`. DiffPreview had no caller outside its tests and has no Rust twin, so it is dropped. Its header and hunk checks are made on UnifiedDiff. |
| `edit_test.go` | FileHash, HashBytes (16 hex, sha256 prefix) | `src/edit/txn.rs::go_tests::file_hash_is_sha256_prefix`, `::tests::hash_is_go_hashbytes` |
| `eol_test.go` | LineEnding, WithLineEnding, CRLF files keep CRLF, CRLF gap closing | `src/edit/txn.rs::go_tests::{line_ending_cases, with_line_ending_cases, crlf_file_keeps_crlf, add_delete_closes_crlf_gap}` |
| `filelock_unix_test.go` | ReadLocked holds the commit lock of the real path | `src/edit/txn.rs::go_tests::read_locked_holds_commit_lock` (Unix, flock LOCK_NB) |
| `spans_test.go` | ChangedLineSpans (cases, repeated lines, rewrite fallback) | `src/edit/diff.rs::go_tests::changed_line_spans_*` |
| `splice_test.go` | TestSplice_MatchesLegacyLoop (200 000 random cases); BenchmarkSplice | `src/edit/txn.rs::go_tests::splice_matches_legacy_loop`: the legacy loop is ported as the oracle against the generated `splice_file`; same case generator, same corner-count floors, fixed seed. BenchmarkSplice is dropped (a Go benchmark of the legacy loop); no Rust bench was added. |
| `transaction_fuzz_test.go` | FuzzTransactionSplice | `src/edit/txn.rs::go_tests::fuzz_transaction_splice`: Go's 7 seeds, then 1500 seeded mutations, against the same model (front-to-back splice; one-at-a-time equivalence; overlap refusal; no leftovers). Its pieces also seed the edit CLI oracle golden. |
| `transaction_test.go` | Single/multi edits, hash check, mid-line delete, gap closing, symlinks, overlap refusal, restoreBackups; Preview | `src/edit/txn.rs::go_tests::{single_and_multiple_edits, hash_check_on_first_edit, mid_line_delete_keeps_newline, add_delete_closes_gap, close_gap_keeps_next_edit, symlink_edits_target, rejects_overlap, restore_backups_tries_every_file}`. TestTransaction_Preview is dropped: `Preview()` has no caller and no Rust twin. |

## internal/plan (8)

| Go file | What it tests | Where it went |
|---|---|---|
| `apply_fuzz_test.go` | FuzzApplyMask: exactly the '1' hunks change | `tests/cmd_rename.rs::rename_mask_rules` (ignored): masks over a 3-code + 1-comment ballot, checking which sites changed |
| `batch_test.go` | ParseEdits (+errors), ReplaceBatch (dependent, atomic, CRLF), replaceAll drop-line, UnescapeCandidates | `src/edit/plan.rs::go_tests::{parse_edits_cases, parse_edits_errors, replace_batch_dependent_and_atomic, replace_all_drop_line, unescape_candidates_cases, replace_batch_crlf}` |
| `dropmatch_test.go` | DropMatch: voted sweep, statement extent, brackets in strings, merging, fingerprint; extendStatement | `tests/cmd_rename.rs::{drop_match_voted_sweep, drop_match_statement_extent, drop_match_vote_bound_to_ballot}` (ignored) |
| `fingerprint_test.go` | Fingerprint equals the legacy formula (20 000 random plans) | `tests/cmd_rename.rs::rename_plan_cache_key_and_fingerprint` (ignored) checks the recorded fingerprint against the legacy formula for a real plan. The random-plan comparison belongs with fair-gull's fingerprint code; no Rust twin exists yet. |
| `main_test.go` | testhome.Main | Harness (scratch HOME everywhere). |
| `plan_test.go` | Rename (classification ranks, recall, fingerprint, classes, substring, occurrence marks), inScope, filterRound, accepted, rangeSpan, Drop, ReplaceRange, Apply subset and hash guard, line helpers, Replace, AdaptEOL, CRLF, caseVariants | Planners Rust has → `src/edit/plan.rs::go_tests::{in_scope_cases, in_scope_normalizes, in_scope_symlink_scope_resolves_to_target, range_span_cases, drop_and_replace_range, line_helpers, replace_multi_occurrence, apply_hash_guard_rejects_stale_file, adapt_eol_cases, replace_crlf}`. TestParseRename → `rename_intent_forms`. Rename, filterRound, accepted and caseVariants → `tests/cmd_rename.rs::{rename_classification_ranks_not_filters, rename_recall_survives_misclassification, rename_vote_bound_to_ballot, rename_sweeps_all_classes_and_substrings, rename_marks_occurrence_on_line, rename_rounds, rename_mask_rules}` (ignored). TestApply_AcceptedSubset → `rename_mask_rules`. |
| `race_test.go` | A commit after the planner's read makes Apply refuse; a transient read failure is not "absent" | `src/edit/plan.rs::go_tests::plan_then_other_commit_refuses` (replace, batch, range, insert). Rust has no swappable read, so the other commit lands just after planning; the same hash guard must catch it. The drop-match planner → `drop_match_vote_bound_to_ballot` (ignored). TestReplace_TransientReadFailure is dropped: it needs Go's injectable `readFile`. Rust's `read_source` retries under the lock the same way, but that path can't be injected. |
| `set_test.go` | plan.Set: plan, diff, apply; hash guard | `src/edit/cmd/set.rs::tests::set_plan_apply_and_hash_guard` |

## Other packages

| Go file | What it tests | Where it went |
|---|---|---|
| `internal/plancache/plancache_test.go` | Key stable and discriminating; write/lookup/consume; TTL expiry; sweep; write failure | `tests/cmd_rename.rs::{rename_plan_cache_key_and_fingerprint, rename_plan_cache_expires, rename_vote_bound_to_ballot, rename_warns_when_plan_cache_unwritable}` (ignored). They check the key formula, a second intent's distinct key, consumption by commit, expiry, the sweep and a failed write. |
| `internal/atomic/atomic_test.go` | WriteFile (happy path, parent dirs, no temp leftovers, concurrent writers, spaces); WriteVia | `src/verify.rs::tests::atomic_write_like_go` (WriteFile's port). The WriteVia tests (callback error, writer semantics) are dropped: Rust has no streaming twin, since every caller writes a body. |
| `internal/atomic/rename_test.go` | renameRetry backoff; Rename over an open target | `src/fsx.rs::tests::{rename_retry_backoff, rename_replaces_open_target}`. `fsx::rename`'s loop became `rename_retry(op, retryable, sleep)`, as Go's, so the schedule is testable. |
| `internal/structedit/set_test.go` | Set on JSON/YAML (every case), NotFound details, parsePath round trip | `src/structedit.rs::go_tests::{set_json, set_yaml, set_not_found, parse_path_round_trip}`. Every case is checked for splice-only output that still parses. The outputs are also in the set golden. |
| `internal/structedit/set_fuzz_test.go` | FuzzSet: splice bounds, Old, untouched outside, JSON still parses, read-back, JSON model | `src/structedit.rs::go_tests::fuzz_set_properties`: Go's 10 seeds plus 30 000 seeded mutations, with the same properties. The JSON model uses a decoder of its own, not the code under test. |
| `internal/cmdspec/cmdspec_test.go` | Registry surface pinned, Lookup, help text plain | `src/cmdspec.rs::tests::{registry_surface, lookup_like_go, help_text_is_plain}`. The existing `registry_matches_go` reads internal/cmdspec/cmdspec.go; it now skips once that file is gone. |
| `internal/output/output_test.go` | RelFor | Dropped: `output.Rel`/`RelFor` only served edit.DiffPreview, which has no caller. There is no Rust twin. |
| `internal/rpath/rpath_test.go` | Rel, Abs, FromUser, Under | `src/gopath.rs::tests::rpath_helpers` (Rel, Abs, FromUser on both flavours). TestUnder is dropped: `rpath.Under` has no caller in Go. |
| `experiments/vote/vote_test.go` | The vote experiment's parseTarget, parseGrepLine, wordReplace | Dropped: an experiments/ prototype, deleted with experiments/, with no Rust counterpart. |

## Notes

- Nothing here reads internal/, tools/, experiments/ or *_test.go. The one
  exception was older: `cmdspec::tests::registry_matches_go`, which now skips
  once Go is gone.
- No Rust/Go behaviour difference turned up. Every CLI port passes against
  both binaries.
- The harness knobs `RNAV_IT_GO` and `RNAV_IT_NATIVE` exist only to check the
  ports against Go. They are unset in CI and do nothing once Go is gone.
