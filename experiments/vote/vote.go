// Command vote is the DESIGN.md §12.0 acceptance-vote cost + accuracy harness.
//
// It prices rnav's central bet (DESIGN.md §6, §11.1): that an agent reading
// rendered candidate hunks and emitting a positional 1/0/? bit-vector can
// recover a scope-correct rename site-set cheaply, replacing edr's binding graph.
//
// Pipeline for one rename target (file:symbol):
//
//   - candidates: rnav's WIDEST round (DESIGN.md §6.2) — every word-bounded
//     lexical occurrence of the symbol token, no filter, no scope. This is what
//     rnav can produce without a binding graph; it is deliberately noisy.
//   - render: the §6.3 wire format the agent votes over.
//   - oracle: the BUILD. The voted ('1') subset is applied as a rename in a
//     disposable git worktree and compiled (DESIGN.md §12.0: "switch to a
//     build-based oracle — apply rename → compile"). A clean build means the
//     vote was complete + consistent; a break means a site was missed
//     (undefined) or a wrong one accepted. This replaces edr's scope-correct
//     `refs-to` oracle entirely — the harness no longer depends on edr.
//
// `prepare` renders the (blind) candidate list for a voter; `score` applies the
// returned vote and builds. The harness shells out to `git` (the widest round
// and the worktree) and the project's build command — never edr.
package main

import (
	"bufio"
	"bytes"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
)

// Target is a rename target: a file path plus the symbol name defined there.
type Target struct {
	File   string
	Symbol string
}

func parseTarget(s string) (Target, error) {
	i := strings.LastIndex(s, ":")
	if i <= 0 || i == len(s)-1 {
		return Target{}, fmt.Errorf("target must be file:symbol, got %q", s)
	}
	return Target{File: s[:i], Symbol: s[i+1:]}, nil
}

// Site is a (file, line) location — the unit of a candidate.
type Site struct {
	File string
	Line int
}

func (s Site) Key() string { return s.File + ":" + strconv.Itoa(s.Line) }

// Candidate is one widest-round occurrence, addressed by its positional id —
// the id is the vote address (DESIGN.md §6.3: position carries identity).
type Candidate struct {
	ID   int
	Site Site
	Text string // the matched source line, trimmed
}

// parseGrepLine parses one `path:line:content` line from `git grep -n`.
func parseGrepLine(line string) (Candidate, bool) {
	p1 := strings.IndexByte(line, ':')
	if p1 < 0 {
		return Candidate{}, false
	}
	rest := line[p1+1:]
	p2 := strings.IndexByte(rest, ':')
	if p2 < 0 {
		return Candidate{}, false
	}
	ln, err := strconv.Atoi(rest[:p2])
	if err != nil {
		return Candidate{}, false
	}
	return Candidate{
		Site: Site{File: line[:p1], Line: ln},
		Text: strings.TrimSpace(rest[p2+1:]),
	}, true
}

// widestRound returns every word-bounded lexical occurrence of the symbol token
// across tracked files — rnav's widest round (DESIGN.md §6.2). Candidates are
// sorted by (file, line) so ids are stable between `prepare` and `score`.
func widestRound(root string, t Target) ([]Candidate, error) {
	cmd := exec.Command("git", "grep", "-F", "-n", "-w", "-e", t.Symbol, "--", ".")
	cmd.Dir = root
	out, err := cmd.Output()
	if err != nil {
		if ee, ok := err.(*exec.ExitError); ok && ee.ExitCode() == 1 {
			return nil, nil // git grep: no matches
		}
		return nil, fmt.Errorf("git grep: %w", err)
	}
	var cands []Candidate
	sc := bufio.NewScanner(bytes.NewReader(out))
	sc.Buffer(make([]byte, 0, 1<<20), 64<<20)
	for sc.Scan() {
		if c, ok := parseGrepLine(sc.Text()); ok {
			cands = append(cands, c)
		}
	}
	sort.Slice(cands, func(i, j int) bool {
		if cands[i].Site.File != cands[j].Site.File {
			return cands[i].Site.File < cands[j].Site.File
		}
		return cands[i].Site.Line < cands[j].Site.Line
	})
	for i := range cands {
		cands[i].ID = i
	}
	return cands, nil
}

