package ondemand

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"fmt"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"sync"

	"github.com/jordw/rnav/internal/codeindex"

	"github.com/jordw/rnav/internal/rpath"
)

// OnDemand implements SymbolStore by parsing files with the hand-written
// per-language parsers on demand. No pre-built index, no staleness tracking;
// results are cached in-process and re-parsed when a file's mtime changes.
type OnDemand struct {
	root    string
	rnavDir string

	mu        sync.RWMutex
	cache     map[string]*cachedFile // abs path -> parsed result
	fileCount int                    // cached file count from Stats, -1 = unset
}

type cachedFile struct {
	mtime   int64
	hash    string
	symbols []SymbolInfo
	src     []byte // raw file source for byte-range body access
}

// NewOnDemand creates an on-demand symbol store rooted at the given directory.
func NewOnDemand(root string) *OnDemand {
	if normalized, err := NormalizeRoot(root); err == nil {
		root = normalized
	}
	rnavDir := HomeRnavDir(root)
	return &OnDemand{
		root:      root,
		rnavDir:   rnavDir,
		cache:     make(map[string]*cachedFile),
		fileCount: -1,
	}
}

func (o *OnDemand) Root() string    { return o.root }
func (o *OnDemand) RnavDir() string { return o.rnavDir }
func (o *OnDemand) Close() error    { return nil }

func (o *OnDemand) ResolvePath(path string) (string, error) {
	return ResolvePath(o.root, path)
}

func (o *OnDemand) ResolvePathReadOnly(path string) (string, error) {
	return ResolvePathReadOnly(o.root, path)
}

// parseFile parses a file and returns cached results, re-parsing if mtime changed.
func (o *OnDemand) parseFile(absPath string) (*cachedFile, error) {
	info, err := os.Stat(absPath)
	if err != nil {
		return nil, err
	}
	mtime := info.ModTime().UnixMicro()

	o.mu.RLock()
	if cached, ok := o.cache[absPath]; ok && cached.mtime == mtime {
		o.mu.RUnlock()
		return cached, nil
	}
	o.mu.RUnlock()

	if !Parseable(absPath) {
		// Not a parseable file — return empty result
		return &cachedFile{mtime: mtime}, nil
	}

	src, err := os.ReadFile(absPath)
	if err != nil {
		return nil, err
	}

	// Dispatch through the single map-backed entry point (langs.go) so the
	// on-demand path can never drift from the registry the drift tests guard.
	syms := Parse(absPath, src)

	// Resolve receiver types for methods whose parent is a class/struct.
	resolveReceivers(syms)

	h := sha256.Sum256(src)

	// Strip bodies — they account for ~80% of cache memory.
	// Callers that need body text read the file and slice by byte range.
	for i := range syms {
		syms[i].Body = ""
	}

	cf := &cachedFile{
		mtime:   mtime,
		hash:    hex.EncodeToString(h[:16]),
		symbols: syms,
		src:     src,
	}

	o.mu.Lock()
	o.cache[absPath] = cf
	o.mu.Unlock()

	return cf, nil
}

// absPath resolves a relative path to absolute.
func (o *OnDemand) absPath(relOrAbs string) string {
	if filepath.IsAbs(relOrAbs) {
		return relOrAbs
	}
	return filepath.Join(o.root, relOrAbs)
}

// --- Single-file operations ---

func (o *OnDemand) GetSymbol(ctx context.Context, file, name string) (*SymbolInfo, error) {
	cf, err := o.parseFile(o.absPath(file))
	if err != nil {
		return nil, err
	}
	// When multiple symbols share a name, prefer:
	// 1. Definitions (struct/class/enum/type/interface) over impls/methods
	// 2. Among same kind, the largest span (implementation over overload signature)
	// Skip "malformed" symbols where the parser couldn't determine the end
	// (EndLine == 0 or EndByte <= StartByte) — typical for TS/C overload-only
	// declarations like `void foo(int);`. These can't be safely sliced or
	// edited, and using uint32 subtraction on them underflows the span
	// comparison and makes them always win the tiebreaker.
	var best *SymbolInfo
	for i := range cf.symbols {
		if cf.symbols[i].Name != name {
			continue
		}
		s := &cf.symbols[i]
		if !hasValidSpan(s) {
			continue
		}
		if best == nil {
			best = s
		} else if isDefinitionType(s.Type) && !isDefinitionType(best.Type) {
			best = s
		} else if isDefinitionType(s.Type) == isDefinitionType(best.Type) &&
			symSpan(s) > symSpan(best) {
			best = s
		}
	}
	if best != nil {
		return best, nil
	}
	return nil, o.symbolNotFoundError(ctx, name, file)
}

