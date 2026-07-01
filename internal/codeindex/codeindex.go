// Package codeindex is rnav's index facade. It re-exports the scope-free trigram
// + symbol index (internal/codeindex/store) so the ondemand symbol layer and the
// command handlers depend on codeindex alone. The persistent index is now wired
// (no longer stubbed): EnsureFreshTrigram builds/refreshes it, and ondemand uses
// it when present, falling back to live structural parsing otherwise.
//
// What is NOT here: the scope/binding graph (deleted) and the import-graph
// resolvers (replaced by the lexical gate, §6.1). ReadImportGraph returns nil
// until/unless an import graph is built; callers nil-guard it.
package codeindex

import (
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
	ImportGraphData = store.ImportGraphData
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
	ReadImportGraph       = store.ReadImportGraph
	InvalidateSymbolCache = store.InvalidateSymbolCache
	BuildFullFromWalk     = store.BuildFullFromWalk
	ParseKind             = store.ParseKind
)

// EnsureFreshTrigram builds or incrementally refreshes the trigram+symbol index
// for rnavDir against the current filesystem. Idempotent per process per rnavDir;
// the caller passes its own symbol extractor (parser → []SymbolEntry).
var trigramOnce sync.Map // rnavDir -> *sync.Once

func EnsureFreshTrigram(root, rnavDir string, extractor SymbolExtractFn) {
	v, _ := trigramOnce.LoadOrStore(rnavDir, &sync.Once{})
	v.(*sync.Once).Do(func() {
		// No index yet -> full build; otherwise incrementally reconcile. (Tick
		// only patches an existing index, so the first build must be full.)
		if !store.HasSymbolIndex(rnavDir) {
			_ = store.BuildFullFromWalk(root, rnavDir, walk.RepoFiles, nil, extractor)
			return
		}
		store.IncrementalTick(root, rnavDir, walk.RepoFiles, extractor)
	})
}