// Score is the §12.0 grade for one (target, vote) pair. With the build oracle
// the accuracy signal is Build: a clean compile of the voted subset means the
// vote was complete + consistent. The cost metrics (tokens, q-rate) never
// needed an oracle and are unchanged.
type Score struct {
	Target        string  `json:"target"`
	NCandidates   int     `json:"n_candidates"`
	AcceptCount   int     `json:"accept_count"`
	QCount        int     `json:"q_count"`
	FilesChanged  int     `json:"files_changed"`
	Build         string  `json:"build"`                 // "PASS" (consistent) | "FAIL"
	BuildError    string  `json:"build_error,omitempty"` // first error line on FAIL
	OutputTokens  int     `json:"output_tokens_est"`
	TokensPerHunk float64 `json:"tokens_per_hunk_est"`
	QRate         float64 `json:"q_rate"`
}

// scoreVote applies a positional vote as a rename of the accepted ('1') sites in
// a throwaway worktree and compiles it. '0' and '?' both reject (DESIGN.md
// §6.3); '?' is counted for the expand-rate metric. Vote chars align to
// candidate ids by position.
func scoreVote(root string, t Target, vote string) (Score, error) {
	cands, err := widestRound(root, t)
	if err != nil {
		return Score{}, err
	}
	s := Score{Target: t.File + ":" + t.Symbol, NCandidates: len(cands)}
	for i := range cands {
		var bit byte = '0'
		if i < len(vote) {
			bit = vote[i]
		}
		switch bit {
		case '1':
			s.AcceptCount++
		case '?':
			s.QCount++
		}
	}
	s.OutputTokens = len(cands) // positional bitstring: ~1 token/hunk (§6.3)
	if len(cands) > 0 {
		s.TokensPerHunk = float64(s.OutputTokens) / float64(len(cands))
		s.QRate = float64(s.QCount) / float64(len(cands))
	}

	absRoot, err := filepath.Abs(root)
	if err != nil {
		return s, err
	}
	wt, cleanup, err := makeWorktree(absRoot)
	if err != nil {
		return s, err
	}
	defer cleanup()

	s.FilesChanged, err = applyVote(wt, cands, vote, t.Symbol, t.Symbol+"__voteprobe")
	if err != nil {
		return s, fmt.Errorf("apply vote: %w", err)
	}
	if ok, berr := buildOracle(wt); ok {
		s.Build = "PASS"
	} else {
		s.Build = "FAIL"
		s.BuildError = berr
	}
	return s, nil
}

// makeWorktree creates a disposable detached worktree of root at HEAD and
// returns it with a cleanup func. The source checkout is never touched.
func makeWorktree(root string) (string, func(), error) {
	tmp, err := os.MkdirTemp("", "vote-wt-")
	if err != nil {
		return "", nil, err
	}
	wt := filepath.Join(tmp, "wt")
	if out, err := exec.Command("git", "-C", root, "worktree", "add", "--detach", wt, "HEAD").CombinedOutput(); err != nil {
		os.RemoveAll(tmp)
		return "", nil, fmt.Errorf("git worktree add: %v: %s", err, out)
	}
	cleanup := func() {
		exec.Command("git", "-C", root, "worktree", "remove", "--force", wt).Run()
		os.RemoveAll(tmp)
	}
	return wt, cleanup, nil
}

// applyVote rewrites every word-bounded occurrence of symbol -> neu on each
// accepted ('1') candidate's line. Line-oriented (no offset drift); a line with
// several occurrences is the candidate's whole line, matching git grep -n's
// line granularity. Returns the number of files changed.
func applyVote(wt string, cands []Candidate, vote, symbol, neu string) (int, error) {
	byFile := map[string]map[int]bool{}
	for i, c := range cands {
		var bit byte = '0'
		if i < len(vote) {
			bit = vote[i]
		}
		if bit != '1' {
			continue
		}
		if byFile[c.Site.File] == nil {
			byFile[c.Site.File] = map[int]bool{}
		}
		byFile[c.Site.File][c.Site.Line] = true
	}
	changed := 0
	for file, lines := range byFile {
		p := filepath.Join(wt, file)
		data, err := os.ReadFile(p)
		if err != nil {
			return changed, err
		}
		src := strings.Split(string(data), "\n")
		fileChanged := false
		for ln := range lines {
			if ln >= 1 && ln <= len(src) {
				if nw := wordReplace(src[ln-1], symbol, neu); nw != src[ln-1] {
					src[ln-1] = nw
					fileChanged = true
				}
			}
		}
		if fileChanged {
			if err := os.WriteFile(p, []byte(strings.Join(src, "\n")), 0644); err != nil {
				return changed, err
			}
			changed++
		}
	}
	return changed, nil
}