// hasValidSpan reports whether a symbol has a parser-determined byte/line
// range we can safely slice or edit. Overload-only declarations and other
// decl-only symbols often have EndLine==0 / EndByte==0 from the parser.
func hasValidSpan(s *SymbolInfo) bool {
	return s.EndLine >= s.StartLine && s.EndByte > s.StartByte
}

// symSpan returns the line span as a signed int. Using signed math avoids
// uint32 underflow when EndLine < StartLine (which hasValidSpan should
// already exclude, but the helper keeps comparisons honest at call sites).
func symSpan(s *SymbolInfo) int64 {
	return int64(s.EndLine) - int64(s.StartLine)
}

// isDefinitionType returns true for symbol types that represent definitions
// (struct, class, enum, type, interface) vs implementations (impl, method, function).
func isDefinitionType(typ string) bool {
	switch typ {
	case "struct", "class", "enum", "type", "interface", "variable":
		return true
	}
	return false
}

func (o *OnDemand) GetSymbolsByFile(ctx context.Context, file string) ([]SymbolInfo, error) {
	cf, err := o.parseFile(o.absPath(file))
	if err != nil {
		return nil, err
	}
	out := make([]SymbolInfo, len(cf.symbols))
	copy(out, cf.symbols)
	return out, nil
}

func (o *OnDemand) GetContainerAt(ctx context.Context, file string, line int) (*SymbolInfo, error) {
	cf, err := o.parseFile(o.absPath(file))
	if err != nil {
		return nil, err
	}
	var best *SymbolInfo
	for i := range cf.symbols {
		s := &cf.symbols[i]
		if s.Type != "class" && s.Type != "struct" && s.Type != "interface" &&
			s.Type != "module" && s.Type != "impl" && s.Type != "enum" &&
			s.Type != "trait" && s.Type != "object" {
			continue
		}
		if int(s.StartLine) <= line && line <= int(s.EndLine) {
			if best == nil || (s.StartLine >= best.StartLine && s.EndLine <= best.EndLine) {
				sym := *s
				best = &sym
			}
		}
	}
	if best == nil {
		return nil, fmt.Errorf("no container at line %d", line)
	}
	return best, nil
}

func (o *OnDemand) GetFileHash(ctx context.Context, path string) (string, error) {
	cf, err := o.parseFile(o.absPath(path))
	if err != nil {
		return "", err
	}
	return cf.hash, nil
}

// --- Cross-file operations ---

// parseAll walks the repo and parses all files in parallel, streaming files
// directly into worker goroutines so parsing begins during the walk.
func (o *OnDemand) parseAll(ctx context.Context) map[string]*cachedFile {
	results := make(map[string]*cachedFile, 256)
	var mu sync.Mutex

	workers := runtime.NumCPU()
	if workers > 8 {
		workers = 8
	}

	ch := make(chan string, workers*4)

	// Walk and parse concurrently: walk feeds paths into ch,
	// workers parse them as they arrive.
	var wg sync.WaitGroup
	for i := 0; i < workers; i++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			for path := range ch {
				if ctx.Err() != nil {
					return
				}
				cf, err := o.parseFile(path)
				if err != nil || cf == nil {
					continue
				}
				mu.Lock()
				results[path] = cf
				mu.Unlock()
			}
		}()
	}

	codeindex.RepoFiles(o.root, func(path string) error {
		if ctx.Err() != nil {
			return ctx.Err()
		}
		if Supported(path) {
			ch <- path
		}
		return nil
	})
	close(ch)
	wg.Wait()
	return results
}

// parseDir parses all files in a directory subtree, streaming into workers.
func (o *OnDemand) parseDir(ctx context.Context, dir string) map[string]*cachedFile {
	absDir := o.absPath(dir)
	results := make(map[string]*cachedFile, 64)
	var mu sync.Mutex

	workers := runtime.NumCPU()
	if workers > 8 {
		workers = 8
	}
	ch := make(chan string, workers*4)

	var wg sync.WaitGroup
	for i := 0; i < workers; i++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			for path := range ch {
				if ctx.Err() != nil {
					return
				}
				cf, err := o.parseFile(path)
				if err != nil || cf == nil {
					continue
				}
				mu.Lock()
				results[path] = cf
				mu.Unlock()
			}
		}()
	}

	codeindex.DirFiles(o.root, absDir, func(path string) error {
		if ctx.Err() != nil {
			return ctx.Err()
		}
		if Supported(path) {
			ch <- path
		}
		return nil
	})
	close(ch)
	wg.Wait()
	return results
}

