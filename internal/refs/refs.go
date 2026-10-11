// Package refs is rnav's occurrence-level reference enumerator — the candidate
// source for the vote loop (DESIGN.md §4A, §6). It is the product version of the
// experiments/vote widest round: every word-bounded lexical occurrence of a
// name, but classified as code / comment / string so the precision filter
// (DESIGN.md §4A.2) can drop comment and string noise at ZERO recall cost.
//
// Recall lives in the lexical base (every textual occurrence is found);
// precision comes from classification, never from locality.
package refs

import (
	"bytes"
	"os"
	"sort"
	"strings"

	"github.com/jordw/rnav/internal/codeindex"
	"github.com/jordw/rnav/internal/codeindex/ondemand"
	"github.com/jordw/rnav/internal/lexkit"
)

// Class tags an occurrence's lexical context.
type Class uint8

const (
	Code    Class = iota // a real code identifier
	Comment              // inside a // or # or /* */ comment
	String               // inside a string literal
)

func (c Class) String() string {
	switch c {
	case Comment:
		return "comment"
	case String:
		return "string"
	default:
		return "code"
	}
}

// Occurrence is one word-bounded occurrence of the target name.
type Occurrence struct {
	File  string
	Line  int   // 1-based
	Col   int   // 1-based byte column
	Byte  int   // byte offset of the occurrence start (for splicing)
	Class Class
	Text  string // the trimmed source line
}

// Find returns every word-bounded occurrence of name across the repo at root,
// classified. Code occurrences first, then by file/line — so the high-precision
// (code) candidates lead the ballot.
func Find(root, name string) ([]Occurrence, error) {
	// Only files the index can't rule out are read: on a large repo this turns
	// a read of every file into a read of the few that hold the name.
	read, ok := codeindex.ContentFilter(ondemand.HomeRnavDir(root), root, name)
	if !ok {
		read = nil
	}
	return findWith(root, read, func(path string, data []byte) []Occurrence {
		return scanFile(path, data, name)
	})
}

// FindSubstring returns every occurrence of pattern as a raw substring — NOT
// word-bounded — across the repo, classified. This is the recall base for the
// case-aware substring rename (--substring): it matches the token inside larger
// identifiers (rnav in rnavDir / RNAV_HOME / RNAVTRI). Precision is the vote's job —
// every hit is class-tagged and voted, so false positives (rnav inside an
// unrelated word) are rejected, not blindly applied.
func FindSubstring(root, pattern string) ([]Occurrence, error) {
	return findWith(root, nil, func(path string, data []byte) []Occurrence {
		return scanFileSubstring(path, data, pattern)
	})
}

// findWith walks the repo, scans each file with scan, and returns occurrences
// ordered Code-first then by file/line so the high-precision candidates lead.
// findWith scans every walked file for which read (if non-nil) is true.
func findWith(root string, read func(path string) bool, scan func(path string, data []byte) []Occurrence) ([]Occurrence, error) {
	var occ []Occurrence
	err := codeindex.RepoFiles(root, func(path string) error {
		if read != nil && !read(path) {
			return nil
		}
		data, rerr := os.ReadFile(path)
		if rerr != nil || codeindex.IsBinary(data) {
			return nil // skip unreadable and binary files; recall is best-effort per file
		}
		occ = append(occ, scan(path, data)...)
		return nil
	})
	if err != nil {
		return nil, err
	}
	sort.SliceStable(occ, func(i, j int) bool {
		if occ[i].Class != occ[j].Class {
			return occ[i].Class < occ[j].Class // Code (0) first
		}
		if occ[i].File != occ[j].File {
			return occ[i].File < occ[j].File
		}
		return occ[i].Line < occ[j].Line
	})
	return occ, nil
}

// scanFile finds word-bounded occurrences of name in one file and classifies each.
func scanFile(path string, data []byte, name string) []Occurrence {
	hits := nameOccurrences(data, name)
	if len(hits) == 0 {
		return nil
	}
	ranges := classifiedRanges(data, styleFor(path))
	lines := lineIndex(data)
	out := make([]Occurrence, 0, len(hits))
	for _, off := range hits {
		ln, col := lines.locate(off)
		out = append(out, Occurrence{
			File:  path,
			Line:  ln,
			Col:   col,
			Byte:  off,
			Class: classOf(off, ranges),
			Text:  strings.TrimSpace(lines.text(data, ln)),
		})
	}
	return out
}

// scanFileSubstring finds raw (non-word-bounded) occurrences of pattern in one
// file and classifies each — the substring analogue of scanFile.
func scanFileSubstring(path string, data []byte, pattern string) []Occurrence {
	hits := substringOccurrences(data, []byte(pattern))
	if len(hits) == 0 {
		return nil
	}
	ranges := classifiedRanges(data, styleFor(path))
	lines := lineIndex(data)
	out := make([]Occurrence, 0, len(hits))
	for _, off := range hits {
		ln, col := lines.locate(off)
		out = append(out, Occurrence{
			File:  path,
			Line:  ln,
			Col:   col,
			Byte:  off,
			Class: classOf(off, ranges),
			Text:  strings.TrimSpace(lines.text(data, ln)),
		})
	}
	return out
}

// substringOccurrences returns the byte offsets of every occurrence of pat,
// non-overlapping, with no identifier-boundary requirement.
func substringOccurrences(src, pat []byte) []int {
	if len(pat) == 0 {
		return nil
	}
	var out []int
	for i := 0; i+len(pat) <= len(src); {
		if bytes.Equal(src[i:i+len(pat)], pat) {
			out = append(out, i)
			i += len(pat)
		} else {
			i++
		}
	}
	return out
}

