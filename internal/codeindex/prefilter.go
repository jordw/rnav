package codeindex

import (
	"os"
	"strings"

	"github.com/jordw/rnav/internal/rpath"
)

// ContentFilter returns a predicate that is false only for files the trigram
// index vouches cannot contain pattern, so a full-repo content scan can skip
// reading them. ok is false (no filter: read every file) when there is no
// index or the pattern is shorter than a trigram.
//
// It stays correct on a stale index: a file the index doesn't know, or one
// whose mtime or size changed since it was indexed, is always read.
func ContentFilter(rnavDir, root, pattern string) (func(path string) bool, bool) {
	if rnavDir == "" {
		return nil, false
	}
	// The index stores lowercased trigrams (case-insensitive), so query with the
	// lowercased pattern: candidates are a case-insensitive superset, and the
	// exact (case-sensitive) match is verified by the scan. Pruned files lack the
	// trigram in ANY case, so they can't contain the pattern either.
	tris := QueryTrigrams(strings.ToLower(pattern)) // nil for sub-trigram patterns
	if len(tris) == 0 {
		return nil, false
	}
	candidates, ok := Query(rnavDir, tris)
	if !ok {
		return nil, false // no index built yet
	}
	files, err := LoadFileTable(rnavDir)
	if err != nil {
		return nil, false
	}
	candidateSet := make(map[string]struct{}, len(candidates))
	for _, p := range candidates {
		candidateSet[p] = struct{}{}
	}
	indexed := make(map[string]FileEntry, len(files))
	for _, f := range files {
		indexed[f.Path] = f
	}
	return func(path string) bool {
		rel, err := rpath.Rel(root, path)
		if err != nil {
			return true // can't classify → read it (safe)
		}
		if _, isCand := candidateSet[rel]; isCand {
			return true
		}
		fe, known := indexed[rel]
		if !known {
			return true // new since the index was built — the index can't vouch for it
		}
		info, err := os.Stat(path)
		if err != nil {
			return true
		}
		// Indexed but changed since → its trigram record is stale; read to be safe.
		return info.ModTime().UnixNano() != fe.Mtime || info.Size() != fe.Size
	}, true
}
