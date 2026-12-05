package store

import (
	"fmt"
	"os"
	"path/filepath"
	"runtime"
	"sort"
	"sync"
	"sync/atomic"

	atomicio "github.com/jordw/rnav/internal/atomic"
	"github.com/jordw/rnav/internal/codeindex/staleness"

	"github.com/jordw/rnav/internal/rpath"
)

// SymbolExtractFn extracts symbols from a file's content.
type SymbolExtractFn func(path string, data []byte) []SymbolEntry

// BuildFull builds a complete trigram index from the given absolute paths.
func BuildFull(root string, paths []string, gitMtime int64) *Snapshot {
	d := &Snapshot{}
	d.Header.GitMtime = gitMtime

	type indexedFile struct {
		entry FileEntry
		data  []byte
	}
	var indexed []indexedFile
	for _, p := range paths {
		rel, _ := rpath.Rel(root, p)
		if rel == "" {
			rel = p
		}
		info, err := os.Stat(p)
		if err != nil {
			continue
		}
		data, err := os.ReadFile(p)
		if err != nil {
			continue
		}
		if isBinary(data) {
			data = nil // recorded without trigrams; see recordBinary
		}
		indexed = append(indexed, indexedFile{
			entry: FileEntry{
				Path:  rel,
				Mtime: info.ModTime().UnixNano(),
				Size:  info.Size(),
			},
			data: data,
		})
	}

	files := make([]FileEntry, len(indexed))
	triMap := make(map[Trigram][]uint32)
	for i, f := range indexed {
		files[i] = f.entry
		fileID := uint32(i)
		for _, t := range ExtractTrigrams(f.data) {
			triMap[t] = append(triMap[t], fileID)
		}
	}

	d.Files = files
	d.Header.NumFiles = uint32(len(files))
	d.Postings, d.Trigrams = BuildPostings(triMap)
	d.Header.NumTrigrams = uint32(len(d.Trigrams))
	return d
}

// BuildFullFromWalk builds a complete trigram + symbol index by walking the
// repo. No time limit.
func BuildFullFromWalk(root, rnavDir string, walkFn func(root string, fn func(path string) error) error, progress func(int, int), extractSymbols ...SymbolExtractFn) error {
	var symFn SymbolExtractFn
	if len(extractSymbols) > 0 {
		symFn = extractSymbols[0]
	}
	return buildFullFromWalk(root, rnavDir, walkFn, progress, symFn)
}

