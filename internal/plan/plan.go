// Package plan is rnav's pure edit compiler: (repo, intent) -> Plan (DESIGN.md
// §5.2, §6). A Plan is a value the agent holds and hands back to commit; the
// planner mutates nothing. For `rename`, it drives internal/refs to produce one
// ordered candidate Hunk per code occurrence of the old name; the agent votes a
// bit-vector, and commit applies the accepted subset via the hash-guarded splice.
package plan

import (
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"fmt"
	"os"
	"path/filepath"
	"sort"
	"strings"

	"github.com/jordw/rnav/internal/codeindex"
	"github.com/jordw/rnav/internal/edit"
	"github.com/jordw/rnav/internal/refs"
)

// Hunk is one candidate splice, addressed by its positional ID (the vote
// address — DESIGN.md §6.3).
type Hunk struct {
	ID       int
	File     string
	Offset   int    // byte offset of the splice point
	Len      int    // bytes replaced
	Repl     string // replacement bytes
	FileHash string // hash of the file at plan time (the TOCTOU guard)
	Line     int    // for rendering
	Text     string // the source line, for the ballot
	Class    string // "code" | "comment" | "string" — the occurrence class (--include-text)
}

// SiteRef is a location that the rename did NOT touch but that the agent may
// want to review — used for the detect-and-warn signal (StringHits below).
type SiteRef struct {
	File string
	Line int
	Text string
}

// Plan is the value the planner produces. It is re-derivable: commit recomputes
// it from the same intent over the current repo and checks nothing moved.
type Plan struct {
	Intent string
	Hunks  []Hunk
	Total  int // total code candidates before round filtering (for "N more in wider rounds")
	// StringHits are occurrences of oldName inside string literals. They are NOT
	// renamed (they aren't code), but a non-zero count is the honest detect-and-warn
	// signal for token-hidden dispatch — reflection, string-keyed lookup, macro /
	// codegen — that a lexical rename provably cannot see (DESIGN.md §8, §11.1, §12.1).
	// The planner surfaces them; it does not guess whether they are real refs.
	StringHits []SiteRef
}

// Rename compiles a rename intent into a Plan: every code occurrence of oldName
// becomes a candidate Hunk replacing it with newName. Comment/string occurrences
// are filtered by the classification pass (refs), so the candidates are the
// high-precision set the agent votes over. scope ("" = repo-wide) restricts
// candidates to a file or directory (--in, DESIGN.md §5) — the manual answer to
// the widest-round ballot on common names.
//
// includeText (--include-text) widens the candidate set to comment and string
// occurrences too, each tagged with its Class, so a single reviewed ballot can
// sweep a token out of code AND prose/artifacts in one pass — instead of a
// code-only rename plus a separate, unguarded `replace` for the comments. The
// non-code hunks are still voted (a comment may mention the word in a sense you
// don't want renamed), so precision stays with the agent. When off, the old
// behavior holds: code-only, with string hits surfaced as a warning (StringHits).
func Rename(root, oldName, newName, scope, round string, includeText, substring bool) (*Plan, error) {
	if substring {
		return renameSubstring(root, oldName, newName, scope, includeText)
	}
	occ, err := refs.Find(root, oldName)
	if err != nil {
		return nil, err
	}
	hashes := map[string]string{}
	var hunks []Hunk
	var stringHits []SiteRef
	for _, o := range occ {
		if !inScope(o.File, root, scope) {
			continue
		}
		if o.Class != refs.Code && !includeText {
			// Code-only mode: never rewrite comment/string occurrences. String
			// hits are the detect-and-warn signal (token-hidden dispatch);
			// comments are dropped.
			if o.Class == refs.String {
				stringHits = append(stringHits, SiteRef{File: o.File, Line: o.Line, Text: o.Text})
			}
			continue
		}
		fh, ok := hashes[o.File]
		if !ok {
			h, herr := edit.FileHash(o.File)
			if herr != nil {
				continue
			}
			fh, hashes[o.File] = h, h
		}
		hunks = append(hunks, Hunk{
			File:     o.File,
			Offset:   o.Byte,
			Len:      len(oldName),
			Repl:     newName,
			FileHash: fh,
			Line:     o.Line,
			Text:     o.Text,
			Class:    classLabel(o.Class),
		})
	}
	total := len(hunks)
	hunks = filterRound(hunks, root, round)
	// Stable order (file, offset) so ids are reproducible between plan and commit.
	sort.SliceStable(hunks, func(i, j int) bool {
		if hunks[i].File != hunks[j].File {
			return hunks[i].File < hunks[j].File
		}
		return hunks[i].Offset < hunks[j].Offset
	})
	for i := range hunks {
		hunks[i].ID = i
	}
	return &Plan{Intent: fmt.Sprintf("rename %s->%s", oldName, newName), Hunks: hunks, Total: total, StringHits: stringHits}, nil
}

