package dispatch

import (
	"os"
	"path/filepath"
	"reflect"
	"testing"

	"github.com/jordw/rnav/internal/codeindex/ondemand"
)

func TestParseIDs(t *testing.T) {
	tests := []struct {
		spec string
		n    int
		want map[int]bool
	}{
		{"all", 3, map[int]bool{0: true, 1: true, 2: true}},
		{"all", 0, map[int]bool{}},
		{"0,2", 4, map[int]bool{0: true, 2: true}},
		{" 1 , 3 ", 4, map[int]bool{1: true, 3: true}}, // whitespace tolerated
		{"1,bad,2", 4, map[int]bool{1: true, 2: true}}, // non-ints skipped, not fatal
		{"", 4, map[int]bool{}},                        // empty spec selects nothing
	}
	for _, tc := range tests {
		got := parseIDs(tc.spec, tc.n)
		if !reflect.DeepEqual(got, tc.want) {
			t.Errorf("parseIDs(%q,%d) = %v, want %v", tc.spec, tc.n, got, tc.want)
		}
	}
}

func TestTakeFlagValue(t *testing.T) {
	rest, val := takeFlagValue([]string{"rename", "Old", "--to", "New", "--round", "tight"}, "--to")
	if val != "New" {
		t.Errorf("value = %q, want New", val)
	}
	if !reflect.DeepEqual(rest, []string{"rename", "Old", "--round", "tight"}) {
		t.Errorf("rest = %v, want [rename Old --round tight]", rest)
	}

	// Flag absent → empty value, args unchanged.
	rest, val = takeFlagValue([]string{"a", "b"}, "--to")
	if val != "" || !reflect.DeepEqual(rest, []string{"a", "b"}) {
		t.Errorf("absent flag: rest=%v val=%q", rest, val)
	}

	// Trailing flag with no value → not consumed (kept in rest).
	rest, val = takeFlagValue([]string{"x", "--to"}, "--to")
	if val != "" || !reflect.DeepEqual(rest, []string{"x", "--to"}) {
		t.Errorf("dangling flag: rest=%v val=%q", rest, val)
	}
}

func TestTakeFlag(t *testing.T) {
	rest, present := takeFlag([]string{"commit", "rename", "--verify"}, "--verify")
	if !present {
		t.Error("--verify should be present")
	}
	if !reflect.DeepEqual(rest, []string{"commit", "rename"}) {
		t.Errorf("rest = %v, want [commit rename]", rest)
	}

	rest, present = takeFlag([]string{"commit", "rename"}, "--verify")
	if present {
		t.Error("--verify should be absent")
	}
	if !reflect.DeepEqual(rest, []string{"commit", "rename"}) {
		t.Errorf("rest = %v unchanged", rest)
	}
}

func TestFirstPositional(t *testing.T) {
	tests := []struct {
		args []string
		want string
	}{
		{[]string{"--in", "f.go", "replace"}, "f.go"}, // value of --in is positional-looking; first non-dash wins
		{[]string{"replace", "--old", "x"}, "replace"},
		{[]string{"--a", "--b"}, ""},
		{nil, ""},
	}
	for _, tc := range tests {
		if got := firstPositional(tc.args); got != tc.want {
			t.Errorf("firstPositional(%v) = %q, want %q", tc.args, got, tc.want)
		}
	}
}

func TestIsLineRange(t *testing.T) {
	yes := []string{"10-25", "1-1", "0-999"}
	no := []string{"10", "a-b", "10-", "-25", "10-25-30", "Symbol"}
	for _, s := range yes {
		if !isLineRange(s) {
			t.Errorf("isLineRange(%q) = false, want true", s)
		}
	}
	for _, s := range no {
		if isLineRange(s) {
			t.Errorf("isLineRange(%q) = true, want false", s)
		}
	}
}

func TestParseRenameIntent(t *testing.T) {
	// --to form
	o, n := parseRenameIntent("plan", []string{"rename", "Old"}, "New")
	if o != "Old" || n != "New" {
		t.Errorf("--to form = (%q,%q), want (Old,New)", o, n)
	}
	// Old->New form (toNew empty → parsed from arg)
	o, n = parseRenameIntent("plan", []string{"rename", "Old->New"}, "")
	if o != "Old" || n != "New" {
		t.Errorf("arrow form = (%q,%q), want (Old,New)", o, n)
	}
}