func isIdentByte(b byte) bool {
	return b == '_' || (b >= 'a' && b <= 'z') || (b >= 'A' && b <= 'Z') || (b >= '0' && b <= '9')
}

// wordReplace replaces word-bounded occurrences of old with neu in line.
func wordReplace(line, old, neu string) string {
	if old == "" {
		return line
	}
	var b strings.Builder
	for i := 0; i < len(line); {
		if i+len(old) <= len(line) && line[i:i+len(old)] == old {
			beforeOK := i == 0 || !isIdentByte(line[i-1])
			afterOK := i+len(old) == len(line) || !isIdentByte(line[i+len(old)])
			if beforeOK && afterOK {
				b.WriteString(neu)
				i += len(old)
				continue
			}
		}
		b.WriteByte(line[i])
		i++
	}
	return b.String()
}

// buildOracle compiles the worktree and reports whether it builds. Resolution
// mirrors rnav's `commit --verify`: an executable .rnav/verify, else
// $RNAV_VERIFY_CMD, else `go build ./...` for a Go module.
func buildOracle(wt string) (bool, string) {
	var cmd *exec.Cmd
	switch {
	case isExecutable(filepath.Join(wt, ".rnav", "verify")):
		cmd = exec.Command(filepath.Join(wt, ".rnav", "verify"))
	case os.Getenv("RNAV_VERIFY_CMD") != "":
		cmd = exec.Command("sh", "-c", os.Getenv("RNAV_VERIFY_CMD"))
	case fileExists(filepath.Join(wt, "go.mod")):
		cmd = exec.Command("go", "build", "./...")
	default:
		return false, "no build command (set RNAV_VERIFY_CMD or add .rnav/verify)"
	}
	cmd.Dir = wt
	out, err := cmd.CombinedOutput()
	if err != nil {
		return false, firstErrLine(out)
	}
	return true, ""
}

func isExecutable(p string) bool {
	fi, err := os.Stat(p)
	return err == nil && !fi.IsDir() && fi.Mode()&0111 != 0
}

func fileExists(p string) bool {
	fi, err := os.Stat(p)
	return err == nil && !fi.IsDir()
}

// firstErrLine returns the first line mentioning an error, else the first
// non-empty line, truncated — enough to identify the break in JSON output.
func firstErrLine(out []byte) string {
	var firstNonEmpty string
	sc := bufio.NewScanner(bytes.NewReader(out))
	sc.Buffer(make([]byte, 0, 1<<16), 1<<20)
	for sc.Scan() {
		l := strings.TrimSpace(sc.Text())
		if l == "" {
			continue
		}
		if firstNonEmpty == "" {
			firstNonEmpty = l
		}
		if strings.Contains(strings.ToLower(l), "error") {
			return truncate(l, 120)
		}
	}
	return truncate(firstNonEmpty, 120)
}

func truncate(s string, n int) string {
	if len(s) > n {
		return s[:n]
	}
	return s
}

// readContext returns lines [line-ctx, line+ctx] (1-based) of a file.
func readContext(root, file string, line, ctx int) []string {
	data, err := os.ReadFile(root + "/" + file)
	if err != nil {
		return nil
	}
	lines := strings.Split(string(data), "\n")
	lo, hi := line-ctx, line+ctx
	if lo < 1 {
		lo = 1
	}
	if hi > len(lines) {
		hi = len(lines)
	}
	var out []string
	for i := lo; i <= hi; i++ {
		out = append(out, lines[i-1])
	}
	return out
}

// renderWire renders candidates in the §6.3 vote wire format. kind is stubbed
// ("?") and ctx is plain ±ctx lines pending the Phase 1 structural engine
// (which supplies enclosing-signature context and symbol kinds).
func renderWire(root string, cands []Candidate, ctx int) string {
	var b strings.Builder
	for _, c := range cands {
		fmt.Fprintf(&b, "[%d] %s:%d  kind=?\n", c.ID, c.Site.File, c.Site.Line)
		for _, l := range readContext(root, c.Site.File, c.Site.Line, ctx) {
			fmt.Fprintf(&b, "  %s\n", l)
		}
	}
	return b.String()
}