// filterRound narrows hunks by locality (DESIGN.md §6.2) — a universal signal
// (every language has files/dirs), pure ordering so it costs no recall (the
// widest round is the backstop). The locality center is the modal directory (the
// symbol's home, where decl + same-package callers cluster):
//
//	tight  — same directory as the center
//	wide   — same top-level path segment as the center
//	widest — everything (default)
func filterRound(hunks []Hunk, root, round string) []Hunk {
	if (round != "tight" && round != "wide") || len(hunks) == 0 {
		return hunks // "", "widest", or anything unrecognized → no narrowing
	}
	dirCount := map[string]int{}
	for _, h := range hunks {
		dirCount[dirOf(h.File, root)]++
	}
	center, best := "", -1
	for d, c := range dirCount {
		if c > best || (c == best && d < center) { // deterministic tie-break
			center, best = d, c
		}
	}
	centerTop := firstSeg(center)

	var out []Hunk
	for _, h := range hunks {
		d := dirOf(h.File, root)
		switch round {
		case "tight":
			if d == center {
				out = append(out, h)
			}
		case "wide":
			if firstSeg(d) == centerTop {
				out = append(out, h)
			}
		}
	}
	return out
}

func dirOf(file, root string) string {
	rel := file
	if r, err := filepath.Rel(root, file); err == nil {
		rel = r
	}
	return filepath.Dir(rel)
}

func firstSeg(dir string) string {
	if i := strings.IndexByte(dir, filepath.Separator); i >= 0 {
		return dir[:i]
	}
	return dir
}

// Replace compiles a literal find/replace into a Plan: every occurrence of
// oldStr within scope becomes a Hunk replacing it with newStr (DESIGN.md §5,
// the `replace` intent — the median content edit). Unlike rename it is literal
// (not word-bounded) and unclassified — a content edit changes exactly the bytes
// the agent named, comments and strings included. Committed all-accept (no vote).
func Replace(root, oldStr, newStr, scope string) (*Plan, error) {
	if oldStr == "" {
		return nil, fmt.Errorf("replace: --old must be non-empty")
	}
	ob := []byte(oldStr)
	var hunks []Hunk
	err := codeindex.RepoFiles(root, func(path string) error {
		if !inScope(path, root, scope) {
			return nil
		}
		data, rerr := os.ReadFile(path)
		if rerr != nil {
			return nil
		}
		if !bytes.Contains(data, ob) {
			return nil
		}
		fh, herr := edit.FileHash(path)
		if herr != nil {
			return nil
		}
		for off := 0; off+len(ob) <= len(data); {
			i := bytes.Index(data[off:], ob)
			if i < 0 {
				break
			}
			pos := off + i
			hunks = append(hunks, Hunk{
				File: path, Offset: pos, Len: len(ob), Repl: newStr,
				FileHash: fh, Line: lineAt(data, pos), Text: lineTextAt(data, pos),
			})
			off = pos + len(ob)
		}
		return nil
	})
	if err != nil {
		return nil, err
	}
	sort.SliceStable(hunks, func(i, j int) bool {
		if hunks[i].File != hunks[j].File {
			return hunks[i].File < hunks[j].File
		}
		return hunks[i].Offset < hunks[j].Offset
	})
	for i := range hunks {
		hunks[i].ID = i
	}
	return &Plan{Intent: "replace", Hunks: hunks, Total: len(hunks)}, nil
}

