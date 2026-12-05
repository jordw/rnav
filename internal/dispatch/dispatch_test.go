package dispatch

import (
	"context"
	"os"
	"path/filepath"
	"reflect"
	"runtime"
	"strings"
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
		{"a.go", "", 0, 0, false},                            // plain file scope, not a range
		{"internal/plan", "", 0, 0, false},                   // directory scope
		{"a.go:Symbol", "", 0, 0, false},                     // symbol target, not a line range
		{"a.go:10-", "", 0, 0, false},                        // malformed
		{"a.go:10", "", 0, 0, false},                         // single line, not a range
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

func TestPadSpan(t *testing.T) {
	cases := []struct {
		lo, hi, n      int
		wantLo, wantHi int
	}{
		{10, 20, 0, 10, 20},
		{10, 20, 5, 5, 25},
		{3, 4, 10, 1, 14}, // clamped at line 1, never 0 or negative
	}
	for _, tc := range cases {
		lo, hi := padSpan(tc.lo, tc.hi, tc.n)
		if lo != tc.wantLo || hi != tc.wantHi {
			t.Errorf("padSpan(%d,%d,%d) = %d-%d, want %d-%d", tc.lo, tc.hi, tc.n, lo, hi, tc.wantLo, tc.wantHi)
		}
	}
}

func TestParseLineRange(t *testing.T) {
	lo, hi := parseLineRange("120-140")
	if lo != 120 || hi != 140 {
		t.Errorf("parseLineRange(\"120-140\") = %d-%d, want 120-140", lo, hi)
	}
}

func TestMergeWindows(t *testing.T) {
	cases := []struct {
		name string
		hits []int
		n    int
		want []window
	}{
		{"single hit", []int{50}, 5, []window{{45, 55}}},
		{"overlapping hits merge", []int{50, 52}, 5, []window{{45, 57}}},
		{"touching windows merge", []int{10, 21}, 5, []window{{5, 26}}},
		{"distant hits stay separate", []int{10, 100}, 5, []window{{5, 15}, {95, 105}}},
		{"clamped at line 1", []int{2}, 10, []window{{1, 12}}},
		{"a contained window doesn't shrink the region", []int{10, 11, 12}, 5, []window{{5, 17}}},
	}
	for _, tc := range cases {
		if got := mergeWindows(tc.hits, tc.n); !reflect.DeepEqual(got, tc.want) {
			t.Errorf("%s: mergeWindows(%v, %d) = %v, want %v", tc.name, tc.hits, tc.n, got, tc.want)
		}
	}
}

// symbolRange must not mis-split a hyphenated identifier: both halves have to
// resolve, or the caller falls through to its own not-found error.
func TestSymbolRange(t *testing.T) {
	dir := t.TempDir()
	src := "package p\n\nfunc alpha() {}\n\nfunc beta() {}\n\nfunc gamma() {}\n"
	if err := os.WriteFile(filepath.Join(dir, "x.go"), []byte(src), 0o644); err != nil {
		t.Fatal(err)
	}
	od := ondemand.NewOnDemand(dir)
	ctx := context.Background()

	s1, s2, ok := symbolRange(ctx, od, "x.go", "alpha-gamma")
	if !ok {
		t.Fatal("symbolRange(alpha-gamma) = !ok, want ok")
	}
	if s1.Name != "alpha" || s2.Name != "gamma" {
		t.Errorf("endpoints = %s-%s, want alpha-gamma", s1.Name, s2.Name)
	}

	// Reversed input normalizes to file order, so the span is never negative.
	s1, s2, ok = symbolRange(ctx, od, "x.go", "gamma-alpha")
	if !ok || s1.Name != "alpha" || s2.Name != "gamma" {
		t.Errorf("symbolRange(gamma-alpha) = %v,%v,%v; want alpha,gamma,true", s1, s2, ok)
	}

	for _, spec := range []string{"alpha-nosuch", "nosuch-gamma", "alpha", "nosuch-alsonot"} {
		if _, _, ok := symbolRange(ctx, od, "x.go", spec); ok {
			t.Errorf("symbolRange(%q) = ok, want !ok", spec)
		}
	}
}

// The enclosing symbol of a hit is what makes search output re-openable — and it
// must resolve for a free function, not just for a container member (the bug
// that silently disabled the drift hint in C and Go).
func TestHitSymbolNamesFreeFunction(t *testing.T) {
	dir := t.TempDir()
	src := "package p\n\nfunc alpha() {\n\tprintln(1)\n}\n"
	if err := os.WriteFile(filepath.Join(dir, "x.go"), []byte(src), 0o644); err != nil {
		t.Fatal(err)
	}
	od := ondemand.NewOnDemand(dir)
	ctx := context.Background()

	if got := hitSymbol(ctx, od, "x.go", 4); got != " [alpha]" {
		t.Errorf("hitSymbol(line 4) = %q, want %q", got, " [alpha]")
	}
	// Line 1 is the package clause — outside every symbol, so no annotation.
	if got := hitSymbol(ctx, od, "x.go", 1); got != "" {
		t.Errorf("hitSymbol(line 1) = %q, want \"\"", got)
	}
}

func TestSpanSymbols(t *testing.T) {
	dir := t.TempDir()
	src := "package p\n\nfunc alpha() {}\n\nfunc beta() {}\n\nfunc gamma() {}\n"
	if err := os.WriteFile(filepath.Join(dir, "x.go"), []byte(src), 0o644); err != nil {
		t.Fatal(err)
	}
	od := ondemand.NewOnDemand(dir)
	got := spanSymbols(context.Background(), od, "x.go", 3, 5)
	if want := []string{"alpha", "beta"}; !reflect.DeepEqual(got, want) {
		t.Errorf("spanSymbols(3-5) = %v, want %v", got, want)
	}
}

func TestExcerpt(t *testing.T) {
	cases := []struct{ in, want string }{
		{"plain", `"plain"`},
		{"first\nsecond", `"first …"`},
		{strings.Repeat("x", 70), `"` + strings.Repeat("x", 60) + `…"`},
	}
	for _, tc := range cases {
		if got := excerpt(tc.in); got != tc.want {
			t.Errorf("excerpt(%q) = %s, want %s", tc.in, got, tc.want)
		}
	}
}

// loadArg's non-exiting paths. A missing @file exits(2) by design — that's the
// quiet-zero fix — so it isn't unit-testable here; the CLI behaviour is what
// matters and it's covered by the @@ escape staying literal.
func TestLoadArg(t *testing.T) {
	dir := t.TempDir()
	path := filepath.Join(dir, "body.txt")
	if err := os.WriteFile(path, []byte("loaded\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	cases := []struct{ in, want string }{
		{"literal", "literal"},      // no @ prefix: passed through
		{"@" + path, "loaded\n"},    // @path: file contents, bytes intact
		{"@@notafile", "@notafile"}, // @@: escaped literal starting with @
		{"@@" + path, "@" + path},   // escape wins over the read
	}
	for _, tc := range cases {
		if got := loadArg("plan", "--old", tc.in); got != tc.want {
			t.Errorf("loadArg(%q) = %q, want %q", tc.in, got, tc.want)
		}
	}
}

// rebaseArg makes a typed path root-relative and slash-form, from a
// subdirectory, absolute, or (on Windows) with backslashes and a drive letter.
func TestRebaseArgFrom(t *testing.T) {
	root := t.TempDir()
	touch(t, root, "internal/plan/plan.go", "README.md")
	sub := filepath.Join(root, "internal")
	abs := filepath.Join(root, "internal", "plan", "plan.go")
	for _, c := range []struct {
		cwd, arg, want string
	}{
		{root, "internal/plan/plan.go:Sym", "internal/plan/plan.go:Sym"},
		{sub, "plan/plan.go:Sym", "internal/plan/plan.go:Sym"},
		{sub, "plan", "internal/plan"},
		{sub, "../README.md:3-9", "README.md:3-9"},
		{root, abs + ":Sym", "internal/plan/plan.go:Sym"},
		{root, abs, "internal/plan/plan.go"},
		{sub, "Symbol", "Symbol"},
		{root, "Class:method", "Class:method"},
	} {
		if got := rebaseArgFrom(root, c.cwd, c.arg); got != c.want {
			t.Errorf("rebaseArgFrom(cwd=%s, %q) = %q, want %q", c.cwd, c.arg, got, c.want)
		}
	}
	if runtime.GOOS == "windows" {
		for _, c := range []struct{ cwd, arg, want string }{
			{sub, `plan\plan.go:Sym`, "internal/plan/plan.go:Sym"},
			{root, `internal\plan`, "internal/plan"},
		} {
			if got := rebaseArgFrom(root, c.cwd, c.arg); got != c.want {
				t.Errorf("rebaseArgFrom(cwd=%s, %q) = %q, want %q", c.cwd, c.arg, got, c.want)
			}
		}
	}
}