func (o *OnDemand) ResolveSymbol(ctx context.Context, name string) (*SymbolInfo, error) {
	// Fast path: use symbol index if available.
	// With per-file dirty tracking, we use indexed results for clean files
	// and skip entries from dirty files (they'll be found by parseCandidateFiles).
	if entries := codeindex.LookupSymbolsWithIDs(o.rnavDir, name); len(entries) > 0 {
		_, files := codeindex.LoadAllSymbols(o.rnavDir)
		// Load dirty set once instead of per-candidate disk reads.
		dirtyList := codeindex.TrigramTracker(o.rnavDir).Dirty()
		dirtySet := make(map[string]bool, len(dirtyList))
		for _, f := range dirtyList {
			dirtySet[f] = true
		}
		var candidates []SymbolInfo
		for _, e := range entries {
			rel := ""
			if int(e.FileID) < len(files) {
				rel = files[e.FileID].Path
			}
			if dirtySet[rel] {
				continue
			}
			absPath := filepath.Join(o.root, rel)
			candidates = append(candidates, SymbolInfo{
				Name: e.Name, Type: e.Kind.String(),
				File:      absPath,
				StartLine: e.StartLine, EndLine: e.EndLine,
				StartByte: e.StartByte, EndByte: e.EndByte,
				IndexID: e.IndexID,
			})
		}
		candidates = preferExactCase(name, candidates)
		if len(candidates) == 1 {
			return &candidates[0], nil
		}
		if len(candidates) > 0 {
			// Always go through ranking for multiple candidates.
			// preferDefinition is too aggressive for common names.
			return nil, &AmbiguousSymbolError{Name: name, Root: o.root, Candidates: candidates}
		}
		// All entries were from dirty files — fall through to parse
	}

	all := o.parseCandidateFiles(ctx, name)
	var candidates []SymbolInfo
	for _, cf := range all {
		for _, s := range cf.symbols {
			if strings.EqualFold(s.Name, name) {
				candidates = append(candidates, s)
			}
		}
	}
	candidates = preferExactCase(name, candidates)
	if len(candidates) == 0 {
		return nil, fmt.Errorf("symbol %q not found (try: rnav files %q for text search)", name, name)
	}
	if len(candidates) == 1 {
		return &candidates[0], nil
	}
	return nil, &AmbiguousSymbolError{Name: name, Root: o.root, Candidates: candidates}
}

func (o *OnDemand) SearchSymbols(ctx context.Context, pattern string, limit ...int) ([]SymbolInfo, error) {
	lim := 50
	if len(limit) > 0 && limit[0] > 0 {
		lim = limit[0]
	}
	lowerPattern := strings.ToLower(pattern)
	match := func(name string) bool { return strings.Contains(strings.ToLower(name), lowerPattern) }

	// Fast path: scan symbol names from the index, with files edited since it
	// was written re-parsed (symbolsWithDirty).
	if results, ok := o.symbolsWithDirty(match, lim); ok {
		return results, nil
	}

	all := o.parseCandidateFiles(ctx, pattern)
	var results []SymbolInfo
	for _, cf := range all {
		for _, s := range cf.symbols {
			if match(s.Name) {
				results = append(results, s)
				if len(results) >= lim {
					return results, nil
				}
			}
		}
	}
	return results, nil
}

func (o *OnDemand) AllSymbols(ctx context.Context) ([]SymbolInfo, error) {
	// Fast path: read from the symbol index, files edited since it was written
	// re-parsed (symbolsWithDirty).
	if results, ok := o.symbolsWithDirty(nil, 0); ok {
		return results, nil
	}

	all := o.parseAll(ctx)
	var results []SymbolInfo
	for _, cf := range all {
		results = append(results, cf.symbols...)
	}
	return results, nil
}