// lineAt returns the 1-based line number of byte offset pos.
// caseVariant is one (search, replace) pair of a substring rename, e.g.
// {"rnav","rnav"} / {"Rnav","Rnav"} / {"RNAV","RNAV"}.
type caseVariant struct{ old, new string }

// caseVariants expands a token rename into its three case forms — lower, Title,
// and UPPER — so a single --substring rename sweeps every case the concept wears
// across identifier styles: rnav in rnavDir (lower), HomeRnavDir (Title), RNAV_HOME
// (UPPER). The replacement adopts the matched case, so RNAV→RNAV but rnav→rnav.
func caseVariants(old, new string) []caseVariant {
	lo, ln := strings.ToLower(old), strings.ToLower(new)
	title := func(s string) string {
		if s == "" {
			return s
		}
		return strings.ToUpper(s[:1]) + s[1:]
	}
	cands := []caseVariant{
		{lo, ln},
		{title(lo), title(ln)},
		{strings.ToUpper(old), strings.ToUpper(new)},
	}
	seen := map[string]bool{}
	var out []caseVariant
	for _, v := range cands {
		if v.old == "" || seen[v.old] {
			continue
		}
		seen[v.old] = true
		out = append(out, v)
	}
	return out
}

// renameSubstring compiles a case-aware substring rename (--substring): it
// matches oldName as a substring inside larger tokens, in each case form, and
// emits one class-tagged Hunk per occurrence for the vote. Recall is broad (raw
// substring); precision is the vote's — false positives (the token inside an
// unrelated word) are rejected on the ballot, not blindly applied. With
// includeText off, only code occurrences are candidates.
func renameSubstring(root, oldName, newName, scope string, includeText bool) (*Plan, error) {
	type loc struct {
		file string
		off  int
	}
	hashes := map[string]string{}
	seen := map[loc]bool{}
	var hunks []Hunk
	for _, v := range caseVariants(oldName, newName) {
		occ, err := refs.FindSubstring(root, v.old)
		if err != nil {
			return nil, err
		}
		for _, o := range occ {
			if !inScope(o.File, root, scope) {
				continue
			}
			if o.Class != refs.Code && !includeText {
				continue
			}
			if seen[loc{o.File, o.Byte}] {
				continue // a position is claimed by at most one case variant
			}
			seen[loc{o.File, o.Byte}] = true
			fh, ok := hashes[o.File]
			if !ok {
				h, herr := edit.FileHash(o.File)
				if herr != nil {
					continue
				}
				fh, hashes[o.File] = h, h
			}
			hunks = append(hunks, Hunk{
				File:     o.File,
				Offset:   o.Byte,
				Len:      len(v.old),
				Repl:     v.new,
				FileHash: fh,
				Line:     o.Line,
				Text:     o.Text,
				Class:    classLabel(o.Class),
			})
		}
	}
	sort.SliceStable(hunks, func(i, j int) bool {
		if hunks[i].File != hunks[j].File {
			return hunks[i].File < hunks[j].File
		}
		return hunks[i].Offset < hunks[j].Offset
	})
	for i := range hunks {
		hunks[i].ID = i
	}
	return &Plan{
		Intent: fmt.Sprintf("rename %s->%s (substring)", oldName, newName),
		Hunks:  hunks,
		Total:  len(hunks),
	}, nil
}

// classLabel maps a refs occurrence class to the Hunk.Class tag shown on the
// ballot, so a reviewer can tell a code reference from a comment/string mention.
func classLabel(c refs.Class) string {
	switch c {
	case refs.Comment:
		return "comment"
	case refs.String:
		return "string"
	default:
		return "code"
	}
}

