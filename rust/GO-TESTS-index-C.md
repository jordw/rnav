# Go tests of the index store → Rust (part C)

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
