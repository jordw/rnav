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
//   - oracle: edr's scope-correct site-set (`edr refs-to`) — the §12.0 oracle.
//   - render: the §6.3 wire format the agent votes over.
//   - score: a supplied bit-vector vs. the oracle → precision / recall /
//     recall-residual / output-token cost.
//
// `prepare` renders the (blind) candidate list for a voter; `score` reveals the
// oracle and grades a vote. The harness shells out to `edr` (the oracle) and
// `git grep` (the widest round); product rnav will not depend on edr.
package main

import (
	"bufio"
	"bytes"
	"encoding/json"
	"fmt"
	"os"
	"os/exec"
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

// Site is a (file, line) location — the unit of both candidates and oracle sites.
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

// parseRefsLoc parses the location token that leads each `edr refs-to` reference
// line. edr uses TWO formats: cross-file refs are `path:line:col`, but same-file
// refs OMIT the path and print just `line:col`. defaultFile (the declaration's
// file, from the refs-to header) supplies the path for the same-file form —
// without this, same-file refs are mis-keyed and vanish from recall.
func parseRefsLoc(field, defaultFile string) (Site, bool) {
	parts := strings.Split(field, ":")
	switch {
	case len(parts) == 2: // line:col — same-file ref, path omitted
		ln, err := strconv.Atoi(parts[0])
		if err != nil {
			return Site{}, false
		}
		return Site{File: defaultFile, Line: ln}, true
	case len(parts) >= 3: // path:line:col (path may itself contain colons)
		ln, err := strconv.Atoi(parts[len(parts)-2])
		if err != nil {
			return Site{}, false
		}
		return Site{File: strings.Join(parts[:len(parts)-2], ":"), Line: ln}, true
	default:
		return Site{}, false
	}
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

// oracleSites returns edr's scope-correct site-set for the target (DESIGN.md
// §12.0 oracle): every reference `edr refs-to` reports, plus the declaration line.
func oracleSites(root string, t Target) (map[string]bool, error) {
	cmd := exec.Command("edr", "refs-to", t.File+":"+t.Symbol, "--root", root)
	out, err := cmd.Output()
	if err != nil {
		return nil, fmt.Errorf("edr refs-to: %w", err)
	}
	set := map[string]bool{}
	sc := bufio.NewScanner(bytes.NewReader(out))
	sc.Buffer(make([]byte, 0, 1<<20), 64<<20)
	declFile := t.File
	first := true
	for sc.Scan() {
		line := sc.Text()
		if first {
			first = false
			var hdr struct {
				File string `json:"file"`
				Decl struct {
					Line int `json:"line"`
				} `json:"decl"`
			}
			if json.Unmarshal([]byte(line), &hdr) == nil {
				if hdr.File != "" {
					declFile = hdr.File
				}
				if hdr.Decl.Line > 0 {
					set[Site{File: declFile, Line: hdr.Decl.Line}.Key()] = true
				}
			}
			continue
		}
		fields := strings.Fields(line)
		if len(fields) == 0 {
			continue
		}
		if s, ok := parseRefsLoc(fields[0], declFile); ok {
			set[s.Key()] = true
		}
	}
	return set, nil
}

// Score is the §12.0 grade for one (target, vote) pair.
type Score struct {
	Target         string  `json:"target"`
	NCandidates    int     `json:"n_candidates"`
	NOracle        int     `json:"n_oracle"`
	AcceptCount    int     `json:"accept_count"`
	QCount         int     `json:"q_count"`
	TruePos        int     `json:"true_pos"`
	FalsePos       int     `json:"false_pos"`
	FalseNeg       int     `json:"false_neg"`
	Precision      float64 `json:"precision"`
	Recall         float64 `json:"recall"`          // over oracle sites reachable in candidates
	RecallResidual int     `json:"recall_residual"` // oracle sites absent from candidates (§12.1)
	OutputTokens   int     `json:"output_tokens_est"`
	TokensPerHunk  float64 `json:"tokens_per_hunk_est"`
	QRate          float64 `json:"q_rate"`
}

// computeScore grades a positional vote against the oracle. A '1' accepts; '0'
// and '?' both reject at commit (DESIGN.md §6.3), but '?' is counted separately
// for the expand-rate metric. Vote chars align to candidate ids by position.
func computeScore(target string, cands []Candidate, oracle map[string]bool, vote string) Score {
	s := Score{Target: target, NCandidates: len(cands), NOracle: len(oracle)}

	// Which oracle sites are even reachable as candidates? (§12.1 residual.)
	candKeys := make(map[string]bool, len(cands))
	for _, c := range cands {
		candKeys[c.Site.Key()] = true
	}
	for k := range oracle {
		if !candKeys[k] {
			s.RecallResidual++
		}
	}

	for i, c := range cands {
		var bit byte = '0'
		if i < len(vote) {
			bit = vote[i]
		}
		if bit == '?' {
			s.QCount++
		}
		accept := bit == '1'
		if !accept {
			continue
		}
		s.AcceptCount++
		if oracle[c.Site.Key()] {
			s.TruePos++
		} else {
			s.FalsePos++
		}
	}

	reachable := s.NOracle - s.RecallResidual
	s.FalseNeg = reachable - s.TruePos
	if s.AcceptCount > 0 {
		s.Precision = float64(s.TruePos) / float64(s.AcceptCount)
	}
	if reachable > 0 {
		s.Recall = float64(s.TruePos) / float64(reachable)
	}
	s.OutputTokens = len(cands) // positional bitstring: ~1 token/hunk (§6.3)
	if len(cands) > 0 {
		s.TokensPerHunk = float64(s.OutputTokens) / float64(len(cands))
		s.QRate = float64(s.QCount) / float64(len(cands))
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