// Drop compiles a deletion of the inclusive line range [lo,hi] in file into a
// single-hunk Plan. It is range-addressed — the selection is the line span, so
// the caller never reproduces the bytes (the answer to "deletes are clumsy as
// literal --old"). commit applies it via the same hash-guarded splice; the empty
// replacement makes Transaction collapse a following blank line (the gap closes).
func Drop(root, file string, lo, hi int) (*Plan, error) {
	return rangeEdit(root, file, lo, hi, "", "drop")
}

// ReplaceRange compiles a replacement of the inclusive line range [lo,hi] in
// file with newText (no --old needed — the range is the selection). Because the
// address is a *line* range, the edit is line-oriented: if the replaced span was
// newline-terminated and newText is not, a trailing newline is added so whole
// lines map to whole lines (you get "NEW", not "NEWnextline"). Pass your own
// trailing newline(s) for multi-line content; it is not doubled.
func ReplaceRange(root, file string, lo, hi int, newText string) (*Plan, error) {
	return rangeEdit(root, file, lo, hi, newText, "replace")
}

func rangeEdit(root, file string, lo, hi int, repl, intent string) (*Plan, error) {
	if lo < 1 || hi < lo {
		return nil, fmt.Errorf("%s: invalid line range %d-%d", intent, lo, hi)
	}
	data, err := os.ReadFile(file)
	if err != nil {
		return nil, err
	}
	start, end, ok := rangeSpan(data, lo, hi)
	if !ok {
		return nil, fmt.Errorf("%s: line range %d-%d is out of bounds (%s has %d line(s))",
			intent, lo, hi, filepath.Base(file), lineCount(data))
	}
	// Line-oriented replace: when the span ended with a newline, keep the
	// result a whole line by terminating non-empty content with one too.
	if intent == "replace" && repl != "" && end > 0 && data[end-1] == '\n' && !strings.HasSuffix(repl, "\n") {
		repl += "\n"
	}
	fh, err := edit.FileHash(file)
	if err != nil {
		return nil, err
	}
	h := Hunk{
		File: file, Offset: start, Len: end - start, Repl: repl,
		FileHash: fh, ID: 0, Line: lo, Text: lineTextAt(data, start),
	}
	return &Plan{Intent: intent, Hunks: []Hunk{h}, Total: 1}, nil
}

// rangeSpan returns the byte span [start,end) covering whole lines lo..hi
// inclusive: start is the first byte of line lo, end is just past line hi's
// terminating '\n' (or EOF if hi is the last line). Deleting that span removes
// the lines cleanly. ok is false if lo is past the end of the file.
func rangeSpan(data []byte, lo, hi int) (start, end int, ok bool) {
	start, end = -1, -1
	if lo == 1 {
		start = 0
	}
	nl := 0
	for i := 0; i < len(data); i++ {
		if data[i] != '\n' {
			continue
		}
		nl++ // line (nl) just ended; line (nl+1) begins at i+1
		if nl == lo-1 {
			start = i + 1
		}
		if nl == hi {
			end = i + 1
		}
	}
	if start == -1 || start >= len(data) {
		return 0, 0, false // lo is past the last real line (incl. the phantom trailing line)
	}
	if end == -1 {
		end = len(data) // hi is the last line (no trailing newline)
	}
	return start, end, true
}

// lineCount returns the number of lines, treating a trailing newline as a
// terminator (not a phantom empty line): "a\nb\n" is 2 lines, "a\nb" is 2 too.
func lineCount(data []byte) int {
	n := bytes.Count(data, []byte{'\n'})
	if len(data) > 0 && data[len(data)-1] != '\n' {
		n++
	}
	return n
}

func lineAt(data []byte, pos int) int {
	return 1 + bytes.Count(data[:pos], []byte{'\n'})
}

