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

// FileMatch is one matched file (glob mode).
type FileMatch struct {
	Path string
}

// LineMatch is one matching line (fulltext mode) — the grep-like result an agent
// needs to locate work, not just a per-file count.
type LineMatch struct {
	Path string
	Line int // 1-based
	Text string
}

// Fulltext returns every line whose content contains pattern, across the repo.
func Fulltext(root, pattern string) ([]LineMatch, error) {
	pat := []byte(pattern)
	nl := []byte{'\n'}
	var out []LineMatch
	err := codeindex.RepoFiles(root, func(path string) error {
		data, rerr := os.ReadFile(path)
		if rerr != nil || !bytes.Contains(data, pat) {
			return nil
		}
		for n, line := range bytes.Split(data, nl) {
			if bytes.Contains(line, pat) {
				out = append(out, LineMatch{
					Path: path,
					Line: n + 1,
					Text: strings.TrimRight(string(line), "\r"),
				})
			}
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