// symbolsWithDirty returns the index's symbols whose name passes match (nil:
// all), up to limit (0: no limit), with the files in the dirty tracker taken
// from a fresh parse instead of the index. The index is allowed to lag those
// files (the tick defers rewriting a large index for a few edits), so readers
// must never trust its entries for them. ok is false when there is no symbol
// index to read.
func (o *OnDemand) symbolsWithDirty(match func(name string) bool, limit int) (results []SymbolInfo, ok bool) {
	if !codeindex.HasSymbolIndex(o.rnavDir) {
		return nil, false
	}
	allSyms, files := codeindex.LoadAllSymbols(o.rnavDir)
	if allSyms == nil {
		return nil, false
	}
	dirtyList := codeindex.TrigramTracker(o.rnavDir).Dirty()
	dirty := make(map[string]bool, len(dirtyList))
	for _, f := range dirtyList {
		dirty[f] = true
	}
	full := func() bool { return limit > 0 && len(results) >= limit }
	for _, s := range allSyms {
		if match != nil && !match(s.Name) {
			continue
		}
		rel := ""
		if int(s.FileID) < len(files) {
			rel = files[s.FileID].Path
		}
		if dirty[rel] {
			continue
		}
		results = append(results, SymbolInfo{
			Name: s.Name, Type: s.Kind.String(), File: filepath.Join(o.root, rel),
			StartLine: s.StartLine, EndLine: s.EndLine,
			StartByte: s.StartByte, EndByte: s.EndByte,
		})
		if full() {
			return results, true
		}
	}
	for _, rel := range dirtyList {
		cf, err := o.parseFile(filepath.Join(o.root, rel))
		if err != nil {
			continue // deleted since
		}
		for _, s := range cf.symbols {
			if match != nil && !match(s.Name) {
				continue
			}
			results = append(results, s)
			if full() {
				return results, true
			}
		}
	}
	return results, true
}

func (o *OnDemand) FilteredSymbols(ctx context.Context, dir, symbolType, namePattern string) ([]SymbolInfo, error) {
	// When dir is set, only parse that subtree instead of the whole repo.
	absDir := ""
	if dir != "" {
		if filepath.IsAbs(dir) {
			absDir = dir
		} else {
			absDir = filepath.Join(o.root, dir)
		}
	}

	// Fast path: use symbol index when available.
	// Trust the index only when (a) no explicit dirty marker from rnav edits
	// and (b) filesystem mtime/size for files in scope still matches the ondemand.
	// The second check catches files modified by other processes (editors,
	// other agents, git operations) that do not touch rnav's dirty file.
	if codeindex.HasSymbolIndex(o.rnavDir) {
		explicitDirty := codeindex.TrigramTracker(o.rnavDir).Dirty()
		_, files := codeindex.LoadAllSymbols(o.rnavDir)
		fsStale := detectFilesystemStale(o.root, files, absDir)
		dirty := mergeDirtyPaths(explicitDirty, fsStale)

		if len(dirty) == 0 {
			results, err := o.filteredSymbolsFromIndex(namePattern, symbolType)
			if err != nil {
				return nil, err
			}
			if absDir != "" {
				n := 0
				for _, s := range results {
					if strings.HasPrefix(s.File, absDir) {
						results[n] = s
						n++
					}
				}
				results = results[:n]
			}
			return results, nil
		}
		return o.filteredSymbolsDirtyPatch(ctx, absDir, symbolType, namePattern, dirty)
	}

	var parsed map[string]*cachedFile
	if absDir != "" {
		parsed = o.parseDir(ctx, absDir)
	} else if namePattern != "" {
		parsed = o.parseCandidateFiles(ctx, namePattern)
	} else {
		parsed = o.parseAll(ctx)
	}

	lowerPattern := strings.ToLower(namePattern)
	var results []SymbolInfo
	for _, cf := range parsed {
		for _, s := range cf.symbols {
			if absDir != "" && !strings.HasPrefix(s.File, absDir) {
				continue
			}
			if symbolType != "" && s.Type != symbolType {
				continue
			}
			if namePattern != "" && !strings.Contains(strings.ToLower(s.Name), lowerPattern) {
				continue
			}
			results = append(results, s)
		}
	}
	return results, nil
}

