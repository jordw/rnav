package main

import "testing"

func TestParseTarget(t *testing.T) {
	cases := []struct {
		in      string
		file    string
		sym     string
		wantErr bool
	}{
		{"internal/output/output.go:Rel", "internal/output/output.go", "Rel", false},
		{"a/b.go:Foo", "a/b.go", "Foo", false},
		{"noColon", "", "", true},
		{"trailing:", "", "", true},
		{":leading", "", "", true},
	}
	for _, c := range cases {
		got, err := parseTarget(c.in)
		if (err != nil) != c.wantErr {
			t.Errorf("parseTarget(%q) err=%v, wantErr=%v", c.in, err, c.wantErr)
			continue
		}
		if err == nil && (got.File != c.file || got.Symbol != c.sym) {
			t.Errorf("parseTarget(%q) = %+v, want {%q %q}", c.in, got, c.file, c.sym)
		}
	}
}

func TestParseGrepLine(t *testing.T) {
	c, ok := parseGrepLine("internal/output/output.go:27:func Rel(p string) string {")
	if !ok || c.Site.File != "internal/output/output.go" || c.Site.Line != 27 {
		t.Fatalf("parseGrepLine = %+v ok=%v", c, ok)
	}
	if c.Text != "func Rel(p string) string {" {
		t.Errorf("text = %q", c.Text)
	}
	if _, ok := parseGrepLine("garbage-no-colons"); ok {
		t.Error("expected failure on malformed line")
	}
}

func TestParseRefsLoc(t *testing.T) {
	// cross-file form: path:line:col
	s, ok := parseRefsLoc("cmd/commands.go:362:26", "decl.go")
	if !ok || s.File != "cmd/commands.go" || s.Line != 362 {
		t.Fatalf("cross-file: parseRefsLoc = %+v ok=%v", s, ok)
	}
	// same-file form: line:col (path omitted) → falls back to declFile
	s, ok = parseRefsLoc("132:16", "internal/dispatch/dispatch_search.go")
	if !ok || s.File != "internal/dispatch/dispatch_search.go" || s.Line != 132 {
		t.Fatalf("same-file: parseRefsLoc = %+v ok=%v", s, ok)
	}
}

// TestComputeScore exercises the grading on a hand-built scenario: 5 candidates,
// 3 of which are the true oracle sites (one of those oracle sites is NOT among
// the candidates — a recall residual). The vote accepts 2 true + 1 false, marks
// one '?'.
func TestComputeScore(t *testing.T) {
	cands := []Candidate{
		{ID: 0, Site: Site{"a.go", 1}}, // oracle, voted 1 -> TP
		{ID: 1, Site: Site{"a.go", 2}}, // noise,  voted 0
		{ID: 2, Site: Site{"b.go", 5}}, // oracle, voted 1 -> TP
		{ID: 3, Site: Site{"b.go", 9}}, // noise,  voted 1 -> FP
		{ID: 4, Site: Site{"c.go", 3}}, // oracle, voted ? -> reject (FN)
	}
	oracle := map[string]bool{
		"a.go:1": true,
		"b.go:5": true,
		"c.go:3": true,
		"z.go:7": true, // oracle site NOT in candidates -> recall residual
	}
	got := computeScore("a.go:Foo", cands, oracle, "10110"[:4]+"?") // "1011?"

	if got.NCandidates != 5 || got.NOracle != 4 {
		t.Fatalf("counts: cands=%d oracle=%d", got.NCandidates, got.NOracle)
	}
	if got.RecallResidual != 1 {
		t.Errorf("recall_residual = %d, want 1", got.RecallResidual)
	}
	if got.TruePos != 2 || got.FalsePos != 1 {
		t.Errorf("TP=%d FP=%d, want 2/1", got.TruePos, got.FalsePos)
	}
	// reachable oracle = 4 - 1 residual = 3; FN = 3 - 2 = 1
	if got.FalseNeg != 1 {
		t.Errorf("FN=%d, want 1", got.FalseNeg)
	}
	if got.AcceptCount != 3 {
		t.Errorf("accept=%d, want 3", got.AcceptCount)
	}
	if got.QCount != 1 {
		t.Errorf("q=%d, want 1", got.QCount)
	}
	// precision = 2/3, recall = 2/3
	if got.Precision < 0.66 || got.Precision > 0.67 {
		t.Errorf("precision = %v, want ~0.667", got.Precision)
	}
	if got.Recall < 0.66 || got.Recall > 0.67 {
		t.Errorf("recall = %v, want ~0.667", got.Recall)
	}
}
