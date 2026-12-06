# Every Go test, and where its coverage went

`go test ./...` ran 120 Go test files (the root module and experiments/). Each is
listed below with where its behaviour is now checked once Go is deleted
(scripts/remove-go):

- **cargo tests**: unit tests next to the Rust code, or `rust/crates/*/tests/*.rs`
  integration tests (the CLI ones on the built binary, with a scratch HOME,
  USERPROFILE and RNAV_HOME);
- **goldens**: Go's outputs on the test's inputs, frozen under `rust/golden/`
  and checked by `scripts/rs-ci-diff --check` (rust/golden/README.md);
- **dropped**: Go-only internals, Go benchmarks and test setup, with the reason.

Two parts, by side of the code:

1. [The command/edit side](#go-tests-of-the-commandedit-side--rust): the root
   e2e tests, internal/dispatch, edit, plan, plancache, atomic, structedit,
   cmdspec, output, rpath, experiments/vote.
2. [The index/parser/lexer side](#go-tests-of-the-index--parser--lexer-side--rust):
   internal/codeindex/**, lexkit, loops, refs, langspec, search.

Status at the time of writing: `cargo test --workspace` passes with no Go on
PATH, the 22 rename and drop --match tests (`tests/cmd_rename.rs`) included
now that those commands are native (fair-gull, merged). No Rust/Go behaviour
difference was found by any port.

## Go tests of the command/edit side → Rust

One row per Go test file: what it tested, where its coverage went. Paths are
`rust/crates/rnav/`: `src/<module>::<tests module>::<test>` are unit tests,
`tests/<file>.rs::<test>` are CLI tests on the built binary (scratch HOME,
USERPROFILE and RNAV_HOME; every native command switched on; RNAV_GO at a
missing file, so a hand-off fails instead of running Go: `tests/common/mod.rs`).

`tests/cmd_rename.rs` holds the rename / drop --match ports (22 tests). They
were written while Rust still handed both to Go, and run against the Go rnav
then (`RNAV_IT_NATIVE= RNAV_IT_GO=<go rnav> cargo test --test cmd_…`: all
pass); since fair-gull's native port they run on Rust alone, so they encode
what Go did.

"Golden" means the frozen Go outputs of `scripts/rs-ci-diff --check`
(rust/golden/README.md). They are cited only where an output is all the Go
test checked.

### Root package (go test .)

| Go file | What it tests | Where it went |
|---|---|---|
| `e2e_test.go` | TestMain (the test binary as rnav), the scratch-repo harness, `goFiles` | Harness only, no tests: `tests/common/mod.rs` (`Repo::git_repo`, `go_files`, `Repo::rnav`). |
| `main_test.go` | TestHelpTopicsMatchCheatsheet, TestCheatsheetCoversSurface, TestCommandHelpListsFlags; TestVersionString | `src/front.rs::tests::{help_topics_match_cheatsheet, cheatsheet_covers_surface, command_help_lists_flags}`. TestVersionString: the ldflags case → `src/buildvcs.rs::tests::ldflags_wins`. Rust derives the version from git itself (`pseudo_versions`, `semver_canonical_and_compare`), and the `rnav version` output is checked by the front golden (rs-version-check). The `debug.BuildInfo` shapes (module version, "(devel)", no build info) are dropped: Go-only. |
| `concurrency_e2e_test.go` | TestConcurrent_CommitsToDifferentFiles, _CommitsToOneFile, _CommitRacesIndexRebuild, _CommitsWithVerify (Go-vs-Go; with RNAV_E2E_RUST, Go and Rust interleaved) | **sibling b: Rust-only concurrency harness** (Rust-vs-Rust for all four). The Go-vs-Go runs and the Go/Rust interleaving are dropped: Go-only. Nothing else in the file. |
| `concurrency_set_e2e_test.go` | TestConcurrent_SetsToOneFile | **sibling b: Rust-only concurrency harness**. Go-only parts dropped as above. |
| `concurrency_vote_e2e_test.go` | TestConcurrent_VotesOnOneFile (fair-gull: a rename and a drop --match voting on one file at once) | `rust/rsdiff/concurrency.py` (VotesOnOneFile, Rust-vs-Rust). The Go/Rust interleaving is dropped: Go-only. |
| `index_compat_e2e_test.go` | An untrusted index (other version, bad magic, truncated, scribbled, incomplete symbol table; garbage beside it) is rebuilt, never misread | `tests/index_e2e.rs::incompatible_or_corrupt_index_is_rebuilt`. The same 13 damages and 3 garbage files. The header is decoded by the test itself, not by `store`. |
| `index_textonly_e2e_test.go` | A symbol-less repo's index is built once, reused, ticked rather than rebuilt; its first source file is indexed by a tick | `tests/index_e2e.rs::symbol_less_repo_is_built_once_then_reused` |
| `rustfront_e2e_test.go` | Go's hidden `__ensure-index` entry for the Rust front (RNAV_FROM_RS) | Dropped: it tests Go's side of the Go/Rust hand-off and goes with Go. Rust's own writer is checked by the index goldens (rsdiff-index, rs-writer-ticks). |

### internal/dispatch (25)

| Go file | What it tests | Where it went |
|---|---|---|
| `addr_test.go` | TestCutAddr; TestAbsoluteAddrOutsideRepo | `src/edit/cmd.rs::go_tests::cut_addr_cases`; `tests/cmd_read.rs::focus_absolute_addr_outside_repo`, `tests/cmd_edit.rs::absolute_addr_outside_repo_edits` |
| `ambiguity_test.go` | TestAmbiguityBallot; TestDefinitionSites_StemsAndAmbiguity | `src/readcmd.rs::go_tests::ambiguity_ballot_lists_candidates`, `tests/cmd_read.rs::focus_ambiguous_name_ballots`; `tests/cmd_rename.rs::code_rename_definition_sites` |
| `changed_test.go` | TestChangedSingleCommit, _SinceIncludesWorktree, _DefaultIsWorktreeVsHEAD, _RootCommit, _BadRevision, _CommandOutput, _MoveAcrossFiles, _CRLF; TestLineDiff | `tests/cmd_changed.rs::{changed_single_commit, changed_since_includes_worktree, changed_default_is_worktree_vs_head, changed_root_commit, changed_bad_revision, changed_in_and_json, changed_move_across_files, changed_crlf}` (symbol sets read back from the text output); `src/changed.rs::go_tests::line_diff_counts` |
| `code_rename_test.go` | `--code`: classifier repros, refusing a doubtful split / unclosed string, a trailing comment that is not doubtful | `tests/cmd_rename.rs::{code_rename_classifier_repros, code_rename_refuses_doubtful_split, code_rename_trailing_comment_and_unclosed_string}` |
| `crlf_display_test.go` | focus shows a CRLF file without \r | `tests/cmd_read.rs::focus_crlf_display` |
| `dispatch_test.go` | arg helpers, ranges, verify priority, isTestish, padSpan, mergeWindows, symbolRange, hitSymbol, spanSymbols, excerpt, loadArg, rebaseArgFrom, parseIDs, parseRenameIntent | TestTakeFlagValue, TestTakeFlag, TestFirstPositional, TestIsLineRange, TestParseRangeTarget, TestInNote, TestExcerpt, TestLoadArg → `src/edit/cmd.rs::go_tests::*` (+ `tests/cmd_edit.rs::load_arg_missing_file_exits_2` for the exiting path). TestIsTestish, TestPadSpan, TestParseLineRange → `src/readcmd.rs::go_tests::*`. TestVerifyCommand_Priority → `tests/cmd_verify.rs::verify_command_priority` (it reads the real environment). TestSymbolRange → `tests/cmd_read.rs::focus_symbol_range`. TestHitSymbolNamesFreeFunction, TestSpanSymbols, TestMergeWindows → `tests/cmd_read.rs::files_hit_symbols_and_regions` (the windows' merging is checked through the regions `files --context` prints) plus the rsdiff files golden lists. TestRebaseArgFrom → `src/files.rs::go_tests::rebase_arg_from_cases`. TestParseIDs → `tests/cmd_rename.rs::rename_expand_ids`. TestParseRenameIntent → `tests/cmd_rename.rs::rename_intent_forms`. |
| `files_test.go` | TestWordOnly | `src/files.rs::go_tests::word_only_cases`, `tests/cmd_read.rs::files_word` |
| `flags_test.go` | TestHelpFlagsMatchAcceptedFlags; TestCheckCmdFlags | `tests/cmd_edit.rs::help_flags_match_accepted_flags`. Help's flag table is compared with each subcommand's "(accepts …)" list; the rename-only flags are checked in `tests/cmd_rename.rs::rename_flags`. `tests/cmd_edit.rs::check_cmd_flags_exit_codes`; the `--include-text` case is in `rename_flags`. |
| `guards_test.go` | TestCheckMask; TestCheckFlags; TestRepoRootAndRebase; TestIsLineNumber; TestTakeScope_Several | `tests/cmd_rename.rs::rename_mask_rules`; `tests/cmd_edit.rs::check_cmd_flags_exit_codes`; `src/edit/cmd.rs::go_tests::repo_root_cases` + `tests/cmd_edit.rs::args_rebased_from_subdirectory`; `src/edit/cmd.rs::go_tests::line_range_and_number`; `tests/cmd_edit.rs::args_rebased_from_subdirectory` + `src/edit/plan.rs::go_tests::in_scope_comma_list` |
| `install_test.go` | TestSpliceBlockEOL_CRLF | `src/install.rs::tests::splice_block_eol_crlf` |
| `json_schema_test.go` | `--json` carries schema 1, repo-relative slash paths, from a subdirectory | `tests/cmd_read.rs::json_outputs_schema_and_relative_paths` (files, files glob, refs, changed) |
| `looptag_test.go` | TestLoopTagger; TestMatchColumns | `tests/cmd_read.rs::files_erb_loop_tags`; `src/files.rs::go_tests::match_columns_cases` |
| `main_test.go` | testhome.Main (keeps test data out of ~/.rnav) | Harness: every Rust test uses a scratch HOME/RNAV_HOME (`tests/common`). |
| `mask_fuzz_test.go` | FuzzMaskProblem | Its seed masks and verdicts → `tests/cmd_rename.rs::rename_mask_rules`. The random-ballot property holds by construction: the mask rules Rust runs (`src/edit/cmd/vote.rs::mask_problem`) are the same leanto-generated, proved `check_mask` Go ran. |
| `member_test.go` | TestMemberSymbol | `tests/cmd_read.rs::focus_container_member` |
| `plan_summary_test.go` | The plan summary prints no opaque hash | `tests/cmd_rename.rs::rename_plan_summary_has_no_opaque_hash` |
| `recordplan_test.go` | An unwritable plan cache is warned about | `tests/cmd_rename.rs::rename_warns_when_plan_cache_unwritable` |
| `replace_target_test.go` | `replace --in file:Symbol` with blocks on stdin; no --new refuses; an explicit empty --new deletes | `tests/cmd_edit.rs::{replace_symbol_target_blocks_on_stdin, replace_target_no_new_refuses, replace_symbol_target_explicit_empty_new_deletes}` |
| `report_test.go` | reportTouched, showChanges, renameSummary, srcSymbol, files --in | `tests/cmd_edit.rs::{commit_reports_touched_symbols_and_runs, commit_report_says_what_it_omits}`; `tests/cmd_rename.rs::rename_summary_lists_what_is_left`; `src/edit/cmd.rs::go_tests::src_symbol_cases`; `tests/cmd_read.rs::files_in_scope` |
| `scoped_test.go` | YAML/ERB focus addresses and outline; file-scoped names stay out of the index; shellAddr | `tests/cmd_read.rs::{focus_yaml_addresses, focus_yaml_outline, focus_erb_addresses, orient_skips_file_scoped_names}`; `src/verify.rs::go_tests::shell_addr_cases` |
| `symdoc_test.go` | TestReplaceSymbol_DocComment; TestStartsWithLeadingLine | `tests/cmd_edit.rs::replace_symbol_doc_comment`; `src/edit/cmd.rs::go_tests::starts_with_leading_line_cases` |
| `symedit_test.go` | TestInsertPoint; TestLeadingStart_StopsAtPreprocessor | `src/edit/cmd.rs::go_tests::{insert_point_cases, leading_start_stops_at_preprocessor}` |
| `verify_effects_test.go` | TestVerifySideEffects, TestGeneratedWhy, TestParseFailures, TestLogTail | `src/verify.rs::go_tests::{verify_side_effects, generated_why_cases, parse_failures_cases, log_tail_cases}` |
| `verify_shell_test.go` | TestFindShell, TestPlatformArgv, TestCmdExeLine; TestRunSteps | Already ported: `src/verify.rs::tests::find_shell_and_platform_argv`. TestRunSteps → `src/verify.rs::go_tests::run_steps_stops_at_first_failure` (Unix; sh stands in for Go's test binary). TestVerifyStepHelper is a Go subprocess helper. |
| `verify_test.go` | TestTakeVerify, TestDetectVerify, TestRelatedTests, TestGoPackages, TestRegexSyntax, TestWhere | `src/verify.rs::go_tests::{take_verify_modes, detect_verify_cases, related_tests_cases, go_packages_case}`; `src/files.rs::go_tests::regex_syntax_cases`; `src/refscmd.rs::go_tests::where_cases` |

### internal/edit (8)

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

### internal/plan (8)

| Go file | What it tests | Where it went |
|---|---|---|
| `apply_fuzz_test.go` | FuzzApplyMask: exactly the '1' hunks change | `tests/cmd_rename.rs::rename_mask_rules`: masks over a 3-code + 1-comment ballot, checking which sites changed |
| `batch_test.go` | ParseEdits (+errors), ReplaceBatch (dependent, atomic, CRLF), replaceAll drop-line, UnescapeCandidates | `src/edit/plan.rs::go_tests::{parse_edits_cases, parse_edits_errors, replace_batch_dependent_and_atomic, replace_all_drop_line, unescape_candidates_cases, replace_batch_crlf}` |
| `dropmatch_test.go` | DropMatch: voted sweep, statement extent, brackets in strings, merging, fingerprint; extendStatement | `tests/cmd_rename.rs::{drop_match_voted_sweep, drop_match_statement_extent, drop_match_vote_bound_to_ballot}` |
| `fingerprint_test.go` | Fingerprint equals the legacy formula (20 000 random plans) | `tests/cmd_rename.rs::rename_plan_cache_key_and_fingerprint` checks the recorded fingerprint against the legacy formula for a real plan. The random-plan comparison holds by construction: the preimage is the same leanto-generated `fingerprint::preimage` (`src/edit/cmd/vote.rs::VPlan::fingerprint`). |
| `main_test.go` | testhome.Main | Harness (scratch HOME everywhere). |
| `plan_test.go` | Rename (classification ranks, recall, fingerprint, classes, substring, occurrence marks), inScope, filterRound, accepted, rangeSpan, Drop, ReplaceRange, Apply subset and hash guard, line helpers, Replace, AdaptEOL, CRLF, caseVariants | Planners Rust has → `src/edit/plan.rs::go_tests::{in_scope_cases, in_scope_normalizes, in_scope_symlink_scope_resolves_to_target, range_span_cases, drop_and_replace_range, line_helpers, replace_multi_occurrence, apply_hash_guard_rejects_stale_file, adapt_eol_cases, replace_crlf}`. TestParseRename → `rename_intent_forms`. Rename, filterRound, accepted and caseVariants → `tests/cmd_rename.rs::{rename_classification_ranks_not_filters, rename_recall_survives_misclassification, rename_vote_bound_to_ballot, rename_sweeps_all_classes_and_substrings, rename_marks_occurrence_on_line, rename_rounds, rename_mask_rules}`. TestApply_AcceptedSubset → `rename_mask_rules`. |
| `race_test.go` | A commit after the planner's read makes Apply refuse; a transient read failure is not "absent" | `src/edit/plan.rs::go_tests::plan_then_other_commit_refuses` (replace, batch, range, insert). Rust has no swappable read, so the other commit lands just after planning; the same hash guard must catch it. The drop-match planner → `drop_match_vote_bound_to_ballot`. TestReplace_TransientReadFailure is dropped: it needs Go's injectable `readFile`. Rust's `read_source` retries under the lock the same way, but that path can't be injected. |
| `set_test.go` | plan.Set: plan, diff, apply; hash guard | `src/edit/cmd/set.rs::tests::set_plan_apply_and_hash_guard` |

### Other packages

| Go file | What it tests | Where it went |
|---|---|---|
| `internal/plancache/plancache_test.go` | Key stable and discriminating; write/lookup/consume; TTL expiry; sweep; write failure | `tests/cmd_rename.rs::{rename_plan_cache_key_and_fingerprint, rename_plan_cache_expires, rename_vote_bound_to_ballot, rename_warns_when_plan_cache_unwritable}`. They check the key formula, a second intent's distinct key, consumption by commit, expiry, the sweep and a failed write. |
| `internal/atomic/atomic_test.go` | WriteFile (happy path, parent dirs, no temp leftovers, concurrent writers, spaces); WriteVia | `src/verify.rs::tests::atomic_write_like_go` (WriteFile's port). The WriteVia tests (callback error, writer semantics) are dropped: Rust has no streaming twin, since every caller writes a body. |
| `internal/atomic/rename_test.go` | renameRetry backoff; Rename over an open target | `src/fsx.rs::tests::{rename_retry_backoff, rename_replaces_open_target}`. `fsx::rename`'s loop became `rename_retry(op, retryable, sleep)`, as Go's, so the schedule is testable. |
| `internal/structedit/set_test.go` | Set on JSON/YAML (every case), NotFound details, parsePath round trip | `src/structedit.rs::go_tests::{set_json, set_yaml, set_not_found, parse_path_round_trip}`. Every case is checked for splice-only output that still parses. The outputs are also in the set golden. |
| `internal/structedit/set_fuzz_test.go` | FuzzSet: splice bounds, Old, untouched outside, JSON still parses, read-back, JSON model | `src/structedit.rs::go_tests::fuzz_set_properties`: Go's 10 seeds plus 30 000 seeded mutations, with the same properties. The JSON model uses a decoder of its own, not the code under test. |
| `internal/cmdspec/cmdspec_test.go` | Registry surface pinned, Lookup, help text plain | `src/cmdspec.rs::tests::{registry_surface, lookup_like_go, help_text_is_plain}`. The existing `registry_matches_go` reads internal/cmdspec/cmdspec.go; it now skips once that file is gone. |
| `internal/output/output_test.go` | RelFor | Dropped: `output.Rel`/`RelFor` only served edit.DiffPreview, which has no caller. There is no Rust twin. |
| `internal/rpath/rpath_test.go` | Rel, Abs, FromUser, Under | `src/gopath.rs::tests::rpath_helpers` (Rel, Abs, FromUser on both flavours). TestUnder is dropped: `rpath.Under` has no caller in Go. |
| `experiments/vote/vote_test.go` | The vote experiment's parseTarget, parseGrepLine, wordReplace | Dropped: an experiments/ prototype, deleted with experiments/, with no Rust counterpart. |

### Notes

- Nothing here reads internal/, tools/, experiments/ or *_test.go. The one
  exception was older: `cmdspec::tests::registry_matches_go`, which now skips
  once Go is gone.
- No Rust/Go behaviour difference turned up. Every CLI port passes against
  both binaries.
- The harness knobs `RNAV_IT_GO` and `RNAV_IT_NATIVE` exist only to check the
  ports against Go. They are unset in CI and do nothing once Go is gone.

## Go tests of the index / parser / lexer side → Rust

Where every Go test file under internal/codeindex/ (ondemand, store, staleness, walk, codeindex),
internal/lexkit, internal/loops, internal/refs, internal/langspec and internal/search went.
One section per part (one row per Go file, per-function detail where a file was split); headings
demoted one level. No Rust test reads anything under internal/, tools/, experiments/ or a *_test.go.

### Go tests → Rust: index side, part A (ondemand parser tests)

Every test function is ported to a cargo test in `rust/crates/parsers/tests/go_*.rs` and checks the
parser's **raw** result (e.g. `ruby::parse_ruby` keeps Ruby's `module` type), not just the symdump
golden. Shared helpers: `rust/crates/parsers/tests/go_common/mod.rs`. No parser had a Rust test
before, so nothing was already covered. No test reads anything under `internal/`, `tools/`,
`experiments/` or a `*_test.go`.

| Go file | what it tests | where it went |
|---|---|---|
| internal/codeindex/ondemand/parse_ts_test.go | TS/TSX parser: fixture, overload spans, JSX desync, angles, regex vs division, probe linearity, JSX budget, destructuring, decorators… | `parsers/tests/go_parse_ts.rs` (17 tests, one per Go test; detail below) |
| internal/codeindex/ondemand/parse_groundtruth_test.go | Go/Python/Java/PHP/Rust parsers on verbatim real-world files | `parsers/tests/go_groundtruth.rs::ground_truth_{go,python,java,php,rust}`; inputs in `parsers/testdata/groundtruth/` (incl. `langs.go`, which TestGroundTruth_Go read from disk) |
| internal/codeindex/ondemand/parse_groundtruth2_test.go | Ruby/TS/C/C#/Kotlin/Swift parsers on real-world files | `parsers/tests/go_groundtruth.rs::ground_truth2_{ruby,type_script,c,csharp,kotlin,swift}` |
| internal/codeindex/ondemand/parse_groundtruth3_test.go | Lua/Zig parsers on real-world files (+ imports) | `parsers/tests/go_groundtruth.rs::ground_truth3_{lua,zig}` |
| internal/codeindex/ondemand/parse_python_test.go | Python parser: fixture, malformed def, PEP 695 type alias, trailing end lines | `parsers/tests/go_parse_python.rs::{parse_python_fixture, parse_python_malformed_def, parse_python_type_alias, parse_python_end_line_trailing}` |
| internal/codeindex/ondemand/parse_go_test.go | Go parser: fixture (receivers, imports with aliases), decl end lines | `parsers/tests/go_parse_go.rs::{parse_go_fixture, parse_go_decl_end_line}` |
| internal/codeindex/ondemand/parse_cpp_test.go | C/C++ parser: fixture, enum-constant parents, includes | `parsers/tests/go_parse_cpp.rs::parse_cpp_fixture` |
| internal/codeindex/ondemand/parse_bench_test.go | benchmarks of the hand-written parsers on external repos | dropped: Go benchmarks; replaced by `symdump -bench` (`rust/crates/parsers/bench.sh`) |

#### parse_ts_test.go, per function

All in `rust/crates/parsers/tests/go_parse_ts.rs`. Case tables were converted mechanically from the
Go source (all 289 expected `type name Lstart-end` lines carried over); each table reports every
mismatching case before failing, as Go's `t.Errorf` loop does.

| Go test | Rust test |
|---|---|
| TestParseTS_Fixture | `parse_ts_fixture` |
| TestParseTS_OverloadSignaturesHaveValidSpan | `parse_ts_overload_signatures_have_valid_span` |
| TestParseTSX_JSXDoesNotDesync | `parse_tsx_jsx_does_not_desync` |
| TestParseTSX_NonJSXAngles | `parse_tsx_non_jsx_angles` |
| TestParseTS_AngleCastsNotJSX | `parse_ts_angle_casts_not_jsx` |
| TestParseTS_RegexDoesNotCrossNewline | `parse_ts_regex_does_not_cross_newline` |
| TestParseTS_RegexAfterFailedProbeOnLine | `parse_ts_regex_after_failed_probe_on_line` |
| TestParseTSX_ProbesStayLinear | `parse_tsx_probes_stay_linear`: the `strings.Repeat` inputs rebuilt with `str::repeat`; Go's 2 s per input in release builds, 10 s in debug builds. Runs on a 256 MiB thread (rnav's `PARSE_STACK`), since "template elements" nests `${` 30000 deep and the parsers recurse as Go's do on growable goroutine stacks |
| TestParseTSX_RegexAfterJSXBudget | `parse_tsx_regex_after_jsx_budget` (input built in code as in Go) |
| TestParseTS_FunctionExpressionNamedLikeVar | `parse_ts_function_expression_named_like_var` |
| TestParseTSX_ClosedGaps | `parse_tsx_closed_gaps` |
| TestParseTSX_BareAngleTypePositions | `parse_tsx_bare_angle_type_positions` |
| TestParseTS_SignaturesSkipStringsAndRegexes | `parse_ts_signatures_skip_strings_and_regexes` |
| TestParseTS_ModifierNamedMembers | `parse_ts_modifier_named_members` |
| TestParseTS_GeneratorStar | `parse_ts_generator_star` |
| TestParseTS_Destructuring | `parse_ts_destructuring` (the `strings.Repeat(" < y", 3000)` case rebuilt with `format!`) |
| TestParseTS_Decorators | `parse_ts_decorators` |

### Go tests → Rust: index side, part B (parsers kotlin…zig, signatures, lexkit)

One row per Go test file. Parser tests check each parser's raw result
(`parsers::<lang>::parse_<lang>`), not the SymbolInfo adapter: Ruby's modules
stay "module", ERB/YAML outlines come from `parse_erb`/`parse_yaml`. Every
literal of these files is also in the symdump golden corpus, but that only
freezes Go's output; the assertions themselves (types, names, lines,
parents, imports, "no spurious symbol") are ported here. Shared helpers:
`rust/crates/parsers/tests/bsupport/mod.rs`.

| Go file | what it tests | where it went |
|---|---|---|
| internal/codeindex/ondemand/parse_kotlin_test.go | Kotlin symbols/imports, raw strings, sealed interface | rust/crates/parsers/tests/go_kotlin.rs: `parse_kotlin_fixture`, `parse_kotlin_raw_string`, `parse_kotlin_sealed_interface` |
| internal/codeindex/ondemand/parse_java_test.go | Java symbols/imports, record components | rust/crates/parsers/tests/go_java.rs: `parse_java_fixture`, `parse_java_record_components` |
| internal/codeindex/ondemand/parse_csharp_test.go | C# symbols/imports | rust/crates/parsers/tests/go_csharp.rs: `parse_csharp_fixture` |
| internal/codeindex/ondemand/parse_rust_test.go | Rust symbols/imports | rust/crates/parsers/tests/go_rust.rs: `parse_rust_fixture` |
| internal/codeindex/ondemand/parse_ruby_test.go | Ruby symbols (raw "module"), imports, Data.define/Struct.new members | rust/crates/parsers/tests/go_ruby.rs: `parse_ruby_fixture`, `parse_ruby_value_class_members` |
| internal/codeindex/ondemand/parse_ruby_dsl_test.go | define_method/alias_method, "declared" symbol DSL calls | rust/crates/parsers/tests/go_ruby.rs: `parse_ruby_define_method`, `parse_ruby_symbol_decl`, `parse_ruby_symbol_decl_not_in_blocks` |
| internal/codeindex/ondemand/parse_erb_test.go | ERB outline; unclosed blocks and junk input don't panic | rust/crates/parsers/tests/go_erb.rs: `parse_erb_template`, `parse_erb_unclosed_and_junk` (junk also through `parsers::parse("x.html.erb")`) |
| internal/codeindex/ondemand/parse_php_test.go | PHP symbols/imports, property declaration shapes | rust/crates/parsers/tests/go_php.rs: `parse_php_fixture`, `parse_php_property_decl_shapes` |
| internal/codeindex/ondemand/parse_lua_test.go | Lua symbols/imports, long-bracket comments, a.b.c names, require forms | rust/crates/parsers/tests/go_lua.rs: `parse_lua_fixture`, `parse_lua_long_string_comment`, `parse_lua_module_dot`, `parse_lua_require_variants` |
| internal/codeindex/ondemand/parse_scala_test.go | Scala symbols/imports | rust/crates/parsers/tests/go_scala.rs: `parse_scala_fixture` |
| internal/codeindex/ondemand/parse_swift_test.go | Swift symbols/imports | rust/crates/parsers/tests/go_swift.rs: `parse_swift_fixture` |
| internal/codeindex/ondemand/parse_yaml_test.go | YAML key/item outline: workflow, multi-doc dedup, flow/quoted spans, top-level sequence, CRLF/anchors/tags, depth bound, junk | rust/crates/parsers/tests/go_yaml.rs: `parse_yaml_workflow`, `parse_yaml_multi_document_dedup`, `parse_yaml_flow_and_quoted_spanning_lines`, `parse_yaml_top_level_sequence`, `parse_yaml_edge_syntax`, `parse_yaml_depth_bound`, `parse_yaml_no_panic_on_junk` |
| internal/codeindex/ondemand/parse_zig_test.go | Zig symbols/imports, pub fn, @import forms, nested fn | rust/crates/parsers/tests/go_zig.rs: `parse_zig_fixture`, `parse_zig_pub_fn`, `parse_zig_imports`, `parse_zig_nested_fn_not_recorded` |
| internal/codeindex/ondemand/signatures_test.go | ExtractContainerStub (4 tests) | split, see below |
| internal/lexkit/lexkit_test.go | Scanner primitives, ScopeStack, ident tables (17 tests) | rust/crates/parsers/src/gotests_lexkit.rs, 17 tests, see below |

#### signatures_test.go

ExtractContainerStub is called by no Go command and has no Rust
counterpart. Its field fallback (extractGoFields) and the Python header are
shared with ExtractSignatureFromSource (`focus <file>`), so those
assertions are ported onto `signature::from_source` with the same inputs:

| Go test | Rust |
|---|---|
| TestExtractContainerStub_GoStruct | rust/crates/rnav/src/gotests_signatures.rs `container_stub_go_struct_fields` (contains-checks plus the exact goSignature line) |
| TestExtractContainerStub_GoInterface | `container_stub_go_interface_methods` |
| TestExtractContainerStub_NonGoUnchanged | `container_stub_non_go_unchanged` |
| TestExtractContainerStub_GoStructWithChildren | dropped: only asserts the stub with a child symbol is non-empty, a stub-only path (child signatures) Rust does not have |

#### lexkit_test.go

| Go test | Rust (`gotests_lexkit::`) |
|---|---|
| TestScanner_PeekAndAdvance | `scanner_peek_and_advance` |
| TestScanner_LineCounting | `scanner_line_counting` |
| TestScanner_StartsWith | `scanner_starts_with` |
| TestScanner_SkipLineComment | `scanner_skip_line_comment` |
| TestScanner_SkipBlockComment | `scanner_skip_block_comment` |
| TestScanner_ScanSimpleString | `scanner_scan_simple_string` (the 4 subtests as table rows) |
| TestScanner_ScanInterpolatedString | `scanner_scan_interpolated_string`: on the Ruby parser's `rb_scan_interp_string` (`"…#{…}…"`; now `pub(crate)`), since Rust's lexkit has no shared ScanInterpolatedString. The callback-count check has no equivalent (fixed callback); stopping right after the closing quote is checked, plus a quote inside the interpolation |
| TestScanner_ScanInterpolatedString_Nested | `scanner_scan_interpolated_string_nested` (same scanner, nested `"a #{"b #{c}"}"end`) |
| TestScanner_ScanSlashRegex | `scanner_scan_slash_regex` |
| TestScanner_ScanIdent | `scanner_scan_ident` (ScanIdent = `scan_ident_table` with the default tables; zero-copy by pointer equality) |
| TestScanner_ScanIdent_EmptyOnNonIdent | `scanner_scan_ident_empty_on_non_ident` (empty slice for Go's nil) |
| TestScanner_SkipBalanced | `scanner_skip_balanced` |
| TestScanner_SkipAngles | `scanner_skip_angles` |
| TestScopeStack | `scope_stack` (Go's `Any` is `entries.iter().any` in Rust) |
| TestScopeStack_EmptyPop | `scope_stack_empty_pop` |
| TestIdentPredicates | `ident_predicates` (IsDefaultIdentCont = `DEFAULT_IDENT_CONT`) |
| TestScanner_SkipWSAndCSlashComments | `scanner_skip_ws_and_cslash_comments` (the 10 subtests as table rows) |

No Rust/Go behaviour difference was found; nothing is `#[ignore]`d.

### Go tests of the index store → Rust (part C)

One row per Go test file of internal/codeindex/store/ and the two of
internal/codeindex/ (codeindex_test.go, version_test.go). Paths are
`rust/crates/rnav/src/`; every port is a unit test:

- `index/gotests_store.rs` (`index::gotests_store`, 50 tests): format, build,
  query, locks, patch, stat, tick, EnsureFreshTrigram.
- `symstore/gotests_symbols.rs` (`symstore::gotests_symbols`, 7 tests): the
  symbol table as commands read it (`SymIndex`, `Store`).
- `trigram/gotests_trigram.rs` (`trigram::gotests_trigram`, 5 tests):
  ExtractTrigrams.

No test reads a file under internal/, tools/ or experiments/, or a
*_test.go. Every input is built in the test.

Two test-only hooks were added to index.rs. `DEFER_LIMITS` is a thread-local
override of the deferred-patch thresholds (Go's tests assign
deferPatchMinBytes and deferPatchMaxFiles). `ensure_fresh_with(root, dir,
extract)` is EnsureFreshTrigram with an injected extractor;
`ensure_fresh_native` now calls it with the production extractor.

Go's builds take a walk function. Rust's always walk with `walk::Walker`,
which skips what the Go tests' walkers skip (.git, .rnav). Where a Go test
needed a walker to index a path the Rust walk never indexes
(`.claude/worktrees/…`), the index is seeded directly (`seed_index`, which
writes Go's Snapshot.Marshal bytes).

Rust inlines Go's rebuildFileTable, rebuildTrigramMap and rebuildSymbolTable
into `patch_dirty_files`. Their contracts are checked by patching a seeded
index and reading it back.

The store tests that take an index lock share `FORK_GUARD` (an RwLock), and
`tick_lock_multi_process` takes it exclusively. A forked child holds copies
of the parent's fds until its exec, including another test thread's
tick-lock fd, so a concurrent try-lock tick would be skipped.

| Go file | What it tests | Where it went |
|---|---|---|
| store/index_test.go | ExtractTrigrams counts and determinism; QueryTrigrams; Snapshot round trip; varint; intersect; BuildFull + Query; BuildFullFromWalk + Query | `trigram::gotests_trigram::{extract_trigrams_counts, extract_trigrams_deterministic}`; `index::gotests_store::{query_trigrams_counts, format_round_trip, varint_round_trip, intersect_sorted, build_and_query}` (build_and_query covers both builds). Dropped: BuildFullFromWalk's progress callback (Go-only, Rust has none) |
| store/format_corrupt_test.go | Readers reject corrupt header offsets and counts without panicking; DecodePosting's corrupt count is bounded | `index::gotests_store::readers_corrupt_header_no_panic`: the same 5 corruptions and must-fail sets for LoadFileTable, Unmarshal and UnmarshalTrigrams; ReadHeader and ReadHeaderBytes must refuse all 5; Query, ContentFilter and StatChanges must not panic. `symstore::gotests_symbols::load_symbol_index_corrupt_header_no_panic` (LoadSymbolIndex). `index::gotests_store::decode_posting_corrupt_count_is_bounded` |
| store/lock_blocking_test.go | Blocking locks wait for the holder; the try-lock fails while a blocking lock is held | `index::gotests_store::blocking_tick_lock_waits_for_holder` (the "tick" case). Dropped: the "scope" lock (Go-only, Rust has no scope lock) |
| store/mmap_test.go | mapReadOnly reads the file | `index::gotests_store::map_read_only` (`fsx::map_read`) |
| store/phantom_test.go | A deleted file's symbols are pruned on the next tick | `index::gotests_store::phantom_symbols_prune_on_delete` |
| store/patch_extract_test.go | A tick re-extracts modified and added files; a nil extractor drops dirty symbols; FlagSymbolsComplete through builds and ticks | `index::gotests_store::{patch_symbols_modify_reextracts, patch_symbols_add_reextracts, patch_symbols_nil_extractor_drops_without_replacement, symbols_complete_flag_text_only_repo, symbols_complete_flag_trigram_only_build}` |
| store/patch_helpers_test.go | rebuildFileTable / rebuildTrigramMap / rebuildSymbolTable contracts; collectPatches edge cases; binary files are not perpetually "added"; StatChanges ignores what the walk skips | Through `patch_dirty_files` on seeded indexes: `rebuild_file_table_drops_deleted` (with RebuildSymbolTable_RemapsAfterDeletion), `rebuild_file_table_replaces_modified_and_appends_new` (with RebuildSymbolTable_CompleteEmptyIndexStartsTable), `rebuild_trigram_map_filters_deleted_and_dirty`, `rebuild_trigram_map_unchanged_files_get_remapped_ids`, `rebuild_ids_are_self_consistent` (IDMappingsAreSelfConsistent, for postings and symbols), `rebuild_symbol_table_not_kept_when_old_has_none`, `rebuild_symbol_table_nil_extractor_drops_dirty`, `rebuild_symbol_table_extractor_merges_fresh_with_remapped`. Directly: `collect_patches_stat_failure_marks_deleted`, `collect_patches_readable_file` (with and without an extractor), `collect_patches_binary_file_recorded_without_trigrams`, `stat_changes_binary_file_is_not_perpetually_added`, `stat_changes_ignores_what_the_walk_skips` (Unix: it makes a symlink). All in `index::gotests_store` |
| store/stat_test.go | StatChanges deletes always-ignored entries and skips ignored dirs in its new-dir scan | `index::gotests_store::{stat_changes_prunes_always_ignored_entries (seeded index), stat_changes_skips_ignored_dirs_in_new_scan}` |
| store/symbols_test.go | Symbol round trip and query by name; by-hash and with-IDs queries; AllIndexedSymbols; HasSymbolIndex; LookupSymbols* through the cache; LoadAllSymbols; ghost filter; cache invalidation | Symbol round trip: `index::gotests_store::format_round_trip` (format) and `symstore::gotests_symbols::symbol_index_round_trip` (load and query). `symstore::gotests_symbols::{query_symbols_with_ids, has_symbol_index_only_with_symbols, lookup_and_load_all_from_disk (LookupSymbols, LoadAllSymbols, AllIndexedSymbols, the no-index cases), ghost_filter, store_cache_and_reload}`. InvalidateSymbolCache is Go's way of starting a new command; in Rust that is a new `Store`. Dropped: QuerySymbolsByHash and LookupSymbolsByHash (hash-only symbol queries, Go-only: no Rust caller) |
| store/tick_lock_test.go | Tick lock: acquire, release and re-acquire; contention; holders never overlap; multi-process race has exactly one winner | `index::gotests_store::{tick_lock_acquire_release_reacquire, tick_lock_contention, tick_lock_serializes_holders, tick_lock_multi_process, tick_lock_helper_entry}`. The children are this test binary run with `--exact …tick_lock_helper_entry`. Each child marks itself ready and the barrier opens when all are ready (Go used a fixed 100 ms delay); the winner holds the lock for 500 ms |
| store/tick_newdir_test.go | The tick finds new, nested, renamed, moved and deleted dirs; dirs created empty and filled later; a new file followed by a newer edit in the same dir; the walk's policy for new dirs; legacy and missing walk stamps | `index::gotests_store::{tick_new_sibling_dir_under_fileless_parent, tick_new_dir_at_fileless_root, tick_nested_new_dirs, tick_file_later_added_to_empty_new_dir, tick_renamed_dir, tick_moved_dir_to_new_parent, tick_deleted_dir, tick_new_file_then_newer_edit_in_same_dir, tick_new_dirs_follow_walk_policy, read_walk_stamp_legacy_or_missing}` |
| store/tick_test.go | The walk-stamp TTL catches external edits; small patches on a large index are deferred | `index::gotests_store::{staleness_walk_ttl_catches_external_edits, incremental_tick_defers_small_patch_on_large_index}` (uses `DEFER_LIMITS`) |
| store/trigram_dedup_test.go | ExtractTrigrams emits no duplicates; postings are byte-identical to the old extraction's; two benchmarks | `trigram::gotests_trigram::{extract_trigrams_no_duplicates, extract_trigrams_postings_unchanged}` with the reference dupExtractTrigrams ported. The corpus is the workspace's Rust sources (Go used its own Go sources), plus the same synthetic inputs and 64 KiB of fixed xorshift bytes. New: `extract_trigrams_reuses_its_bitset` (Rust's caller-owned scratch bitset is left clean). Dropped: BenchmarkExtractTrigrams and BenchmarkExtractAndInvert (Go benchmarks, no replacement) |
| codeindex/codeindex_test.go | EnsureFreshTrigram: racing first builds run one build (sync.Once); distinct index dirs build independently | `index::gotests_store::ensure_fresh_racing_first_builds_end_trusted`: 16 racing `ensure_fresh_with` calls end in a trusted index holding the symbol. Go's "extractor runs exactly once" is a property of its per-process sync.Once, which Rust has no counterpart for: a command calls it once, and racing calls serialize on the tick lock. That assertion is dropped (Go-only). `index::gotests_store::ensure_fresh_distinct_dirs_build_independently` |
| codeindex/version_test.go | A foreign format version or extractor stamp is rebuilt, never read; an unchanged index is reused | `index::gotests_store::ensure_fresh_foreign_index_is_rebuilt`: the same steps and extractor-call counts; every index reader refuses the foreign version. LoadSymbolIndex's refusal is checked in `symstore::gotests_symbols::load_symbol_index_corrupt_header_no_panic` |

Not duplicated: tests/index_e2e.rs (incompatible or corrupt index rebuilt,
symbol-less repo, end to end on the binary) was already there and is a
separate port of root-package Go tests.

Rust/Go behaviour differences found: none.

### Go tests → Rust: index part D (ondemand dispatch/robustness, walk, staleness, search, langspec)

One row per Go test file; per-function detail below where a file was split.
No Rust test reads anything under internal/, tools/, experiments/ or a
`*_test.go`: inputs are copied to rust/crates/parsers/testdata/{crlf,leanto}.
Rust unit-test helpers: rnav/src/gotests_tmp.rs (scratch dirs).

| Go file | What it tests | Where it went |
|---|---|---|
| internal/codeindex/ondemand/fuzz_test.go | adversarial seeds through every parser raw and through Parse; safeParse recovery; FuzzParsers | parsers/tests/robustness.rs: `raw_parsers_no_panic_on_seeds`, `parse_no_panic_on_seeds`, `safe_parse_recovers_panic`; FuzzParsers → `raw_parsers_no_panic_on_mutants` (4000 fixed-seed mutants × 17 parsers, raw). `types::safe_parse` + `types::parse_lang_raw` split out of `parse_lang` (behaviour unchanged) |
| internal/codeindex/ondemand/crlf_test.go | CRLF and LF outlines and bodies agree | parsers/tests/dispatch.rs `parse_crlf_matches_lf` (data: parsers/testdata/crlf) |
| internal/codeindex/ondemand/receiver_test.go | methods carry their type as receiver (8 languages) | parsers/tests/dispatch.rs `receiver_populated` (`parse_bytes` = Parse + resolveReceivers, GetSymbolsByFile's path) |
| internal/codeindex/ondemand/langs_drift_test.go | langByExt and the parsers map match the langspec registry | rnav/src/gotests_langs.rs `lang_by_ext_registry_parity` (symstore's parseable/supported/file_scoped/lang_is), `parse_registry_parity` (parsers::types::lang_for_path) |
| internal/codeindex/ondemand/leanto_test.go | leanto corpus: expected API per language; span sanity | parsers/tests/leanto.rs `leanto_cross_language`, `leanto_spans` (data: parsers/testdata/leanto, README updated; small JSON reader in the test, no dependency) |
| internal/codeindex/ondemand/blockscan_test.go | firstTopLevelBrace / braceSignature skip strings and comments; collapseBlocks | rnav/src/gotests_blockscan.rs (child of signature.rs): `first_top_level_brace_ignores_strings_and_comments`, `brace_signature_brace_in_string_does_not_truncate`. The 2 collapseBlocks tests: dropped, used by no Go command, no Rust counterpart |
| internal/codeindex/ondemand/exactcase_test.go | preferExactCase | rnav/src/gotests_symstore.rs `prefer_exact_case_wins_alone` |
| internal/codeindex/ondemand/getsymbol_test.go | GetSymbol skips TS overload declarations | rnav/src/gotests_symstore.rs `get_symbol_skips_overload_declarations` |
| internal/codeindex/ondemand/indexer_test.go | .claude/worktrees excluded; RepoMap grep/budget/wildcards | TestShouldIgnoreClaudeWorktrees → rnav/src/gotests_symstore.rs `claude_worktrees_are_not_indexed` (store without and with an index). The 3 RepoMap tests: dropped, RepoMap is used by no Go command and has no Rust counterpart |
| internal/codeindex/ondemand/rnavdir_test.go | HomeRnavDir under RNAV_HOME, fallbacks to in-repo .rnav | rnav/tests/gotests_rnavdir.rs (binary, scratch HOME/RNAV_HOME, native commands, RNAV_GO missing): `home_rnav_dir_uses_rnav_home`, `home_rnav_dir_falls_back_when_unwritable`, `home_rnav_dir_falls_back_when_read_only` (Unix, skips when permissions do not bind) |
| internal/codeindex/ondemand/main_test.go | TestMain: scratch HOME for the package | dropped: Go test setup; the Rust tests use scratch dirs per test |
| internal/codeindex/walk/walk_test.go | RepoFiles, IgnoreFilter, LoadGitIgnore, IsBinary, IsAlwaysIgnoredPath, matchPattern | rnav/src/gotests_walk.rs (per function below) |
| internal/codeindex/walk/walk_bench_test.go | RepoFiles benchmarks | dropped: Go benchmark, no replacement (rust/bench_files.py times `files` end to end) |
| internal/codeindex/staleness/staleness_test.go | Capture/Check diffs, dirty tracker | rnav/src/gotests_staleness.rs (child of index.rs; per function below) |
| internal/search/search_test.go | IsGlob, MatchGlob, Fulltext with/without index, stale index | rnav/src/gotests_search.rs (child of files.rs): `is_glob_cases`, `match_glob_cases`, `fulltext_lines`, `fulltext_trigram_prefilter_matches_full_scan`, `fulltext_stale_index_still_finds`, `fulltext_short_pattern_with_index` (each search over a walk and, when present, the walk cache's file set) |
| internal/langspec/langspec_test.go | registry sanity, ByExt, ByPath, ExtensionsWith, NoSymbolsReason | rnav/src/gotests_langs.rs `registry_structural_sanity` (on the registry copy the parity tests pin the Rust tables to), `by_ext_and_by_path`. ExtensionsWith, NoSymbolsReason: dropped, registry API with no Rust counterpart (Rust has no registry; every language parses symbols) |

#### walk_test.go

| Go test | Rust |
|---|---|
| TestRepoFiles_GitIgnoreAndAlwaysIgnored | `repo_files_gitignore_and_always_ignored` |
| TestRepoFiles_SkipsNestedGitWorktrees | `repo_files_skips_nested_git_worktrees` |
| TestRepoFiles_AllowsRootGitFile | `repo_files_allows_root_git_file` |
| TestRepoFiles_MaxSizeExcluded | `repo_files_max_size_excluded` |
| TestRepoFiles_DefaultIgnoreFallback | `repo_files_default_ignore_fallback` |
| TestRepoFiles_SkipsDirsViaGitignore | `repo_files_skips_dirs_via_gitignore` |
| TestRepoFiles_NestedGitignore | `repo_files_nested_gitignore` |
| TestIsBinary | `is_binary_sniff` |
| TestDirFiles_ScopedWalk | `scoped_walk_is_the_repo_walk_under_the_dir` (Rust has no DirFiles: commands filter the repo walk by prefix; same expected set) |
| TestLoadGitIgnore_MissingReturnsNil | `load_gitignore_missing_is_none` (Go's nil-receiver no-op is Rust's None) |
| TestGitIgnoreMatcher_Basics | `gitignore_matcher_basics` (plain and compiled matcher) |
| TestIsAlwaysIgnoredPath | `is_always_ignored_path_cases` |
| TestRepoFiles_CancelOnError | dropped: Go's callback-error cancellation; the Rust walk has no fallible callback |
| TestIgnoreFilter | `ignore_filter_cases` |
| TestIgnoreFilter_NoGitignore | `ignore_filter_no_gitignore` |
| TestRepoFiles_SkipsSymlinkedFiles | `repo_files_skips_symlinked_files` (Unix) |
| TestMatchPatternStarStopsAtSlash | `match_pattern_star_stops_at_slash` (through the matcher; matchPattern is private) |
| TestIgnoreFilterBackslashInput | `ignore_filter_crlf_gitignore`: the CRLF .gitignore half; the backslash-input half dropped (Rust's filter takes slash paths only) |

#### staleness_test.go

| Go test | Rust |
|---|---|
| TestCapture_ProducesEntriesPerFile | `capture_produces_entries_per_file` (the index file table is the snapshot) |
| TestCheck_MtimeChange | `check_mtime_change` |
| TestCheck_SizeChangeWithSameMtime | `check_size_change_with_same_mtime` |
| TestCheck_Deleted | `check_deleted` |
| TestCheck_Added | `check_added` |
| TestCheck_PermissionOnlyChange_IsClean | `check_permission_only_change_is_clean` (Unix) |
| TestCheck_SymlinkRetargetIsModified | dropped: needs a walker that emits links; Rust's walk never does (nor does Go's RepoFiles) |
| TestSnapshot_GobRoundTrip | dropped: Go gob encoding; Rust's snapshot is the index file, re-read on every check |
| TestCheck_RapidSameTickWrite_KnownLimitation | dropped: only ever t.Skip in Go |
| TestTracker_MarkDirtyClear | `tracker_mark_dirty_clear` |
| TestTracker_IgnoresLegacyBoolAndEmptyLines | `tracker_ignores_legacy_bool_and_empty_lines` |
| TestTracker_ConcurrentMark_Union | `tracker_concurrent_mark_union` (threads) |

Rust/Go behaviour differences found: none.

### Go tests → Rust: internal/loops and internal/refs (part E)

One row per Go test file. Paths are under `rust/crates/`. Nothing here reads
internal/, tools/, experiments/ or a `*_test.go` at test time: every input is
inline in the Rust test. The one optional outside input is Go's own source
tree, read by `gotests_goscan.rs`. It is only data for that test, never a
dependency.

| Go file | What it tests | Where it went |
|---|---|---|
| `internal/loops/loops_test.go` | loops.Analyze + Info.At on Ruby, ERB, brace (JS/JSX/TSX/TS, Go, C, C++, Rust, Swift, PHP) and Python: each needle's innermost loop kind, line, depth and end line; JSX/regex/quote edge cases; linear time on 80,000 open frames/elements and escaped-quote runs | `rnav/src/loops/gotests.rs`: `ruby_loops`, `erb_loops`, `brace_loops`, `brace_loops_jsx_closing_tag_is_not_regex`, `brace_loops_jsx_closing_tag_before_slash`, `brace_loops_jsx_text_apostrophe`, `brace_loops_jsx_text_double_quote`, `brace_loops_jsx_text_context`, `brace_loops_js_minified_strings`, `brace_loops_jsx_false_tags`, `brace_loops_jsx_linear` (Go's 1 s limit in release builds, 10 s in debug), `python_loops` |
| `internal/loops/crlf_test.go` | TestCRLFMatchesLF: a CRLF file has the same loops (lines and columns) as its LF twin, in 6 languages | `rnav/src/loops/gotests.rs::crlf_matches_lf` |
| `internal/loops/corpus_test.go` | TestCorpusBalance: opt-in (LOOPS_CORPUS=dir), prints files whose Ruby/ERB blocks don't balance | Dropped. It only prints and asserts nothing, its corpus path comes from an env var, and it relies on the Go lexkit scanner's internal counters. |
| `internal/refs/classify_test.go` | TestClassify_Repros (37 language repros: the class of each occurrence); TestClassify_Suspect (an unclosed string is suspect in a known language, never in the generic fallback) | `refs/tests/gotests_classify.rs::{classify_repros, classify_suspect}` |
| `internal/refs/refs_test.go` | TestScanFile_Classifies, TestNameOccurrences_WordBounded, TestLangFor, TestLineTable; TestFind_SkipsIgnoredAndBinary | First four: `refs/tests/gotests_classify.rs::{scan_file_classifies, name_occurrences_word_bounded, lang_for_cases, line_table}`. TestFind: `rnav/src/refscmd/gotests.rs::find_skips_ignored_and_binary`. It calls refscmd's `find`, which is refs.Find's Rust home, on a scratch tree with its rnav dir outside the tree. |
| `internal/refs/classify_fuzz_test.go` | FuzzClassify: every language table, on any bytes, never panics and yields in-bounds, non-empty, sorted, disjoint ranges. FuzzClassifyGo: go/parser-valid input agrees with go/scanner | FuzzClassify: `refs/tests/gotests_classify.rs::fuzz_classify_seeds` (Go's 42 seeds × 18 tables) and `fuzz_classify_splices`, which runs 20,000 fixed-seed (xorshift) splices of seed pieces and stray bytes. Both also check that `class_of` matches a linear lookup on every byte. FuzzClassifyGo: its 6 seeds are in `refs/tests/gotests_goscan.rs::fuzz_classify_go_seeds`. There is no open-ended fuzzing engine. |
| `internal/refs/classify_diff_test.go` | TestClassify_GoScannerDiff: the Go classifier against go/scanner over `$GOROOT/src`. Identifiers are Code, comment/string/char bytes are not, nothing is left open (-short samples 1 file in 25) | `refs/tests/gotests_goscan.rs::classify_go_scanner_diff`. A small Go tokenizer in Rust stands in for go/scanner, and `go_tokenizer_basics` tests the tokenizer itself. It reads `$GOROOT/src`, or the src directory under `go env GOROOT`, and checks 1 file in 25; `RNAV_GOSCAN_ALL=1` checks every file (all 7,115 pass here). With no Go tree it prints a skip note and passes. |
| `internal/refs/classify_dump_test.go` | TestClassifyDump: the Go side of the opt-in classifier differential (scripts/classify-diff-*.sh, refs/diff.sh); skipped unless env vars are set | Dropped. It is a Go harness, not a test. The classifier golden (the comment/string classifier on every refs/ondemand/lexkit/loops test literal, in each language) freezes Go's output instead. |
| `internal/refs/main_test.go` | TestMain: a scratch HOME for the package | Dropped. It is Go test setup. The Rust `find` test passes its own rnav dir and never touches HOME. |

