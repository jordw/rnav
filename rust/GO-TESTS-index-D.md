# Go tests → Rust: index part D (ondemand dispatch/robustness, walk, staleness, search, langspec)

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

## walk_test.go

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

## staleness_test.go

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
