package plan

import (
	"bytes"
	"fmt"
	"os"
	"sort"
	"strings"

	"github.com/jordw/rnav/internal/codeindex"
	"github.com/jordw/rnav/internal/edit"
	"github.com/jordw/rnav/internal/rpath"
)

// Edit is one old→new pair of a batched replace. Edits apply in order, each to
// the content the previous ones produced, so a later edit may match text an
// earlier one wrote (dependent edits in one file).
type Edit struct {
	Old, New string
	// Scope narrows this edit to a file or directory (the block's marker label);
	// "" means the batch's --in scope.
	Scope string
	// DropLine is set when the block's new section has no lines at all: the old
	// text is deleted and, where it spans whole lines, so is its line break — the
	// line vanishes instead of leaving a blank behind.
	DropLine bool
}

// EditResult reports where one edit of a batch landed.
type EditResult struct {
	Count int    // occurrences replaced
	File  string // first file it matched in
	Line  int    // 1-based line of its first match, in Src
	// Src is the file's content as this edit saw it — after the batch's earlier
	// edits, which may have shifted lines. Line is only meaningful against Src,
	// not against the file on disk or its index.
	Src []byte
}

// Conflict-marker block syntax for batched edits (see ParseEdits).
const (
	markOld = "<<<<<<<"
	markSep = "======="
	markNew = ">>>>>>>"
)

// ParseEdits reads one or more conflict-marker blocks:
//
//	<<<<<<< old
//	text to find
//	=======
//	replacement text
//	>>>>>>> new
//
// Each block's sections are taken verbatim (no quoting or escaping at all), minus
// the final line break before the next marker, so a one-line section matches
// mid-line and a multi-line one keeps the surrounding newlines intact. A label
// after <<<<<<< other than "old" is a path that scopes that edit (so one batch
// can edit several files atomically). Blank lines between blocks are ignored;
// any other text outside a block is an error, since it is almost always a
// malformed block whose edit would otherwise be silently lost.
func ParseEdits(s string) ([]Edit, error) {
	lines := strings.Split(strings.ReplaceAll(s, "\r\n", "\n"), "\n")
	isMark := func(line, mark string) (label string, ok bool) {
		if line == mark {
			return "", true
		}
		if strings.HasPrefix(line, mark+" ") {
			return strings.TrimSpace(line[len(mark):]), true
		}
		return "", false
	}
	var edits []Edit
	for i := 0; i < len(lines); i++ {
		line := lines[i]
		label, ok := isMark(line, markOld)
		if !ok {
			if strings.TrimSpace(line) != "" {
				return nil, fmt.Errorf("edits: line %d: text outside a <<<<<<< … >>>>>>> block: %q", i+1, excerptLine(line))
			}
			continue
		}
		start := i + 1
		sep, end := -1, -1
		for j := start; j < len(lines); j++ {
			if sep < 0 && lines[j] == markSep {
				sep = j
				continue
			}
			if _, ok := isMark(lines[j], markNew); ok && sep >= 0 {
				end = j
				break
			}
			if _, ok := isMark(lines[j], markOld); ok {
				break // a new block opened before this one closed
			}
		}
		if sep < 0 || end < 0 {
			return nil, fmt.Errorf("edits: block opened at line %d is missing its %s separator or %s close", i+1, markSep, markNew)
		}
		e := Edit{
			Old:      strings.Join(lines[start:sep], "\n"),
			New:      strings.Join(lines[sep+1:end], "\n"),
			DropLine: end == sep+1,
		}
		if label != "" && label != "old" {
			e.Scope = label
		}
		if e.Old == "" {
			return nil, fmt.Errorf("edits: block at line %d has an empty old section — nothing to find", i+1)
		}
		edits = append(edits, e)
		i = end
	}
	if len(edits) == 0 {
		return nil, fmt.Errorf("edits: no <<<<<<< old / ======= / >>>>>>> new blocks found")
	}
	return edits, nil
}

func excerptLine(s string) string {
	if len(s) > 60 {
		return s[:60] + "…"
	}
	return s
}

// BatchError is a batch that failed to match: which edit, and what it looked
// for. Nothing was written.
type BatchError struct {
	Index int // 0-based edit index
	Edit  Edit
	Scope string
}

func (e *BatchError) Error() string {
	return fmt.Sprintf("edit %d: no occurrences of the old text", e.Index+1)
}

