// Package codeindex is rnav's index facade. It re-exports the scope-free trigram
// + symbol index (internal/codeindex/store) so the ondemand symbol layer and the
// command handlers depend on codeindex alone. The persistent index is now wired
// (no longer stubbed): EnsureFreshTrigram builds/refreshes it, and ondemand uses
// it when present, falling back to live structural parsing otherwise.
//
// What is NOT here: the scope/binding graph, and the import/ref graphs and
// popularity scores (all deleted — they could not be maintained incrementally,
// so connectivity and centrality are recovered on demand instead, §6.1).
package codeindex

import (
	"fmt"
	"os"
	"path/filepath"
	"sync"

	"github.com/jordw/rnav/internal/codeindex/staleness"
	"github.com/jordw/rnav/internal/codeindex/store"
	"github.com/jordw/rnav/internal/codeindex/walk"
)

// === walk + staleness re-exports ===

type (
	Tracker  = staleness.Tracker
	Snapshot = staleness.Snapshot
	Diff     = staleness.Diff
)

var (
	RepoFiles           = walk.RepoFiles
	DirFiles            = walk.DirFiles
	IsAlwaysIgnoredPath = walk.IsAlwaysIgnoredPath
	IsBinary            = walk.IsBinary
	OpenTracker         = staleness.OpenTracker
)

// TrigramTracker opens the trigram index's dirty-list tracker.
func TrigramTracker(rnavDir string) *Tracker {
	return staleness.OpenTracker(rnavDir, store.DirtyTrackerName)
}

// === trigram + symbol index re-exports (store) ===

type (
	SymbolEntry     = store.SymbolEntry
	SymbolWithID    = store.SymbolWithID
	FileEntry       = store.FileEntry
	SymbolKind      = store.SymbolKind
	Header          = store.Header
	Trigram         = store.Trigram
	SymbolExtractFn = store.SymbolExtractFn
	SymbolExtractor = store.SymbolExtractFn
)

var (
	HasSymbolIndex        = store.HasSymbolIndex
	IsComplete            = store.IsComplete
	ReadHeader            = store.ReadHeader
	LoadAllSymbols        = store.LoadAllSymbols
	LookupSymbols         = store.LookupSymbols
	LookupSymbolsWithIDs  = store.LookupSymbolsWithIDs
	QueryTrigrams         = store.QueryTrigrams
	Query                 = store.Query
	IndexedPaths          = store.IndexedPaths
	LoadFileTable         = store.LoadFileTable
	InvalidateSymbolCache = store.InvalidateSymbolCache
	BuildFullFromWalk     = store.BuildFullFromWalk
	ParseKind             = store.ParseKind
)

// EnsureFreshTrigram builds or incrementally refreshes the trigram+symbol index
// for rnavDir against the current filesystem. Idempotent per process per rnavDir;
// the caller passes its own symbol extractor (parser → []SymbolEntry).
var trigramOnce sync.Map // rnavDir -> *sync.Once

// ExtractorVersion stamps the index with the symbol extractors that built it.
// Bump it when a parser starts emitting different symbols for unchanged
// source, so existing indexes rebuild instead of serving stale names.
//
//	2: Ruby define_method/alias_method defs; field/block kinds stored as
//	   themselves.
//	3: Ruby "declared" symbols (leading symbol args of class-body calls).
const ExtractorVersion = "3"

// indexStamp is what the index dir's "extractor-version" file must hold for an
// existing index to be trusted and patched incrementally: the on-disk format
// and the extractors that filled it. Anything else (no stamp, an older rnav's
// stamp, a newer one's) means the index was written by another rnav, so it is
// dropped and rebuilt. The store's readers also reject any other format
// version, so an index swapped in underneath us is never misread either.
func indexStamp() string {
	return fmt.Sprintf("format %d extractor %s\n", store.FormatVersion, ExtractorVersion)
}

func EnsureFreshTrigram(root, rnavDir string, extractor SymbolExtractFn) {
	v, _ := trigramOnce.LoadOrStore(rnavDir, &sync.Once{})
	v.(*sync.Once).Do(func() {
		// No index yet, one built by an older extractor (whose symbols for
		// unchanged files would never be refreshed), or one whose symbol
		// table is not complete (a trigram-only build: a tick never starts
		// a symbol table) -> full build; otherwise incrementally reconcile.
		// (Tick only patches an existing index, so the first build must be
		// full.) A complete index with no symbols at all (a repo of only
		// text) is trusted like any other: it is built once, then ticked.
		stamp := filepath.Join(rnavDir, "extractor-version")
		if got, _ := os.ReadFile(stamp); !store.HasCompleteSymbols(rnavDir) || string(got) != indexStamp() {
			// A full build still reuses entries whose mtime is unchanged, so
			// an outdated index is dropped first to force re-extraction.
			if store.HasCompleteSymbols(rnavDir) {
				_ = os.Remove(filepath.Join(rnavDir, store.TrigramFile))
			}
			if store.BuildFullFromWalk(root, rnavDir, walk.RepoFiles, nil, extractor) == nil {
				_ = os.WriteFile(stamp, []byte(indexStamp()), 0o644)
			}
			return
		}
		store.IncrementalTick(root, rnavDir, walk.RepoFiles, extractor)
	})
}
