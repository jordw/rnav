// Package plan is rnav's pure edit compiler: (repo, intent) -> Plan (docs/history.md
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
	"path"
	"path/filepath"
	"sort"
	"strings"
	"sync"

	"github.com/jordw/rnav/internal/codeindex"
	"github.com/jordw/rnav/internal/edit"
	"github.com/jordw/rnav/internal/editcore/rnavcore/fingerprint"
	votemask "github.com/jordw/rnav/internal/editcore/rnavcore/mask"
	"github.com/jordw/rnav/internal/editcore/rt"
	"github.com/jordw/rnav/internal/refs"
	"github.com/jordw/rnav/internal/rpath"
)

// Hunk is one candidate splice, addressed by its positional ID (the vote
// address — docs/history.md §6.3).
type Hunk struct {
	ID       int
	File     string
	Offset   int    // byte offset of the splice point
	Len      int    // bytes replaced
	Repl     string // replacement bytes
	FileHash string // hash of the file at plan time (the TOCTOU guard)
	Line     int    // for rendering
	Text     string // the source line, for the ballot
	Class    string // "code" | "comment" | "string" — the occurrence class (ranking hint)
	// Suspect marks a comment/string hunk whose class the classifier is unsure
	// of (it sits in a string or comment that never closed).
	Suspect bool
	// CloseGap marks a whole-line deletion (drop) that also collapses the blank
	// lines after it. Literal replaces never set it: they change exactly the
	// bytes named.
	CloseGap bool
}

// Plan is the value the planner produces. It is re-derivable: commit recomputes
// it from the same intent over the current repo and checks nothing moved.
type Plan struct {
	Intent string
	Hunks  []Hunk
	Total  int // total candidates before round filtering (for "N more in wider rounds")
	// Diffs, when set, holds a unified diff per changed file (batched replace),
	// keyed by absolute path — the preview for whole-file hunks.
	Diffs map[string]string
}

// Rename compiles a rename intent into a Plan: every word-bounded occurrence of
// oldName becomes a candidate Hunk replacing it with newName. scope ("" =
// repo-wide) restricts candidates to a file or directory (--in, docs/history.md §5) —
// the manual answer to the widest-round ballot on common names.
//
// Classification (code / comment / string) is a *ranking hint, not a filter*
// (docs/history.md §4A.2, §8). Every occurrence is a votable candidate; code hunks
// sort first, comment/string hunks fall to the tail where a short mask
// auto-rejects them (accepted() rejects ids past the mask). This keeps recall at
// 100% of textual occurrences: a misclassification (e.g. a Rust lifetime `'a`
// read as a string, hiding a real code use of the type after it) can only
// mis-rank or mis-label an occurrence — never silently drop it from the ballot.
// The alternative (filtering on class) made the fallible lexer load-bearing and
// could delete a true site the agent never got to vote on. So the vote, not the
// classifier, decides which sites are real; the classifier only orders them. It
// also means a single ballot sweeps code AND comments/strings (dynamic dispatch,
// prose) in one reviewed pass — vote the tail up where it's a real site.
func Rename(root, oldName, newName, scope, round string, substring bool) (*Plan, error) {
	if substring {
		return renameSubstring(root, oldName, newName, scope)
	}
	occ, err := refs.Find(root, oldName)
	if err != nil {
		return nil, err
	}
	fc := fileCache{}
	var hunks []Hunk
	for _, o := range occ {
		if !inScope(o.File, root, scope) {
			continue
		}
		data, fh, ok := fc.load(o.File)
		if !ok || !holdsAt(data, o.Byte, oldName) {
			continue
		}
		hunks = append(hunks, Hunk{
			File:     o.File,
			Offset:   o.Byte,
			Len:      len(oldName),
			Repl:     newName,
			FileHash: fh,
			Line:     o.Line,
			Text:     markedLine(data, o.Byte, len(oldName)),
			Class:    classLabel(o.Class),
			Suspect:  o.Suspect,
		})
	}
	total := len(hunks)
	hunks = filterRound(hunks, root, round)
	sortHunksCodeFirst(hunks)
	for i := range hunks {
		hunks[i].ID = i
	}
	return &Plan{Intent: fmt.Sprintf("rename %s->%s", oldName, newName), Hunks: hunks, Total: total}, nil
}