// lineTextAt returns the trimmed text of the line containing byte offset pos.
func lineTextAt(data []byte, pos int) string {
	start := bytes.LastIndexByte(data[:pos], '\n') + 1
	end := pos
	if i := bytes.IndexByte(data[pos:], '\n'); i >= 0 {
		end = pos + i
	} else {
		end = len(data)
	}
	return strings.TrimSpace(string(data[start:end]))
}

// Apply commits the accepted hunks (mask[i]=='1') via the hash-guarded splice:
// the Transaction re-reads each file, validates its plan-time hash (validate-all),
// then writes all atomically per file (DESIGN.md §5.2). Returns the number applied.
func (p *Plan) Apply(mask string) (int, error) {
	tx := edit.NewTransaction()
	n := 0
	for _, h := range p.Hunks {
		if !accepted(mask, h.ID) {
			continue
		}
		tx.Add(h.File, uint32(h.Offset), uint32(h.Offset+h.Len), h.Repl, h.FileHash)
		n++
	}
	if n == 0 {
		return 0, nil
	}
	if err := tx.Commit(); err != nil {
		return 0, err
	}
	return n, nil
}

// Fingerprint is a stable digest of the ordered hunk sequence — the exact
// ballot the agent voted on. It binds a positional vote mask to the plan it was
// cast against (DESIGN.md §5.2): `plan` prints it, the agent hands it back to
// `commit` via --expect, and commit refuses if its freshly re-derived plan
// digests differently. That closes the plan→commit gap: the mask is positional,
// but commit re-derives the plan from the *current* tree, so if the tree moved
// between plan and commit — a new occurrence appeared, a file shifted, a hunk
// vanished — mask bit i would silently land on a different occurrence than the
// one the agent saw. The digest covers the splice-relevant identity of each
// hunk (file, offset, length, replacement) in order; cosmetic fields (Text,
// Class, the rendered line) are excluded so a change that doesn't move any
// candidate doesn't force a needless re-vote. Empty plan → "" (nothing to guard).
func (p *Plan) Fingerprint() string {
	if len(p.Hunks) == 0 {
		return ""
	}
	h := sha256.New()
	for _, hunk := range p.Hunks {
		fmt.Fprintf(h, "%s\x00%d\x00%d\x00%s\x00", hunk.File, hunk.Offset, hunk.Len, hunk.Repl)
	}
	return hex.EncodeToString(h.Sum(nil))[:12]
}

// inScope reports whether a file is within the --in scope. scope "" means
// repo-wide (everything in). Otherwise scope is matched against the repo-relative
// path as: exact path, a basename, a path suffix, or a containing directory.
func inScope(file, root, scope string) bool {
	if scope == "" {
		return true
	}
	rel := file
	if r, err := filepath.Rel(root, file); err == nil {
		rel = r
	}
	scope = strings.TrimSuffix(scope, "/")
	switch {
	case rel == scope: // exact file
		return true
	case filepath.Base(rel) == scope: // basename, e.g. --in plan.go
		return true
	case strings.HasSuffix(rel, "/"+scope): // path suffix, e.g. --in plan/plan.go
		return true
	case strings.HasPrefix(rel, scope+"/"): // directory, e.g. --in internal/plan
		return true
	default:
		return false
	}
}

// accepted reports whether the hunk at id is accepted by the positional mask
// (a '1'). '0', '?', and a too-short mask all reject (DESIGN.md §6.3: ? -> 0 at
// commit). An empty mask accepts all (non-rename mechanical edits, §5).
func accepted(mask string, id int) bool {
	if mask == "" {
		return true
	}
	if id >= len(mask) {
		return false
	}
	return mask[id] == '1'
}

// ParseRename parses an "Old->New" intent argument.
func ParseRename(arg string) (oldName, newName string, err error) {
	a, b, ok := strings.Cut(arg, "->")
	a, b = strings.TrimSpace(a), strings.TrimSpace(b)
	if !ok || a == "" || b == "" {
		return "", "", fmt.Errorf("rename intent must be Old->New, got %q", arg)
	}
	return a, b, nil
}