// ReplaceBatch applies edits in order, in memory, across every file in scope,
// and returns a plan with one whole-file hunk per changed file. It is
// all-or-nothing: if any edit matches nowhere (after the edits before it), it
// returns a *BatchError and no plan, so a half-applied file is impossible. The
// hunks are hash-guarded like any other plan, so Apply refuses if a file moved
// between planning and writing.
//
// Plan.Diffs holds a unified diff per changed file for previewing.
func ReplaceBatch(root string, edits []Edit, scope string) (*Plan, []EditResult, error) {
	type fileState struct {
		orig, cur []byte
		hash      string
	}
	files := map[string]*fileState{}
	var order []string
	// Candidate files: any in-scope file containing some edit's old text. A file
	// holding only text that an earlier edit *wrote* necessarily contained that
	// earlier edit's old text, so it is already a candidate.
	err := codeindex.RepoFiles(root, func(path string) error {
		data, rerr := os.ReadFile(path)
		if rerr != nil || codeindex.IsBinary(data) {
			return nil
		}
		for _, e := range edits {
			if !inScope(path, root, editScope(e, scope)) {
				continue
			}
			if old, _ := AdaptEOL(data, []byte(e.Old), nil); !bytes.Contains(data, old) {
				continue
			}
			fh, herr := edit.FileHash(path)
			if herr != nil {
				return nil
			}
			files[path] = &fileState{orig: data, cur: data, hash: fh}
			order = append(order, path)
			break
		}
		return nil
	})
	if err != nil {
		return nil, nil, err
	}
	sort.Strings(order)

	results := make([]EditResult, len(edits))
	for k, e := range edits {
		es := editScope(e, scope)
		for _, path := range order {
			fs := files[path]
			if !inScope(path, root, es) {
				continue
			}
			old, repl := AdaptEOL(fs.cur, []byte(e.Old), []byte(e.New))
			out, n, first := replaceAll(fs.cur, old, repl, e.DropLine)
			if n == 0 {
				continue
			}
			if results[k].Count == 0 {
				results[k].File, results[k].Line, results[k].Src = path, lineAt(fs.cur, first), fs.cur
			}
			results[k].Count += n
			fs.cur = out
		}
		if results[k].Count == 0 {
			return nil, nil, &BatchError{Index: k, Edit: e, Scope: es}
		}
	}

	pl := &Plan{Intent: "replace", Diffs: map[string]string{}}
	for _, path := range order {
		fs := files[path]
		if bytes.Equal(fs.orig, fs.cur) {
			continue // matched, but every edit to it cancelled out
		}
		pl.Hunks = append(pl.Hunks, Hunk{
			ID: len(pl.Hunks), File: path, Offset: 0, Len: len(fs.orig), Repl: string(fs.cur),
			FileHash: fs.hash, Line: 1,
		})
		pl.Diffs[path] = edit.UnifiedDiff(relTo(root, path), fs.orig, fs.cur)
	}
	pl.Total = len(pl.Hunks)
	return pl, results, nil
}

func editScope(e Edit, scope string) string {
	if e.Scope != "" {
		return e.Scope
	}
	return scope
}

func relTo(root, path string) string {
	if r, err := rpath.Rel(root, path); err == nil {
		return r
	}
	return path
}

// replaceAll replaces every occurrence of old in data, returning the new
// content, the count, and the offset of the first match. With dropLine, an
// occurrence that spans whole lines (starts a line, ends at a line break) takes
// its trailing line break with it.
func replaceAll(data, old, repl []byte, dropLine bool) ([]byte, int, int) {
	var out bytes.Buffer
	n, first, off := 0, -1, 0
	for {
		i := bytes.Index(data[off:], old)
		if i < 0 {
			break
		}
		pos := off + i
		end := pos + len(old)
		if first < 0 {
			first = pos
		}
		out.Write(data[off:pos])
		out.Write(repl)
		if dropLine && len(repl) == 0 && (pos == 0 || data[pos-1] == '\n') && end < len(data) && data[end] == '\n' {
			end++
		}
		off = end
		n++
	}
	if n == 0 {
		return data, 0, -1
	}
	out.Write(data[off:])
	return out.Bytes(), n, first
}

// UnescapeCandidates returns the texts an over-escaped --old may have meant:
// shell-style backslash escapes (\" \' \$ \` \\ \n \t) undone, for every subset
// of the escape kinds present — because the source may legitimately contain
// some of them (a Ruby string's \") while the agent over-escaped another (\$).
// The all-undone variant comes first. Empty when there is nothing to undo.
func UnescapeCandidates(s string) []string {
	kinds := []byte{}
	for _, c := range []byte("\"'$`\\nt") {
		if strings.Contains(s, "\\"+string(c)) {
			kinds = append(kinds, c)
		}
	}
	if len(kinds) == 0 || len(kinds) > 4 {
		if len(kinds) > 4 {
			return []string{unescape(s, kinds)}
		}
		return nil
	}
	seen := map[string]bool{s: true}
	var out []string
	for mask := (1 << len(kinds)) - 1; mask > 0; mask-- {
		var sub []byte
		for b, c := range kinds {
			if mask&(1<<b) != 0 {
				sub = append(sub, c)
			}
		}
		if u := unescape(s, sub); !seen[u] {
			seen[u] = true
			out = append(out, u)
		}
	}
	return out
}

// unescape undoes the backslash escapes of the given kinds.
func unescape(s string, kinds []byte) string {
	var b strings.Builder
	for i := 0; i < len(s); i++ {
		if s[i] == '\\' && i+1 < len(s) && bytes.IndexByte(kinds, s[i+1]) >= 0 {
			switch c := s[i+1]; c {
			case 'n':
				b.WriteByte('\n')
			case 't':
				b.WriteByte('\t')
			default:
				b.WriteByte(c)
			}
			i++
			continue
		}
		b.WriteByte(s[i])
	}
	return b.String()
}