// classRank orders occurrence classes for the ballot: code first, then comment,
// then string. Non-code hunks land in the tail where a short vote mask
// auto-rejects them (docs/history.md §4A.2 — classification ranks, never filters).
func classRank(label string) int {
	switch label {
	case "code":
		return 0
	case "comment":
		return 1
	default: // "string"
		return 2
	}
}

// sortHunksCodeFirst orders hunks (class, file, offset) so code candidates take
// the low ids and comment/string candidates form a tail. Deterministic, so ids
// are reproducible between plan and commit (the fingerprint depends on it).
func sortHunksCodeFirst(hunks []Hunk) {
	sort.SliceStable(hunks, func(i, j int) bool {
		if ri, rj := classRank(hunks[i].Class), classRank(hunks[j].Class); ri != rj {
			return ri < rj
		}
		if hunks[i].File != hunks[j].File {
			return hunks[i].File < hunks[j].File
		}
		return hunks[i].Offset < hunks[j].Offset
	})
}

// filterRound narrows hunks by locality (docs/history.md §6.2) — a universal signal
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
	if r, err := rpath.Rel(root, file); err == nil {
		rel = r
	}
	return path.Dir(rel)
}

func firstSeg(dir string) string {
	if i := strings.IndexByte(dir, '/'); i >= 0 {
		return dir[:i]
	}
	return dir
}

