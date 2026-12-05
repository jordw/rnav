// Package search powers `files`: fulltext content search and path-glob matching
// over the repo (docs/history.md §5).
//
// Fulltext uses the persistent trigram index as a *pre-filter* — it prunes which
// files get read, never which lines match — and stays correct regardless of how
// stale the index is. A file is read (scanned) iff it is a trigram candidate, is
// unknown to the index (new since the last build), or has changed since it was
// indexed (mtime/size mismatch). Only an *unchanged, indexed, non-candidate* file
// is skipped — one the index can prove lacks a query trigram, so it cannot
// contain the (longer) pattern. The result is byte-identical to a full scan; the
// index only saves the reads of unchanged non-matching files. With no index, or a
// pattern shorter than a trigram, it degrades to the full walk+scan.
package search

import (
	"bytes"
	"os"
	"path"
	"regexp"
	"strings"

	"github.com/jordw/rnav/internal/codeindex"

	"github.com/jordw/rnav/internal/rpath"
)

// IsGlob reports whether pattern is a path glob rather than fulltext — auto-
// detected when it contains "**" or "*/" (docs/history.md §5).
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
// rnavDir is the machine-local index dir ("" to force a full scan). It uses the
// trigram index to skip reading files that provably cannot match — see the
// package doc; the results are identical to a full scan either way.
func Fulltext(root, rnavDir, pattern string) ([]LineMatch, error) {
	pred, ok := trigramPrefilter(rnavDir, root, pattern)
	if !ok {
		pred = func(string) bool { return true } // no usable index → read every file
	}
	pat := []byte(pattern)
	nl := []byte{'\n'}
	var out []LineMatch
	err := codeindex.RepoFiles(root, func(path string) error {
		if !pred(path) {
			return nil // index vouches this file lacks a query trigram
		}
		data, rerr := os.ReadFile(path)
		if rerr != nil || !bytes.Contains(data, pat) || codeindex.IsBinary(data) {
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

// trigramPrefilter builds a predicate reporting whether a file must be read for
// the given pattern. ok=false means no usable pre-filter (short pattern or no
// index) and the caller should read everything.
//
// Correctness is independent of index freshness: the predicate reads a file
// unless the index can *prove* it need not — i.e. unless the file is indexed,
// unchanged since indexing (mtime+size match), and not among the trigram
// candidates. New files (unknown to the index) and changed files (stat mismatch)
// are always read, so a stale index only reads *more* files, never fewer.
func trigramPrefilter(rnavDir, root, pattern string) (func(path string) bool, bool) {
	return codeindex.ContentFilter(rnavDir, root, pattern)
}

// Glob returns repo files whose path matches the glob pattern.
func Glob(root, pattern string) ([]FileMatch, error) {
	var out []FileMatch
	err := codeindex.RepoFiles(root, func(path string) error {
		rel, rerr := rpath.Rel(root, path)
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
// path.Match ('*' never crosses '/', on any OS). "**/" anchors the tail to the basename or a path suffix.
func MatchGlob(pattern, rel string) bool {
	base := path.Base(rel)
	if i := strings.LastIndex(pattern, "**/"); i >= 0 {
		tail := pattern[i+3:]
		if ok, _ := path.Match(tail, base); ok {
			return true
		}
		if ok, _ := path.Match(tail, rel); ok {
			return true
		}
		return false
	}
	if ok, _ := path.Match(pattern, rel); ok {
		return true
	}
	if ok, _ := path.Match(pattern, base); ok {
		return true
	}
	return false
}

// Regex returns every line matching re, across the repo. Unlike Fulltext it has
// no trigram pre-filter (a regex needn't contain any fixed trigram), so it reads
// every file; it is the explicit opt-in (`files --regex`), never the default.
func Regex(root string, re *regexp.Regexp) ([]LineMatch, error) {
	// Whole-file pre-check, multi-line so ^/$ anchor at line breaks as they do
	// per line below (a failed compile just skips the pre-check).
	whole, werr := regexp.Compile("(?m)" + re.String())
	nl := []byte{'\n'}
	var out []LineMatch
	err := codeindex.RepoFiles(root, func(path string) error {
		data, rerr := os.ReadFile(path)
		if rerr != nil || (werr == nil && !whole.Match(data)) || codeindex.IsBinary(data) {
			return nil
		}
		for n, line := range bytes.Split(data, nl) {
			line = bytes.TrimRight(line, "\r")
			if re.Match(line) {
				out = append(out, LineMatch{Path: path, Line: n + 1, Text: string(line)})
			}
		}
		return nil
	})
	return out, err
}
