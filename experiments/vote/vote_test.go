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

// TestWordReplace covers the word-bounded site rewrite the build oracle applies:
// only standalone tokens are renamed; substrings of larger identifiers and the
// token inside another word are left alone.
func TestWordReplace(t *testing.T) {
	cases := []struct{ line, old, neu, want string }{
		{"return spawn(x)", "spawn", "spawn__v", "return spawn__v(x)"},
		{"x.spawn = spawn()", "spawn", "S", "x.S = S()"},                   // both standalone
		{"respawned := spawner()", "spawn", "S", "respawned := spawner()"}, // substrings, untouched
		{"sum + sum", "sum", "total", "total + total"},
		{"summary", "sum", "X", "summary"}, // prefix only, untouched
		{"end", "end", "fin", "fin"},
	}
	for _, c := range cases {
		if got := wordReplace(c.line, c.old, c.neu); got != c.want {
			t.Errorf("wordReplace(%q,%q,%q) = %q, want %q", c.line, c.old, c.neu, got, c.want)
		}
	}
}