// Replace compiles a literal find/replace into a Plan: every occurrence of
// oldStr within scope becomes a Hunk replacing it with newStr (docs/history.md §5,
// the `replace` intent — the median content edit). Unlike rename it is literal
// (not word-bounded) and unclassified — a content edit changes exactly the bytes
// the agent named, comments and strings included. Committed all-accept (no vote).
func Replace(root, oldStr, newStr, scope string) (*Plan, error) {
	if oldStr == "" {
		return nil, fmt.Errorf("replace: --old must be non-empty")
	}
	var hunks []Hunk
	err := codeindex.RepoFiles(root, func(path string) error {
		if !inScope(path, root, scope) {
			return nil
		}
		data, rerr := readSource(path)
		if rerr != nil || codeindex.IsBinary(data) {
			return nil
		}
		ob, nb := AdaptEOL(data, []byte(oldStr), []byte(newStr))
		if !bytes.Contains(data, ob) {
			return nil
		}
		fh := edit.HashBytes(data)
		for off := 0; off+len(ob) <= len(data); {
			i := bytes.Index(data[off:], ob)
			if i < 0 {
				break
			}
			pos := off + i
			hunks = append(hunks, Hunk{
				File: path, Offset: pos, Len: len(ob), Repl: string(nb),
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
// unrelated word) are rejected on the ballot, not blindly applied. As in Rename,
// classification ranks (code first) but never filters: comment/string
// occurrences are votable tail candidates, not dropped.
func renameSubstring(root, oldName, newName, scope string) (*Plan, error) {
	type loc struct {
		file string
		off  int
	}
	fc := fileCache{}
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
			if seen[loc{o.File, o.Byte}] {
				continue // a position is claimed by at most one case variant
			}
			seen[loc{o.File, o.Byte}] = true
			data, fh, ok := fc.load(o.File)
			if !ok || !holdsAt(data, o.Byte, v.old) {
				continue
			}
			hunks = append(hunks, Hunk{
				File:     o.File,
				Offset:   o.Byte,
				Len:      len(v.old),
				Repl:     v.new,
				FileHash: fh,
				Line:     o.Line,
				Text:     markedLine(data, o.Byte, len(v.old)),
				Class:    classLabel(o.Class),
				Suspect:  o.Suspect,
			})
		}
	}
	sortHunksCodeFirst(hunks)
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

// Insert compiles an insertion: text spliced in at byte offset off of file (a
// zero-length hunk), guarded by the file hash like every edit. The caller
// picks the offset (a line boundary) and the surrounding newlines.
func Insert(root, file string, off int, text string) (*Plan, error) {
	data, err := readSource(file)
	if err != nil {
		return nil, err
	}
	if off < 0 || off > len(data) {
		return nil, fmt.Errorf("insert: offset %d is outside %s (%d bytes)", off, filepath.Base(file), len(data))
	}
	fh := edit.HashBytes(data)
	h := Hunk{File: file, Offset: off, Len: 0, Repl: text, FileHash: fh, Line: lineAt(data, off), Text: lineTextAt(data, off)}
	return &Plan{Intent: "insert", Hunks: []Hunk{h}, Total: 1}, nil
}

func rangeEdit(root, file string, lo, hi int, repl, intent string) (*Plan, error) {
	if lo < 1 || hi < lo {
		return nil, fmt.Errorf("%s: invalid line range %d-%d", intent, lo, hi)
	}
	data, err := readSource(file)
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
	fh := edit.HashBytes(data)
	h := Hunk{
		File: file, Offset: start, Len: end - start, Repl: repl,
		FileHash: fh, ID: 0, Line: lo, Text: lineTextAt(data, start),
		CloseGap: intent == "drop",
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
// then writes all atomically per file (docs/history.md §5.2). Returns the number applied.
func (p *Plan) Apply(mask string) (int, error) {
	tx := edit.NewTransaction()
	n := 0
	for _, h := range p.Hunks {
		if !accepted(mask, h.ID) {
			continue
		}
		if h.CloseGap {
			tx.AddDelete(h.File, uint32(h.Offset), uint32(h.Offset+h.Len), h.FileHash)
		} else {
			tx.Add(h.File, uint32(h.Offset), uint32(h.Offset+h.Len), h.Repl, h.FileHash)
		}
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
// cast against (docs/history.md §5.2): `plan` prints it, the agent hands it back to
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
	sum := sha256.Sum256(fingerprint.Preimage(fpHunks(p.Hunks)))
	return hex.EncodeToString(sum[:])[:12]
}

// fpHunks is what the fingerprint covers of each hunk: file, offset, length
// and replacement. fingerprint.Preimage, generated from
// spec/RnavCore/Fingerprint.lean, writes them as "%s\x00%d\x00%d\x00%s\x00"
// per hunk; spec/Proofs/Fingerprint.lean proves two ballots give the same
// bytes only if they are the same ballot (when no file name or replacement
// holds a NUL byte).
func fpHunks(hunks []Hunk) []fingerprint.FpHunk {
	out := make([]fingerprint.FpHunk, len(hunks))
	for i, h := range hunks {
		out[i] = fingerprint.FpHunk{
			File:   []byte(h.File),
			Offset: rt.NatOf(uint64(h.Offset)),
			Len:    rt.NatOf(uint64(h.Len)),
			Repl:   []byte(h.Repl),
		}
	}
	return out
}

// inScope reports whether a file is within the --in scope. scope "" means
// repo-wide (everything in). Otherwise scope is matched against the repo-relative
// path as: exact path, a basename, a path suffix, or a containing directory.
func inScope(file, root, scope string) bool {
	if scope == "" {
		return true
	}
	if strings.Contains(scope, ",") { // several scopes (--in a,b): any of them
		for _, s := range strings.Split(scope, ",") {
			if inScope(file, root, s) {
				return true
			}
		}
		return false
	}
	scope = normScope(root, scope)
	if scope == "" { // "." — the whole repo
		return true
	}
	rel := file
	if r, err := rpath.Rel(root, file); err == nil {
		rel = r
	}
	switch {
	case rel == scope: // exact file
		return true
	case path.Base(rel) == scope: // basename, e.g. --in plan.go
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
// (a '1'). '0', '?', and a too-short mask all reject (docs/history.md §6.3: ? -> 0 at
// commit). An empty mask accepts all (non-rename mechanical edits, §5).
// Generated from spec/RnavCore/Mask.lean (proved in spec/Proofs/Mask.lean).
func accepted(mask string, id int) bool {
	return votemask.Accepted([]byte(mask), rt.NatOf(uint64(id)))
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

// scopeCache memoizes normScope: inScope runs once per walked file, and the
// normalization touches the filesystem (a symlinked scope is resolved).
var scopeCache sync.Map

// normScope puts a --in scope into the repo-relative form inScope compares
// against: cleaned (`./x/` → `x`), "." → "" (the whole repo), an absolute path
// made repo-relative, and a symlinked file replaced by its target — the walk
// lists files under their real paths only, so the link's own path would match
// nothing.
func normScope(root, scope string) string {
	key := root + "\x00" + scope
	if v, ok := scopeCache.Load(key); ok {
		return v.(string)
	}
	s := filepath.Clean(rpath.FromUser(scope)) // OS form until the end; `a\b` on Windows
	abs := s
	if !filepath.IsAbs(abs) {
		abs = filepath.Join(root, s)
	} else if r, err := rpath.Rel(root, s); err == nil && !strings.HasPrefix(r, "..") {
		s = r
	}
	if fi, err := os.Lstat(abs); err == nil && fi.Mode()&os.ModeSymlink != 0 {
		if target, err := filepath.EvalSymlinks(abs); err == nil {
			realRoot := root
			if rr, err := filepath.EvalSymlinks(root); err == nil {
				realRoot = rr
			}
			if r, err := rpath.Rel(realRoot, target); err == nil && !strings.HasPrefix(r, "..") {
				s = r
			}
		}
	}
	if s == "." {
		s = ""
	}
	s = filepath.ToSlash(s)
	scopeCache.Store(key, s)
	return s
}

// fileCache reads each candidate file once per plan and hashes those same
// bytes, so the ballot text and the TOCTOU hash describe one snapshot.
type fileCache map[string]struct {
	data []byte
	hash string
}

func (c fileCache) load(path string) ([]byte, string, bool) {
	if e, ok := c[path]; ok {
		return e.data, e.hash, e.data != nil
	}
	data, err := readSource(path)
	if err != nil {
		c[path] = struct {
			data []byte
			hash string
		}{}
		return nil, "", false
	}
	h := edit.HashBytes(data)
	c[path] = struct {
		data []byte
		hash string
	}{data, h}
	return data, h, true
}

// holdsAt reports whether data has s at byte off. The planners take offsets
// from a scan's own reading of a file and hash fileCache's: if another process
// changed the file between the two, the offset no longer names the text.
func holdsAt(data []byte, off int, s string) bool {
	return off >= 0 && off+len(s) <= len(data) && string(data[off:off+len(s)]) == s
}

// markedLine renders the source line holding [off, off+n) with the occurrence
// bracketed — `return «Foo»() + Foo()` — so two candidates on one line are
// distinguishable on the ballot. The vote is per occurrence; without the mark
// both hunks would print the same text and the voter would be guessing.
func markedLine(data []byte, off, n int) string {
	if off < 0 || off+n > len(data) {
		return ""
	}
	ls := bytes.LastIndexByte(data[:off], '\n') + 1
	le := len(data)
	if i := bytes.IndexByte(data[off+n:], '\n'); i >= 0 {
		le = off + n + i
	}
	line := string(data[ls:off]) + "«" + string(data[off:off+n]) + "»" + string(data[off+n:le])
	return strings.TrimSpace(line)
}

// AdaptEOL lets a multi-line edit written with LF line breaks (a heredoc, a
// shell string) match a CRLF file: when data has CRLF line endings and old has
// bare LFs that don't match as given, both old and new are rewritten to CRLF.
// Otherwise they are returned unchanged.
func AdaptEOL(data, old, new []byte) ([]byte, []byte) {
	if !bytes.Contains(old, []byte("\n")) || bytes.Contains(old, []byte("\r\n")) ||
		bytes.Contains(data, old) || !bytes.Contains(data, []byte("\r\n")) {
		return old, new
	}
	crlf := func(b []byte) []byte {
		return bytes.ReplaceAll(bytes.ReplaceAll(b, []byte("\r\n"), []byte("\n")), []byte("\n"), []byte("\r\n"))
	}
	return crlf(old), crlf(new)
}

// InScope reports whether file (absolute) falls under a --in scope: a file,
// a directory, a basename or a path suffix, normalized like every other --in.
// The empty scope is the whole repo.
func InScope(file, root, scope string) bool { return inScope(file, root, scope) }