func TestParseRangeTarget(t *testing.T) {
	cases := []struct {
		in       string
		wantFile string
		wantLo   int
		wantHi   int
		wantOK   bool
	}{
		{"internal/plan/plan.go:10-25", "internal/plan/plan.go", 10, 25, true},
		{"a.go:5-5", "a.go", 5, 5, true},
		{"a.go", "", 0, 0, false},                // plain file scope, not a range
		{"internal/plan", "", 0, 0, false},        // directory scope
		{"a.go:Symbol", "", 0, 0, false},          // symbol target, not a line range
		{"a.go:10-", "", 0, 0, false},             // malformed
		{"a.go:10", "", 0, 0, false},              // single line, not a range
		{"C:/win/path.go:3-9", "C:/win/path.go", 3, 9, true}, // last colon wins
	}
	for _, c := range cases {
		f, lo, hi, ok := parseRangeTarget(c.in)
		if ok != c.wantOK || f != c.wantFile || lo != c.wantLo || hi != c.wantHi {
			t.Errorf("parseRangeTarget(%q) = (%q,%d,%d,%v), want (%q,%d,%d,%v)",
				c.in, f, lo, hi, ok, c.wantFile, c.wantLo, c.wantHi, c.wantOK)
		}
	}
}

func TestVerifyCommand_Priority(t *testing.T) {
	noEnv := func(string) string { return "" }
	withEnv := func(v string) func(string) string {
		return func(k string) string {
			if k == "RNAV_VERIFY_CMD" {
				return v
			}
			return ""
		}
	}

	// Go module, no hook, no env → go vet default.
	goRoot := t.TempDir()
	if err := os.WriteFile(filepath.Join(goRoot, "go.mod"), []byte("module x\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	if argv, label, ok := verifyCommand(goRoot, noEnv); !ok || label != "go vet ./..." || argv[0] != "go" {
		t.Errorf("go default = %v,%q,%v", argv, label, ok)
	}

	// Env override beats the Go default.
	if argv, label, ok := verifyCommand(goRoot, withEnv("swift build")); !ok || label != "$RNAV_VERIFY_CMD" || argv[0] != "sh" || argv[2] != "swift build" {
		t.Errorf("env override = %v,%q,%v", argv, label, ok)
	}

	// Non-Go project, nothing configured → skip (ok=false), not a silent pass.
	if _, _, ok := verifyCommand(t.TempDir(), noEnv); ok {
		t.Error("expected ok=false for an unconfigured non-Go project")
	}

	// Project hook wins over everything, including the env override.
	hookRoot := t.TempDir()
	if err := os.MkdirAll(filepath.Join(hookRoot, ".rnav"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(hookRoot, ".rnav", "verify"), []byte("#!/bin/sh\nexit 0\n"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(hookRoot, "go.mod"), []byte("module x\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	if argv, label, ok := verifyCommand(hookRoot, withEnv("ignored")); !ok || label != ".rnav/verify" || len(argv) != 1 {
		t.Errorf("hook priority = %v,%q,%v", argv, label, ok)
	}
}

func TestInNote(t *testing.T) {
	if got := inNote(""); got != "" {
		t.Errorf("inNote(\"\") = %q, want empty", got)
	}
	if got := inNote("pkg/file.go"); got != " --in pkg/file.go" {
		t.Errorf("inNote = %q", got)
	}
}

func TestIsTestish(t *testing.T) {
	testish := []ondemand.SymbolInfo{
		{Name: "TestFoo", File: "a.go"},
		{Name: "BenchmarkX", File: "a.go"},
		{Name: "ExampleY", File: "a.go"},
		{Name: "helper", File: "pkg/foo_test.go"},
		{Name: "helper", File: "pkg/foo.test.ts"},
		{Name: "test_thing", File: "x.py"},
		{Name: "helper", File: "src/tests/util.go"},
		{Name: "helper", File: "src/test/util.go"},
	}
	for _, s := range testish {
		if !isTestish(s) {
			t.Errorf("isTestish(%+v) = false, want true", s)
		}
	}
	notTestish := []ondemand.SymbolInfo{
		{Name: "BuildIndex", File: "internal/codeindex/codeindex.go"},
		{Name: "Latest", File: "contestant.go"}, // 'test' substring in a non-test path must not trip
	}
	for _, s := range notTestish {
		if isTestish(s) {
			t.Errorf("isTestish(%+v) = true, want false", s)
		}
	}
}
