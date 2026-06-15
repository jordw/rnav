// Package search powers `files`: fulltext content search and path-glob matching
// over the repo (DESIGN.md §5). Like the rest of the read core it runs on-demand
// (walk + scan) — no persistent trigram index yet. The trigram store is a future
// speed layer, not a correctness dependency.
package search

import (
	"bytes"
	"os"
	"path/filepath"
	"strings"

	"github.com/jordw/rnav/internal/codeindex"
)

// IsGlob reports whether pattern is a path glob rather than fulltext — auto-
// detected when it contains "**" or "*/" (DESIGN.md §5).
func IsGlob(pattern string) bool {
	return strings.Contains(pattern, "**") || strings.Contains(pattern, "*/")
}

// FileMatch is one matched file. Count is the occurrence count for fulltext, 0
// for glob matches.
type FileMatch struct {
	Path  string
	Count int
}

// Fulltext returns repo files whose content contains pattern, with per-file
// occurrence counts.
func Fulltext(root, pattern string) ([]FileMatch, error) {
	pat := []byte(pattern)
	var out []FileMatch
	err := codeindex.RepoFiles(root, func(path string) error {
		data, rerr := os.ReadFile(path)
		if rerr != nil {
			return nil
		}
		if n := bytes.Count(data, pat); n > 0 {
			out = append(out, FileMatch{Path: path, Count: n})
		}
		return nil
	})
	return out, err
}

// Glob returns repo files whose path matches the glob pattern.
func Glob(root, pattern string) ([]FileMatch, error) {
	var out []FileMatch
	err := codeindex.RepoFiles(root, func(path string) error {
		rel, rerr := filepath.Rel(root, path)
		if rerr != nil {
			rel = path
		}
		if MatchGlob(pattern, rel) {
			out = append(out, FileMatch{Path: path})
		}
		return nil
	})
	return out, err
}

// MatchGlob matches a glob pattern against a repo-relative path. Supports "**"
// (any leading path segments) plus standard single-segment "*"/"?" via
// filepath.Match. "**/" anchors the tail to the basename or a path suffix.
func MatchGlob(pattern, rel string) bool {
	base := filepath.Base(rel)
	if i := strings.LastIndex(pattern, "**/"); i >= 0 {
		tail := pattern[i+3:]
		if ok, _ := filepath.Match(tail, base); ok {
			return true
		}
		if ok, _ := filepath.Match(tail, rel); ok {
			return true
		}
		return false
	}
	if ok, _ := filepath.Match(pattern, rel); ok {
		return true
	}
	if ok, _ := filepath.Match(pattern, base); ok {
		return true
	}
	return false
}