// filteredSymbolsFromIndex reads symbols directly from the persistent ondemand.
// filteredSymbolsDirtyPatch uses the symbol index for clean files and
// re-parses only the dirty files, then merges and filters the results.
func (o *OnDemand) filteredSymbolsDirtyPatch(ctx context.Context, absDir, symbolType, namePattern string, dirtyFiles []string) ([]SymbolInfo, error) {
	allSyms, files := codeindex.LoadAllSymbols(o.rnavDir)
	if allSyms == nil {
		return nil, nil
	}

	// Build set of dirty file paths (relative) for fast lookup.
	dirtySet := make(map[string]bool, len(dirtyFiles))
	for _, f := range dirtyFiles {
		dirtySet[f] = true
	}

	lowerPattern := strings.ToLower(namePattern)
	var results []SymbolInfo

	// Add symbols from the index, skipping dirty files.
	for _, s := range allSyms {
		rel := ""
		if int(s.FileID) < len(files) {
			rel = files[s.FileID].Path
		}
		if dirtySet[rel] {
			continue
		}
		absFile := filepath.Join(o.root, rel)
		if absDir != "" && !strings.HasPrefix(absFile, absDir) {
			continue
		}
		if symbolType != "" && s.Kind.String() != symbolType {
			continue
		}
		if namePattern != "" && !strings.Contains(strings.ToLower(s.Name), lowerPattern) {
			continue
		}
		results = append(results, SymbolInfo{
			Name: s.Name, Type: s.Kind.String(), File: absFile,
			StartLine: s.StartLine, EndLine: s.EndLine,
			StartByte: s.StartByte, EndByte: s.EndByte,
		})
	}

	// Re-parse dirty files and add their symbols.
	for _, rel := range dirtyFiles {
		absFile := filepath.Join(o.root, rel)
		if absDir != "" && !strings.HasPrefix(absFile, absDir) {
			continue
		}
		cf, err := o.parseFile(absFile)
		if err != nil {
			continue // file may have been deleted
		}
		for _, s := range cf.symbols {
			if symbolType != "" && s.Type != symbolType {
				continue
			}
			if namePattern != "" && !strings.Contains(strings.ToLower(s.Name), lowerPattern) {
				continue
			}
			results = append(results, s)
		}
	}

	return results, nil
}

func detectFilesystemStale(root string, files []codeindex.FileEntry, absDir string) []string {
	if len(files) == 0 {
		return nil
	}
	var stale []string
	for _, fe := range files {
		abs := filepath.Join(root, fe.Path)
		if absDir != "" && !strings.HasPrefix(abs, absDir) {
			continue
		}
		info, err := os.Stat(abs)
		if err != nil {
			// File is missing or unreadable — treat as stale so its
			// index symbols are suppressed via the dirty-patch path.
			stale = append(stale, fe.Path)
			continue
		}
		if info.ModTime().UnixNano() != fe.Mtime || info.Size() != fe.Size {
			stale = append(stale, fe.Path)
		}
	}
	return stale
}

func mergeDirtyPaths(explicit, fsStale []string) []string {
	if len(fsStale) == 0 {
		return explicit
	}
	if len(explicit) == 0 {
		return fsStale
	}
	seen := make(map[string]bool, len(explicit)+len(fsStale))
	merged := make([]string, 0, len(explicit)+len(fsStale))
	for _, f := range explicit {
		if !seen[f] {
			seen[f] = true
			merged = append(merged, f)
		}
	}
	for _, f := range fsStale {
		if !seen[f] {
			seen[f] = true
			merged = append(merged, f)
		}
	}
	return merged
}

func (o *OnDemand) filteredSymbolsFromIndex(namePattern, symbolType string) ([]SymbolInfo, error) {
	allSyms, files := codeindex.LoadAllSymbols(o.rnavDir)
	if allSyms == nil {
		return nil, nil
	}

	lowerPattern := strings.ToLower(namePattern)
	var results []SymbolInfo
	for _, s := range allSyms {
		if symbolType != "" && s.Kind.String() != symbolType {
			continue
		}
		if namePattern != "" && !strings.Contains(strings.ToLower(s.Name), lowerPattern) {
			continue
		}
		file := ""
		if int(s.FileID) < len(files) {
			file = filepath.Join(o.root, files[s.FileID].Path)
		}
		results = append(results, SymbolInfo{
			Name: s.Name, Type: s.Kind.String(), File: file,
			StartLine: s.StartLine, EndLine: s.EndLine,
			StartByte: s.StartByte, EndByte: s.EndByte,
		})
	}
	return results, nil
}

// --- Metadata ---

