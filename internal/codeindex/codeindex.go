// Package codeindex is rnav's index facade.
//
// In v2 the persistent store (edr's scope.bin) is NOT ported — it was the
// on-disk serialization of the deleted scope/binding graph, and the symbol and
// scope code were entangled at the package level (PORTING.md). This facade
// provides the symbol/trigram API the `ondemand` symbol layer calls, with the
// persistent-index path STUBBED so `orient`/`focus` run on pure on-demand
// structural parsing (DESIGN.md §1, §4A). The real scope-free trigram/symbol
// store is a later port — the speed layer, not a correctness dependency.
package codeindex

import (
	"errors"

	"github.com/jordw/rnav/internal/codeindex/staleness"
	"github.com/jordw/rnav/internal/codeindex/walk"
)

// === real: walk + dirty tracker (scope-free, ported) ===

// Tracker is the canonical dirty-list tracker for index freshness.
type Tracker = staleness.Tracker

var (
	// RepoFiles is the canonical parallel, gitignore-aware repo walker.
	RepoFiles = walk.RepoFiles
	// DirFiles is the single-directory walker.
	DirFiles = walk.DirFiles
	// IsAlwaysIgnoredPath reports paths never indexed regardless of .gitignore.
	IsAlwaysIgnoredPath = walk.IsAlwaysIgnoredPath
)

// DirtyTrackerName names the trigram index's dirty-list tracker.
const DirtyTrackerName = "trigram.dirty"

// TrigramTracker opens the dirty-list tracker for the trigram index.
func TrigramTracker(edrDir string) *Tracker {
	return staleness.OpenTracker(edrDir, DirtyTrackerName)
}

// === types the symbol layer needs (scope-free, from edr store/format.go) ===

// SymbolKind enumerates structural symbol kinds (no binding semantics).
type SymbolKind uint8

const (
	KindFunction  SymbolKind = 0
	KindMethod    SymbolKind = 1
	KindStruct    SymbolKind = 2
	KindClass     SymbolKind = 3
	KindInterface SymbolKind = 4
	KindType      SymbolKind = 5
	KindVariable  SymbolKind = 6
	KindConstant  SymbolKind = 7
	KindEnum      SymbolKind = 8
	KindImpl      SymbolKind = 9
)

var stringToKind = map[string]SymbolKind{
	"function": KindFunction, "method": KindMethod, "struct": KindStruct,
	"class": KindClass, "interface": KindInterface, "type": KindType,
	"variable": KindVariable, "constant": KindConstant, "enum": KindEnum,
	"impl": KindImpl,
}

var kindToString = map[SymbolKind]string{
	KindFunction: "function", KindMethod: "method", KindStruct: "struct",
	KindClass: "class", KindInterface: "interface", KindType: "type",
	KindVariable: "variable", KindConstant: "constant", KindEnum: "enum",
	KindImpl: "impl",
}

// String renders the kind name.
func (k SymbolKind) String() string {
	if s, ok := kindToString[k]; ok {
		return s
	}
	return "function"
}

// ParseKind maps a kind string to a SymbolKind (defaulting to function).
func ParseKind(s string) SymbolKind {
	if k, ok := stringToKind[s]; ok {
		return k
	}
	return KindFunction
}

// SymbolEntry is one structural symbol record.
type SymbolEntry struct {
	FileID    uint32
	Name      string
	Kind      SymbolKind
	StartLine uint32
	EndLine   uint32
	StartByte uint32
	EndByte   uint32
}

// SymbolWithID is a SymbolEntry plus its index position.
type SymbolWithID struct {
	SymbolEntry
	IndexID uint32
}

// FileEntry is one indexed file record.
type FileEntry struct {
	Path  string
	Mtime int64
	Size  int64
}

// Header mirrors the persisted index header (unused in on-demand mode).
type Header struct {
	Version      uint32
	NumFiles     uint32
	NumTrigrams  uint32
	GitMtime     int64
	FileTableOff uint64
	PostingOff   uint64
	NumSymbols   uint32
	SymbolOff    uint64
	NamePostOff  uint64
	NumNameKeys  uint32
}

// Trigram is a 3-byte index key.
type Trigram [3]byte

// SymbolExtractFn is the parser callback the symbol layer passes to the index.
type SymbolExtractFn func(path string, data []byte) []SymbolEntry

// ImportGraphData is stubbed: the persistent, scope-derived import graph is
// replaced by the lexical import-gate (DESIGN.md §6.1). ReadImportGraph returns
// nil and callers nil-guard it, so these methods are never invoked.
type ImportGraphData struct{}

func (g *ImportGraphData) Inbound(relPath string) int        { return 0 }
func (g *ImportGraphData) Importers(relPath string) []string { return nil }
func (g *ImportGraphData) Imports(relPath string) []string   { return nil }

// === stubbed persistent index — forces the on-demand parse path ===
//
// HasSymbolIndex/IsComplete return false so the symbol layer always parses
// files structurally on demand (DESIGN.md §4A). The trigram-query stubs make
// `files` fulltext a no-op until the scope-free store is ported.

var errNoIndex = errors.New("codeindex: persistent index not built (on-demand mode)")

func HasSymbolIndex(edrDir string) bool                         { return false }
func IsComplete(repoRoot, edrDir string) bool                   { return false }
func ReadHeader(edrDir string) (*Header, error)                 { return nil, errNoIndex }
func LoadAllSymbols(edrDir string) ([]SymbolEntry, []FileEntry) { return nil, nil }
func LookupSymbols(edrDir, name string) []SymbolEntry           { return nil }
func LookupSymbolsWithIDs(edrDir, name string) []SymbolWithID   { return nil }
func QueryTrigrams(query string) []Trigram                      { return nil }
func Query(edrDir string, queryTrigrams []Trigram) ([]string, bool) {
	return nil, false
}
func IndexedPaths(edrDir string) map[string]struct{} { return nil }
func ReadImportGraph(edrDir string) *ImportGraphData  { return nil }
func InvalidateSymbolCache()                          {}