// nameOccurrences returns the byte offsets of every word-bounded occurrence of
// name (identifier boundaries on both sides).
func nameOccurrences(src []byte, name string) []int {
	nb := []byte(name)
	if len(nb) == 0 {
		return nil
	}
	var out []int
	for i := 0; i+len(nb) <= len(src); {
		if bytes.Equal(src[i:i+len(nb)], nb) &&
			!isIdentByte(byteAt(src, i-1)) &&
			!isIdentByte(byteAt(src, i+len(nb))) {
			out = append(out, i)
			i += len(nb)
		} else {
			i++
		}
	}
	return out
}

func byteAt(src []byte, i int) byte {
	if i < 0 || i >= len(src) {
		return 0
	}
	return src[i]
}

func isIdentByte(c byte) bool {
	return lexkit.IsASCIIAlnum(c) || c == '_'
}

// rng is a byte range [start,end) with a non-code class.
type rng struct {
	start, end int
	class      Class
}

// classOf returns the class of the occurrence at off (Code unless inside a
// comment or string range).
func classOf(off int, ranges []rng) Class {
	// ranges are sorted by start; linear scan is fine for typical file sizes.
	for _, r := range ranges {
		if off >= r.start && off < r.end {
			return r.class
		}
		if r.start > off {
			break
		}
	}
	return Code
}

// commentStyle describes a language family's comment and string syntax.
type commentStyle struct {
	line       []string // line-comment markers
	blockOpen  string   // "" if none
	blockClose string
	quotes     string // string-delimiter bytes
}

var cLike = commentStyle{line: []string{"//"}, blockOpen: "/*", blockClose: "*/", quotes: "\"'`"}
var hashLike = commentStyle{line: []string{"#"}, quotes: "\"'"}
var luaLike = commentStyle{line: []string{"--"}, blockOpen: "--[[", blockClose: "]]", quotes: "\"'"}

var styleByExt = map[string]commentStyle{
	".go": cLike, ".c": cLike, ".h": cLike, ".cpp": cLike, ".hpp": cLike, ".cc": cLike,
	".java": cLike, ".cs": cLike, ".kt": cLike, ".swift": cLike, ".rs": cLike,
	".ts": cLike, ".tsx": cLike, ".js": cLike, ".jsx": cLike, ".php": cLike,
	".scala": cLike, ".zig": cLike,
	".py": hashLike, ".rb": hashLike, ".sh": hashLike,
	".lua": luaLike,
}

func styleFor(path string) commentStyle {
	if i := strings.LastIndexByte(path, '.'); i >= 0 {
		if st, ok := styleByExt[path[i:]]; ok {
			return st
		}
	}
	return cLike
}

// classifiedRanges scans src once and returns the comment and string byte ranges
// (sorted by start). A generic pass over the family's markers — imperfect on
// exotic syntax (raw strings, nested block comments, python triple-quotes) but
// it removes the comment/string noise that dominates raw-grep candidates.
func classifiedRanges(src []byte, st commentStyle) []rng {
	var out []rng
	i, n := 0, len(src)
	for i < n {
		if lc := matchLineComment(src, i, st.line); lc > 0 {
			start := i + lc
			j := start
			for j < n && src[j] != '\n' {
				j++
			}
			out = append(out, rng{i, j, Comment})
			i = j
			continue
		}
		if st.blockOpen != "" && hasPrefixAt(src, i, st.blockOpen) {
			start := i
			j := i + len(st.blockOpen)
			for j < n && !hasPrefixAt(src, j, st.blockClose) {
				j++
			}
			j += len(st.blockClose)
			if j > n {
				j = n
			}
			out = append(out, rng{start, j, Comment})
			i = j
			continue
		}
		if c := src[i]; strings.IndexByte(st.quotes, c) >= 0 {
			start := i
			j := i + 1
			for j < n {
				if src[j] == '\\' {
					j += 2
					continue
				}
				if src[j] == c {
					j++
					break
				}
				if src[j] == '\n' && c != '`' { // unterminated single-line string
					break
				}
				j++
			}
			out = append(out, rng{start, j, String})
			i = j
			continue
		}
		i++
	}
	return out
}

func matchLineComment(src []byte, i int, markers []string) int {
	for _, m := range markers {
		if hasPrefixAt(src, i, m) {
			return len(m)
		}
	}
	return 0
}

func hasPrefixAt(src []byte, i int, p string) bool {
	if i+len(p) > len(src) {
		return false
	}
	return string(src[i:i+len(p)]) == p
}

// lineTable maps byte offsets to 1-based line/column.
type lineTable struct {
	starts []int // byte offset of the start of each line
}

func lineIndex(src []byte) lineTable {
	starts := []int{0}
	for i, b := range src {
		if b == '\n' {
			starts = append(starts, i+1)
		}
	}
	return lineTable{starts: starts}
}

func (lt lineTable) locate(off int) (line, col int) {
	// binary search for the last line start <= off
	lo, hi := 0, len(lt.starts)-1
	for lo < hi {
		mid := (lo + hi + 1) / 2
		if lt.starts[mid] <= off {
			lo = mid
		} else {
			hi = mid - 1
		}
	}
	return lo + 1, off - lt.starts[lo] + 1
}

func (lt lineTable) text(src []byte, line int) string {
	if line < 1 || line > len(lt.starts) {
		return ""
	}
	start := lt.starts[line-1]
	end := len(src)
	if line < len(lt.starts) {
		end = lt.starts[line] - 1 // exclude the newline
	}
	return string(src[start:end])
}