// buildFullFromWalk builds a complete trigram + symbol index in a single walk.
func buildFullFromWalk(root, rnavDir string, walkFn func(root string, fn func(path string) error) error, progress func(int, int), extractSymbols SymbolExtractFn) error {
	// Serialize against any concurrent IncrementalTick or peer full
	// rebuild on the same rnavDir. The trigram, import graph, ref graph,
	// and popularity files are written separately and form one logical
	// snapshot; without this lock, two writers race per-file and a
	// reader can observe e.g. fresh trigram.idx alongside a peer's
	// import_graph.bin. Blocking (vs the tick's try-and-skip) because
	// the caller explicitly asked for a fresh full ondemand.
	unlock, err := acquireTickLockBlocking(rnavDir)
	if err != nil {
		return fmt.Errorf("acquiring index lock: %w", err)
	}
	defer unlock()

	var paths []string
	if err := walkFn(root, func(path string) error {
		paths = append(paths, path)
		return nil
	}); err != nil {
		return fmt.Errorf("walking repo: %w", err)
	}
	if len(paths) == 0 {
		return nil
	}

	gitMt := gitIndexMtime(root)
	type fileResult struct {
		entry FileEntry
		tris  []Trigram
		syms  []SymbolEntry
	}
	workers := runtime.NumCPU()
	if workers < 8 {
		workers = 8
	}
	resultCh := make(chan fileResult, workers*4)
	pathCh := make(chan int, workers*4)
	var done atomic.Int64
	total := len(paths)

	// Load old index to reuse trigrams+symbols for unchanged files.
	old := loadIndex(rnavDir)
	type oldFileData struct {
		entry FileEntry
		tris  []Trigram
		syms  []SymbolEntry
	}
	var oldByPath map[string]*oldFileData
	if old != nil {
		oldByPath = make(map[string]*oldFileData, len(old.Files))
		for i := range old.Files {
			oldByPath[old.Files[i].Path] = &oldFileData{entry: old.Files[i]}
		}
		// Reconstruct per-file trigrams from postings.
		for _, te := range old.Trigrams {
			ids := DecodePosting(old.Postings, te.Offset, te.Count)
			for _, id := range ids {
				if int(id) < len(old.Files) {
					d := oldByPath[old.Files[id].Path]
					d.tris = append(d.tris, te.Tri)
				}
			}
		}
		// Reconstruct per-file symbols.
		// Validate byte ranges: skip symbols whose offsets exceed the
		// file size (ghosts from prior corrupt indices).
		for _, s := range old.Symbols {
			if int(s.FileID) < len(old.Files) {
				f := old.Files[s.FileID]
				if int64(s.EndByte) > f.Size {
					continue
				}
				d := oldByPath[f.Path]
				d.syms = append(d.syms, s)
			}
		}
	}

	// Pre-compute relative paths and stat info. Classify as reusable or needing re-ondemand.
	type pathInfo struct {
		rel  string
		abs  string
		info os.FileInfo
	}
	var needIndex []pathInfo
	var reused []fileResult
	for _, p := range paths {
		rel, _ := rpath.Rel(root, p)
		if rel == "" {
			rel = p
		}
		info, err := os.Stat(p)
		if err != nil {
			continue
		}
		// Reuse old data if mtime matches — skip trigram/symbol extraction.
		// Only reuse symbols if the old index's symbol table is complete (a
		// trigram-only build has none for its files, even if a patch since
		// added some).
		hasOldSyms := old != nil && old.Header.SymbolsComplete()
		if od, ok := oldByPath[rel]; ok && od.entry.Mtime == info.ModTime().UnixNano() && len(od.tris) > 0 && (hasOldSyms || extractSymbols == nil) {
			fr := fileResult{
				entry: FileEntry{Path: rel, Mtime: info.ModTime().UnixNano(), Size: info.Size()},
				tris:  od.tris,
				syms:  od.syms,
			}
			reused = append(reused, fr)
			continue
		}
		needIndex = append(needIndex, pathInfo{rel: rel, abs: p, info: info})
	}
	total = len(needIndex) + len(reused)

	// Fast path: nothing changed — skip rebuild entirely.
	if len(needIndex) == 0 && old != nil && old.Header.SymbolsComplete() {
		staleness.OpenTracker(rnavDir, DirtyTrackerName).Clear()
		return nil
	}

	// Worker pool — only processes files that actually need re-indexing.
	var wg sync.WaitGroup
	for w := 0; w < workers; w++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			for idx := range pathCh {
				pi := needIndex[idx]
				data, err := os.ReadFile(pi.abs)
				if err != nil {
					if progress != nil {
						n := int(done.Add(1))
						progress(n, total)
					}
					continue
				}
				entry := FileEntry{Path: pi.rel, Mtime: pi.info.ModTime().UnixNano(), Size: pi.info.Size()}
				fr := fileResult{entry: entry}
				if !isBinary(data) { // binary: recorded without trigrams; see recordBinary
					fr.tris = ExtractTrigrams(data)
					if extractSymbols != nil {
						fr.syms = extractSymbols(pi.abs, data)
					}
				}
				resultCh <- fr
				if progress != nil {
					n := int(done.Add(1))
					progress(n, total)
				}
			}
		}()
	}

	// Feed paths to workers
	go func() {
		for i := range needIndex {
			pathCh <- i
		}
		close(pathCh)
		wg.Wait()
		close(resultCh)
	}()

	type collected struct {
		entry FileEntry
		tris  []Trigram
		syms  []SymbolEntry
	}
	// Start with reused results, append newly indexed ones.
	results := make([]collected, 0, len(reused)+len(needIndex))
	for _, r := range reused {
		results = append(results, collected{entry: r.entry, tris: r.tris, syms: r.syms})
	}
	for r := range resultCh {
		results = append(results, collected{entry: r.entry, tris: r.tris, syms: r.syms})
	}
	sort.Slice(results, func(i, j int) bool {
		return results[i].entry.Path < results[j].entry.Path
	})

	files := make([]FileEntry, len(results))
	triMap := make(map[Trigram][]uint32)
	for i, r := range results {
		files[i] = r.entry
		fileID := uint32(i)
		for _, t := range r.tris {
			triMap[t] = append(triMap[t], fileID)
		}
	}

	postings, entries := BuildPostings(triMap)

	// Build symbol table with correct file IDs (after sort)
	var allSymbols []SymbolEntry
	for i, r := range results {
		fileID := uint32(i)
		for _, s := range r.syms {
			s.FileID = fileID
			allSymbols = append(allSymbols, s)
		}
	}

	// Build name postings
	var namePostData []byte
	var namePosts []NamePostEntry
	if len(allSymbols) > 0 {
		namePostData, namePosts = BuildNamePostings(allSymbols)
	}
	d := &Snapshot{
		Header: Header{
			NumFiles:    uint32(len(files)),
			NumTrigrams: uint32(len(entries)),
			GitMtime:    gitMt,
			NumSymbols:  uint32(len(allSymbols)),
			NumNameKeys: uint32(len(namePosts)),
		},
		Files:        files,
		Trigrams:     entries,
		Postings:     postings,
		Symbols:      allSymbols,
		NamePosts:    namePosts,
		NamePostings: namePostData,
	}
	if extractSymbols != nil {
		// Every file went through the extractor: the symbol table is
		// complete, however many symbols it holds (none, in a repo of text).
		d.Header.Flags |= FlagSymbolsComplete
	}
	if err := atomicio.WriteFile(filepath.Join(rnavDir, TrigramFile), d.Marshal()); err != nil {
		return fmt.Errorf("writing index: %w", err)
	}

	staleness.OpenTracker(rnavDir, DirtyTrackerName).Clear()
	return nil
}