func (o *OnDemand) Stats(ctx context.Context) (files int, symbols int, err error) {
	o.mu.RLock()
	cached := o.fileCount
	var symCount int
	for _, cf := range o.cache {
		symCount += len(cf.symbols)
	}
	o.mu.RUnlock()

	if cached >= 0 {
		return cached, symCount, nil
	}

	var fileCount int
	codeindex.RepoFiles(o.root, func(path string) error {
		if Supported(path) {
			fileCount++
		}
		return nil
	})
	o.mu.Lock()
	o.fileCount = fileCount
	o.mu.Unlock()
	return fileCount, symCount, nil
}

// parseCandidateFiles uses the trigram index to find files likely containing
// the given text, then parses only those files. Falls back to parseAll when
// no index is available.
func (o *OnDemand) parseCandidateFiles(ctx context.Context, text string) map[string]*cachedFile {
	tris := codeindex.QueryTrigrams(strings.ToLower(text))
	indexed := codeindex.IndexedPaths(o.rnavDir)

	var candidatePaths []string
	if indexed != nil && len(tris) > 0 {
		if paths, ok := codeindex.Query(o.rnavDir, tris); ok {
			for _, rel := range paths {
				abs := filepath.Join(o.root, rel)
				if Supported(abs) {
					candidatePaths = append(candidatePaths, abs)
				}
			}
		}
	}

	if indexed == nil {
		return o.parseAll(ctx)
	}

	// For short text (< 3 chars), pad with a space prefix to produce at
	// least one trigram. Symbol definitions are almost always preceded by
	// whitespace ("struct rq", "int rq", "def rq"), so " <name>" narrows
	// the candidate set dramatically without missing definitions.
	if len(tris) == 0 && len(text) >= 2 {
		tris = codeindex.QueryTrigrams(" " + strings.ToLower(text))
		if len(tris) > 0 {
			if paths, ok := codeindex.Query(o.rnavDir, tris); ok {
				for _, rel := range paths {
					abs := filepath.Join(o.root, rel)
					if Supported(abs) {
						candidatePaths = append(candidatePaths, abs)
					}
				}
			}
		}
	}

	// If still no trigrams (1-char names or no index matches), full parse.
	if len(tris) == 0 {
		return o.parseAll(ctx)
	}

	textLower := []byte(strings.ToLower(text))

	// Build per-file dirty set for targeted re-checking.
	dirtySet := make(map[string]bool)
	for _, f := range codeindex.TrigramTracker(o.rnavDir).Dirty() {
		dirtySet[f] = true
	}

	// Pre-filter trigram candidates by content (trigrams are approximate).
	var filteredPaths []string
	for _, p := range candidatePaths {
		data, err := os.ReadFile(p)
		if err != nil {
			continue
		}
		if bytes.Contains(bytes.ToLower(data), textLower) {
			filteredPaths = append(filteredPaths, p)
		}
	}

	// Collect walk candidates: paths that need content-check + parse.
	// With trigrams: only dirty + unindexed files (trigram results cover the rest).
	// Without trigrams (short names): all files (can't narrow by trigrams).
	trigramHandled := make(map[string]bool, len(candidatePaths))
	for _, p := range candidatePaths {
		if rel, err := rpath.Rel(o.root, p); err == nil {
			trigramHandled[rel] = true
		}
	}

	// Only parse the specific dirty files — no full walk needed.
	// The trigram index covers all indexed clean files.
	var walkPaths []string
	for rel := range dirtySet {
		if trigramHandled[rel] {
			continue
		}
		abs := filepath.Join(o.root, rel)
		if Supported(abs) {
			walkPaths = append(walkPaths, abs)
		}
	}

	// Parse all candidates in parallel. Workers do content-check for
	// walk candidates (avoids double-reading since parseFile reads too).
	results := make(map[string]*cachedFile, len(filteredPaths))
	var mu sync.Mutex
	workers := runtime.NumCPU()
	if workers > 8 {
		workers = 8
	}

	type parseJob struct {
		path         string
		contentCheck bool // true = read+check content before parsing
	}
	ch := make(chan parseJob, workers*4)

	var wg sync.WaitGroup
	for i := 0; i < workers; i++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			for job := range ch {
				if ctx.Err() != nil {
					return
				}
				if job.contentCheck {
					data, err := os.ReadFile(job.path)
					if err != nil {
						continue
					}
					if !bytes.Contains(bytes.ToLower(data), textLower) {
						continue
					}
				}
				cf, err := o.parseFile(job.path)
				if err != nil || cf == nil {
					continue
				}
				mu.Lock()
				results[job.path] = cf
				mu.Unlock()
			}
		}()
	}

	// Feed trigram-confirmed candidates (no content check needed)
	for _, p := range filteredPaths {
		ch <- parseJob{path: p}
	}
	// Feed walk candidates (need content check in worker)
	for _, p := range walkPaths {
		ch <- parseJob{path: p, contentCheck: true}
	}

	close(ch)
	wg.Wait()
	return results
}

