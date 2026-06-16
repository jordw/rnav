package dispatch

import (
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