// FileCountExceeds returns true if the repo has more than n parseable files.
// Stops walking as soon as the threshold is exceeded, avoiding a full walk.
func (o *OnDemand) FileCountExceeds(n int) bool {
	count := 0
	codeindex.RepoFiles(o.root, func(path string) error {
		if Supported(path) {
			count++
			if count > n {
				return filepath.SkipAll
			}
		}
		return nil
	})
	return count > n
}

func (o *OnDemand) IndexWarnings() []FileError { return nil }

// --- Mutation ---

func (o *OnDemand) InvalidateFiles(_ context.Context, paths []string) error {
	o.mu.Lock()
	defer o.mu.Unlock()
	for _, p := range paths {
		delete(o.cache, o.absPath(p))
	}
	return nil
}

// --- Error helpers ---

func (o *OnDemand) symbolNotFoundError(_ context.Context, name, file string) error {
	cf, err := o.parseFile(o.absPath(file))
	if err != nil {
		return fmt.Errorf("symbol %q not found in %s", name, file)
	}
	var available []string
	for _, s := range cf.symbols {
		available = append(available, s.Name)
	}
	if len(available) == 0 {
		return fmt.Errorf("symbol %q not found in %s (no symbols found)", name, file)
	}

	// Find closest match using a combined score:
	// prefix/substring containment is a much stronger signal than
	// edit distance alone (e.g. "sched_tick" → "sched_tick_RENAMED"
	// should beat "sched_tick" → "sched_fork").
	nameLower := strings.ToLower(name)
	// Two-pass search: first try prefix/substring matches (always better),
	// then fall back to levenshtein.
	best := ""
	bestExtra := len(name) + 1
	for _, a := range available {
		aLower := strings.ToLower(a)
		if strings.HasPrefix(aLower, nameLower) || strings.Contains(aLower, nameLower) {
			extra := len(a) - len(name)
			if best == "" || extra < bestExtra {
				bestExtra = extra
				best = a
			}
		}
	}
	if best == "" {
		// Fallback: levenshtein
		bestDist := len(name) + 1
		for _, a := range available {
			d := levenshtein(nameLower, strings.ToLower(a))
			if d < bestDist {
				bestDist = d
				best = a
			}
		}
		if bestDist > 3 {
			best = ""
		}
	}
	if best != "" {
		return fmt.Errorf("symbol %q not found in %s — did you mean %q?", name, file, best)
	}
	return fmt.Errorf("symbol %q not found in %s", name, file)
}

// levenshtein computes edit distance between two strings.
func levenshtein(a, b string) int {
	if len(a) == 0 {
		return len(b)
	}
	if len(b) == 0 {
		return len(a)
	}
	prev := make([]int, len(b)+1)
	for j := range prev {
		prev[j] = j
	}
	for i := 1; i <= len(a); i++ {
		curr := make([]int, len(b)+1)
		curr[0] = i
		for j := 1; j <= len(b); j++ {
			cost := 1
			if a[i-1] == b[j-1] {
				cost = 0
			}
			curr[j] = min(curr[j-1]+1, min(prev[j]+1, prev[j-1]+cost))
		}
		prev = curr
	}
	return prev[len(b)]
}

// preferExactCase narrows name-lookup candidates to those spelled exactly as
// asked, when there are any. Lookup is case-insensitive so `focus parseconfig`
// still finds ParseConfig, but an exact `FileHash` must not be made ambiguous by
// an unrelated `fileHash` — in Go those are different symbols.
func preferExactCase(name string, candidates []SymbolInfo) []SymbolInfo {
	var exact []SymbolInfo
	for _, c := range candidates {
		if c.Name == name {
			exact = append(exact, c)
		}
	}
	if len(exact) > 0 {
		return exact
	}
	return candidates
}
