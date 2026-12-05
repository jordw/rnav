package plan

import (
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"testing"

	"github.com/jordw/rnav/internal/edit"
)

func TestParseRename(t *testing.T) {
	o, n, err := ParseRename("Old->New")
	if err != nil || o != "Old" || n != "New" {
		t.Fatalf("ParseRename = %q,%q,%v", o, n, err)
	}
	if _, _, err := ParseRename("noarrow"); err == nil {
		t.Error("expected error on missing ->")
	}
	if _, _, err := ParseRename("Old->"); err == nil {
		t.Error("expected error on empty new name")
	}
}

// testRoot is an absolute repo root on this OS.
func testRoot() string {
	if runtime.GOOS == "windows" {
		return `C:\repo`
	}
	return "/repo"
}

func TestInScope(t *testing.T) {
	root := testRoot()
	f := filepath.Join(root, "internal", "plan", "plan.go")
	for _, c := range []struct {
		scope string
		want  bool
	}{
		{"", true},                      // repo-wide
		{"plan.go", true},               // basename
		{"plan/plan.go", true},          // path suffix
		{"internal/plan", true},         // directory
		{"internal/plan/plan.go", true}, // exact
		{"internal/refs", false},        // other dir
		{"refs.go", false},              // other basename
	} {
		if got := inScope(f, root, c.scope); got != c.want {
			t.Errorf("inScope(scope=%q) = %v, want %v", c.scope, got, c.want)
		}
	}
}

func TestFilterRound(t *testing.T) {
	root := "/r"
	h := func(f string) Hunk { return Hunk{File: f} }
	hunks := []Hunk{
		h("/r/internal/plan/a.go"),
		h("/r/internal/plan/b.go"), // modal dir: internal/plan (2)
		h("/r/internal/refs/c.go"), // internal/refs
		h("/r/cmd/main.go"),        // cmd
	}
	for _, c := range []struct {
		round string
		want  int
	}{
		{"tight", 2},  // internal/plan (the modal dir)
		{"wide", 3},   // internal/* (plan + refs)
		{"widest", 4}, // everything
		{"", 4},       // default = no narrowing
		{"bogus", 4},  // unrecognized = no narrowing (not empty!)
	} {
		if got := len(filterRound(hunks, root, c.round)); got != c.want {
			t.Errorf("filterRound(%q) = %d, want %d", c.round, got, c.want)
		}
	}
}

func TestAccepted(t *testing.T) {
	if !accepted("", 5) {
		t.Error("empty mask should accept all")
	}
	if !accepted("101", 0) || accepted("101", 1) || !accepted("101", 2) {
		t.Error("positional mask mismatch")
	}
	if accepted("1?0", 1) { // ? rejects at commit
		t.Error("? should reject")
	}
	if accepted("1", 5) { // beyond mask
		t.Error("out-of-range should reject")
	}
}

func newPlan(t *testing.T, file, content string, hunks ...Hunk) *Plan {
	t.Helper()
	if err := os.WriteFile(file, []byte(content), 0o644); err != nil {
		t.Fatal(err)
	}
	h, err := edit.FileHash(file)
	if err != nil {
		t.Fatal(err)
	}
	for i := range hunks {
		hunks[i].ID = i
		hunks[i].File = file
		hunks[i].FileHash = h
	}
	return &Plan{Intent: "rename foo->bar", Hunks: hunks}
}

func TestRename_ClassificationRanksNotFilters(t *testing.T) {
	dir := t.TempDir()
	src := "package p\n" +
		"func Query() {}\n" +
		"func dispatch(name string) {\n" +
		"\tif name == \"Query\" { // dynamic dispatch by name\n" +
		"\t\tQuery()\n" +
		"\t}\n" +
		"}\n"
	if err := os.WriteFile(filepath.Join(dir, "a.go"), []byte(src), 0o644); err != nil {
		t.Fatal(err)
	}

	pl, err := Rename(dir, "Query", "Lookup", "", "", false)
	if err != nil {
		t.Fatal(err)
	}
	// Every occurrence is a votable candidate — the string-literal "Query" is NOT
	// dropped, it's a tail hunk (classification ranks, never filters). 2 code + 1
	// string = 3 hunks, code-first.
	if len(pl.Hunks) != 3 {
		t.Fatalf("got %d hunks, want 3 (def + call + string)", len(pl.Hunks))
	}
	if pl.Hunks[0].Class != "code" || pl.Hunks[1].Class != "code" {
		t.Errorf("code hunks should rank first, got classes %q,%q", pl.Hunks[0].Class, pl.Hunks[1].Class)
	}
	last := pl.Hunks[2]
	if last.Class != "string" || last.Line != 4 {
		t.Errorf("string occurrence should be the tail hunk at line 4, got class=%q line=%d", last.Class, last.Line)
	}
	// A code-prefix mask ("11") auto-rejects the tail: the string literal is left
	// untouched without a filter having dropped it.
	if _, err := pl.Apply("11"); err != nil {
		t.Fatal(err)
	}
	got, _ := os.ReadFile(filepath.Join(dir, "a.go"))
	if !strings.Contains(string(got), `"Query"`) {
		t.Error("code-prefix vote should leave the string literal untouched")
	}
	if strings.Contains(string(got), "func Query()") {
		t.Error("code hunk accepted but def not renamed")
	}
}

// TestRename_RecallSurvivesMisclassification is the regression test for the
// classifier's silent recall loss: a Rust lifetime `'a` makes the generic
// comment/string pass read `'a … ` as a string, so a real code use of the type
// after it used to be classified String and DROPPED from the ballot. Now that
// classification only ranks, every textual occurrence survives as a votable
// candidate — the rename can no longer silently miss the site.
func TestRename_RecallSurvivesMisclassification(t *testing.T) {
	dir := t.TempDir()
	src := "fn borrow<'a>(x: &'a Thing) -> &'a Thing { x }\n" +
		"fn use_thing(t: Thing) -> Thing { t }\n"
	if err := os.WriteFile(filepath.Join(dir, "probe.rs"), []byte(src), 0o644); err != nil {
		t.Fatal(err)
	}
	pl, err := Rename(dir, "Thing", "Widget", "", "", false)
	if err != nil {
		t.Fatal(err)
	}
	// Four textual occurrences of Thing; none may be dropped, even the one the
	// lifetime misparse tags as a string.
	if len(pl.Hunks) != 4 {
		t.Fatalf("got %d hunks, want 4 — a Thing occurrence was silently dropped", len(pl.Hunks))
	}
	line1 := 0
	for _, h := range pl.Hunks {
		if h.Line == 1 {
			line1++
		}
	}
	if line1 != 2 {
		t.Errorf("line 1 has 2 occurrences of Thing (one after a lifetime); ballot shows %d", line1)
	}
}

func TestPlan_Fingerprint_BindsVoteToBallot(t *testing.T) {
	dir := t.TempDir()
	write := func(body string) {
		if err := os.WriteFile(filepath.Join(dir, "a.go"), []byte(body), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	write("package p\nfunc Greet() {}\nfunc main() { Greet() }\n")

	base, err := Rename(dir, "Greet", "Hello", "", "", false)
	if err != nil {
		t.Fatal(err)
	}
	fp := base.Fingerprint()
	if fp == "" {
		t.Fatal("non-empty plan produced an empty fingerprint")
	}

	// Re-deriving over an unchanged tree yields the same fingerprint — the guard
	// must not fire on a stable plan→commit round-trip.
	again, err := Rename(dir, "Greet", "Hello", "", "", false)
	if err != nil {
		t.Fatal(err)
	}
	if again.Fingerprint() != fp {
		t.Errorf("fingerprint changed across identical re-derivation: %s vs %s", fp, again.Fingerprint())
	}

	// A new occurrence added above shifts the hunk sequence (a bit-vector from the
	// old ballot would now misalign) — the fingerprint MUST change so commit refuses.
	write("package p\nfunc Greet2() { Greet() }\nfunc Greet() {}\nfunc main() { Greet() }\n")
	moved, err := Rename(dir, "Greet", "Hello", "", "", false)
	if err != nil {
		t.Fatal(err)
	}
	if moved.Fingerprint() == fp {
		t.Errorf("fingerprint unchanged after the ballot grew from %d to %d hunks", len(base.Hunks), len(moved.Hunks))
	}

	// An empty plan has nothing to guard.
	empty := &Plan{}
	if empty.Fingerprint() != "" {
		t.Errorf("empty plan fingerprint = %q, want \"\"", empty.Fingerprint())
	}
}

func TestRename_DefaultSweepsAllClasses(t *testing.T) {
	dir := t.TempDir()
	src := "package p\n" +
		"// Query is the entry point.\n" + // comment occurrence
		"func Query() {}\n" + // code occurrence (def)
		"func dispatch(name string) {\n" +
		"\tif name == \"Query\" { // string occurrence\n" +
		"\t\tQuery()\n" + // code occurrence (call)
		"\t}\n" +
		"}\n"
	if err := os.WriteFile(filepath.Join(dir, "a.go"), []byte(src), 0o644); err != nil {
		t.Fatal(err)
	}

	// Default (no flag): every occurrence is a votable candidate — 2 code + 1
	// comment + 1 string = 4 hunks, class-tagged, code-first. Classification ranks
	// but never filters, so nothing is silently excluded from the ballot.
	pl, err := Rename(dir, "Query", "Lookup", "", "", false)
	if err != nil {
		t.Fatal(err)
	}
	if len(pl.Hunks) != 4 {
		t.Fatalf("%d hunks, want 4 (2 code + 1 comment + 1 string)", len(pl.Hunks))
	}
	classes := map[string]int{}
	for _, h := range pl.Hunks {
		classes[h.Class]++
	}
	if classes["code"] != 2 || classes["comment"] != 1 || classes["string"] != 1 {
		t.Errorf("class mix = %v, want code:2 comment:1 string:1", classes)
	}
	// Code ranks first: ids 0,1 are code; the comment/string tail follows.
	if pl.Hunks[0].Class != "code" || pl.Hunks[1].Class != "code" {
		t.Errorf("code should rank first, got %q,%q", pl.Hunks[0].Class, pl.Hunks[1].Class)
	}

	// A class-discriminated mask rewrites only the chosen hunks: accept code +
	// string, reject the comment, and verify the comment is untouched.
	var mask []byte
	for _, h := range pl.Hunks {
		if h.Class == "comment" {
			mask = append(mask, '0')
		} else {
			mask = append(mask, '1')
		}
	}
	if _, err := pl.Apply(string(mask)); err != nil {
		t.Fatal(err)
	}
	got, _ := os.ReadFile(filepath.Join(dir, "a.go"))
	if !strings.Contains(string(got), "// Query is the entry point.") {
		t.Error("comment hunk was rejected but the comment changed")
	}
	if strings.Contains(string(got), "func Query()") {
		t.Error("code hunk accepted but def not renamed")
	}
}

func TestCaseVariants(t *testing.T) {
	// Neutral token so a project-wide substring sweep can't rewrite this fixture.
	v := caseVariants("foo", "bar")
	got := map[string]string{}
	for _, p := range v {
		got[p.old] = p.new
	}
	want := map[string]string{"foo": "bar", "Foo": "Bar", "FOO": "BAR"}
	if len(got) != 3 {
		t.Fatalf("variants = %v, want 3", got)
	}
	for o, n := range want {
		if got[o] != n {
			t.Errorf("variant %q -> %q, want %q", o, got[o], n)
		}
	}
}

func TestRename_Substring(t *testing.T) {
	dir := t.TempDir()
	// One file exercising all three case forms of the token "foo".
	src := "package p\n" +
		"var fooDir string\n" + // lower, inside identifier
		"func HomeFooDir() string { return fooDir }\n" + // Title (Foo) + lower
		"const FOO_HOME = \"FOO_HOME\"\n" + // UPPER in code + UPPER in a string
		"// the foo index lives under .foo/\n" // 'foo' (lower) + '.foo' in a comment
	if err := os.WriteFile(filepath.Join(dir, "a.go"), []byte(src), 0o644); err != nil {
		t.Fatal(err)
	}

	// Substring catches fooDir, HomeFooDir, FOO_HOME (code) plus the comment /
	// string occurrences (classification ranks, never filters). Vote the code
	// class only; the comment/string tail is rejected by the mask.
	pl, err := Rename(dir, "foo", "bar", "", "", true)
	if err != nil {
		t.Fatal(err)
	}
	var mask []byte
	for _, h := range pl.Hunks {
		if h.Class == "code" {
			mask = append(mask, '1')
		} else {
			mask = append(mask, '0')
		}
	}
	if _, err := pl.Apply(string(mask)); err != nil {
		t.Fatal(err)
	}
	got, _ := os.ReadFile(filepath.Join(dir, "a.go"))
	s := string(got)
	for _, want := range []string{"barDir", "HomeBarDir", "BAR_HOME"} {
		if !strings.Contains(s, want) {
			t.Errorf("substring rename missing %q in:\n%s", want, s)
		}
	}
	// The rejected comment and string occurrences are left alone.
	if !strings.Contains(s, "// the foo index lives under .foo/") {
		t.Errorf("code-voted substring touched the comment:\n%s", s)
	}
	if !strings.Contains(s, `"FOO_HOME"`) {
		t.Errorf("code-voted substring touched the string literal:\n%s", s)
	}
}

func TestRangeSpan(t *testing.T) {
	data := []byte("l1\nl2\nl3\nl4\n")
	for _, c := range []struct {
		lo, hi             int
		wantStart, wantEnd int
		wantOK             bool
	}{
		{1, 1, 0, 3, true},  // "l1\n"
		{2, 3, 3, 9, true},  // "l2\nl3\n"
		{1, 4, 0, 12, true}, // whole file
		{4, 4, 9, 12, true}, // last line, trailing nl
		{3, 2, 0, 0, false}, // caught by rangeEdit, but span still valid order; here hi<lo not reached
		{5, 5, 0, 0, false}, // beyond EOF
	} {
		if c.lo > c.hi {
			continue // rangeEdit guards this; rangeSpan isn't asked
		}
		gs, ge, ok := rangeSpan(data, c.lo, c.hi)
		if ok != c.wantOK {
			t.Errorf("rangeSpan(%d,%d) ok=%v, want %v", c.lo, c.hi, ok, c.wantOK)
			continue
		}
		if ok && (gs != c.wantStart || ge != c.wantEnd) {
			t.Errorf("rangeSpan(%d,%d) = [%d,%d), want [%d,%d)", c.lo, c.hi, gs, ge, c.wantStart, c.wantEnd)
		}
	}

	// No trailing newline on the last line → end clamps to EOF.
	d2 := []byte("a\nb\nc")
	if s, e, ok := rangeSpan(d2, 3, 3); !ok || s != 4 || e != 5 {
		t.Errorf("last line no-nl: [%d,%d) ok=%v, want [4,5) true", s, e, ok)
	}
}

func TestDrop(t *testing.T) {
	dir := t.TempDir()
	f := filepath.Join(dir, "a.txt")
	if err := os.WriteFile(f, []byte("l1\nl2\nl3\nl4\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	pl, err := Drop(dir, f, 2, 3)
	if err != nil {
		t.Fatal(err)
	}
	if len(pl.Hunks) != 1 || pl.Hunks[0].Repl != "" {
		t.Fatalf("drop plan: %+v", pl.Hunks)
	}
	if _, err := pl.Apply(""); err != nil {
		t.Fatal(err)
	}
	if got, _ := os.ReadFile(f); string(got) != "l1\nl4\n" {
		t.Errorf("after drop 2-3: %q, want \"l1\\nl4\\n\"", got)
	}

	// Out-of-bounds is an error, not a silent no-op.
	if _, err := Drop(dir, f, 50, 60); err == nil {
		t.Error("expected out-of-bounds error")
	}
	// Inverted range is rejected.
	if _, err := Drop(dir, f, 3, 1); err == nil {
		t.Error("expected inverted-range error")
	}
}

func TestReplaceRange_LineOriented(t *testing.T) {
	dir := t.TempDir()
	f := filepath.Join(dir, "a.txt")
	if err := os.WriteFile(f, []byte("keep1\nOLD_A\nOLD_B\nkeep4\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	// New text without a trailing newline still yields whole lines.
	pl, err := ReplaceRange(dir, f, 2, 3, "NEW")
	if err != nil {
		t.Fatal(err)
	}
	if _, err := pl.Apply(""); err != nil {
		t.Fatal(err)
	}
	if got, _ := os.ReadFile(f); string(got) != "keep1\nNEW\nkeep4\n" {
		t.Errorf("range replace: %q, want \"keep1\\nNEW\\nkeep4\\n\"", got)
	}
}

func TestApply_AcceptedSubset(t *testing.T) {
	dir := t.TempDir()
	f := filepath.Join(dir, "x.txt") // "foo and foo again": foo@0, foo@8

	// mask "11" → both
	p := newPlan(t, f, "foo and foo again",
		Hunk{Offset: 0, Len: 3, Repl: "bar"},
		Hunk{Offset: 8, Len: 3, Repl: "bar"})
	n, err := p.Apply("11")
	if err != nil || n != 2 {
		t.Fatalf("Apply(11) = %d,%v", n, err)
	}
	if got, _ := os.ReadFile(f); string(got) != "bar and bar again" {
		t.Errorf("both: %q", got)
	}

	// mask "10" → only the first occurrence
	p = newPlan(t, f, "foo and foo again",
		Hunk{Offset: 0, Len: 3, Repl: "bar"},
		Hunk{Offset: 8, Len: 3, Repl: "bar"})
	if _, err := p.Apply("10"); err != nil {
		t.Fatal(err)
	}
	if got, _ := os.ReadFile(f); string(got) != "bar and foo again" {
		t.Errorf("first only: %q", got)
	}
}

func TestLineHelpers(t *testing.T) {
	data := []byte("aaa\nbb foo\nc")
	if got := lineAt(data, 7); got != 2 { // offset 7 is the 'f' of foo on line 2
		t.Errorf("lineAt = %d, want 2", got)
	}
	if got := lineTextAt(data, 7); got != "bb foo" {
		t.Errorf("lineTextAt = %q, want %q", got, "bb foo")
	}
}

func TestReplace_MultiOccurrence(t *testing.T) {
	dir := t.TempDir()
	f := filepath.Join(dir, "a.go")
	if err := os.WriteFile(f, []byte("a := foo\nb := foo\nc := bar\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	pl, err := Replace(dir, "foo", "FOO", "")
	if err != nil {
		t.Fatal(err)
	}
	if len(pl.Hunks) != 2 {
		t.Fatalf("got %d hunks, want 2", len(pl.Hunks))
	}
	if pl.Hunks[0].Line != 1 || pl.Hunks[1].Line != 2 {
		t.Errorf("hunk lines = %d,%d want 1,2", pl.Hunks[0].Line, pl.Hunks[1].Line)
	}
	if _, err := pl.Apply(""); err != nil { // all-accept
		t.Fatal(err)
	}
	if got, _ := os.ReadFile(f); string(got) != "a := FOO\nb := FOO\nc := bar\n" {
		t.Errorf("result = %q", got)
	}
}

func TestApply_HashGuardRejectsStaleFile(t *testing.T) {
	dir := t.TempDir()
	f := filepath.Join(dir, "x.txt")
	p := newPlan(t, f, "foo here", Hunk{Offset: 0, Len: 3, Repl: "bar"})
	// Mutate the file after planning → its hash no longer matches.
	os.WriteFile(f, []byte("CHANGED underneath"), 0o644)
	if _, err := p.Apply("1"); err == nil {
		t.Error("expected hash-guard rejection on a file changed since plan time")
	}
}

// Scopes are normalized before matching: "." is the whole repo, "./x/" is x,
// and an absolute path inside the root is made repo-relative.
func TestInScope_Normalizes(t *testing.T) {
	root := testRoot()
	f := filepath.Join(root, "internal", "plan", "plan.go")
	for _, c := range []struct {
		scope string
		want  bool
	}{
		{".", true},
		{"./", true},
		{"./internal/plan/", true},
		{filepath.Join(root, "internal", "plan"), true},
		{filepath.Join(root, "internal", "refs"), false},
		{"./internal/refs", false},
		// A Windows user types backslashes; elsewhere a backslash is a
		// file-name byte, so the scope names nothing.
		{`internal\plan`, runtime.GOOS == "windows"},
		{`.\internal\plan\plan.go`, runtime.GOOS == "windows"},
	} {
		if got := inScope(f, root, c.scope); got != c.want {
			t.Errorf("inScope(scope=%q) = %v, want %v", c.scope, got, c.want)
		}
	}
}

// A symlinked file as --in scopes to its target: the walk lists the target
// only, so the link's own path would match nothing.
func TestInScope_SymlinkScopeResolvesToTarget(t *testing.T) {
	root := t.TempDir()
	if r, err := filepath.EvalSymlinks(root); err == nil {
		root = r
	}
	target := filepath.Join(root, "a.go")
	if err := os.WriteFile(target, []byte("package a\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink("a.go", filepath.Join(root, "link.go")); err != nil {
		t.Skip("symlinks unsupported:", err)
	}
	if !inScope(target, root, "link.go") {
		t.Error("--in link.go should scope to the link's target a.go")
	}
}

// Two occurrences on one line render distinguishably on the ballot.
func TestRename_MarksOccurrenceOnLine(t *testing.T) {
	dir := t.TempDir()
	path := filepath.Join(dir, "a.go")
	src := "package a\n\nfunc bar() int { return Foo() + Foo() }\n"
	if err := os.WriteFile(path, []byte(src), 0o644); err != nil {
		t.Fatal(err)
	}
	pl, err := Rename(dir, "Foo", "Baz", "", "", false)
	if err != nil {
		t.Fatal(err)
	}
	if len(pl.Hunks) != 2 {
		t.Fatalf("got %d hunks, want 2", len(pl.Hunks))
	}
	want := []string{
		"func bar() int { return «Foo»() + Foo() }",
		"func bar() int { return Foo() + «Foo»() }",
	}
	for i, h := range pl.Hunks {
		if h.Text != want[i] {
			t.Errorf("hunk %d text = %q, want %q", i, h.Text, want[i])
		}
	}
}

func TestAdaptEOL(t *testing.T) {
	crlf := []byte("a\r\nb\r\n")
	o, n := AdaptEOL(crlf, []byte("a\nb"), []byte("x\ny"))
	if string(o) != "a\r\nb" || string(n) != "x\r\ny" {
		t.Errorf("CRLF file: got %q/%q", o, n)
	}
	// LF file, single-line old, or an old that already matches: unchanged.
	for _, c := range []struct{ data, old string }{
		{"a\nb\n", "a\nb"},
		{"a\r\nb\r\n", "a"},
		{"a\nb\r\n", "a\nb"},
	} {
		if o, _ := AdaptEOL([]byte(c.data), []byte(c.old), nil); string(o) != c.old {
			t.Errorf("AdaptEOL(%q, %q) rewrote old to %q", c.data, c.old, o)
		}
	}
}

// A multi-line --old written with LF matches a CRLF file, and the replacement
// keeps the file's CRLF line endings.
func TestReplace_CRLF(t *testing.T) {
	dir := t.TempDir()
	path := filepath.Join(dir, "a.go")
	if err := os.WriteFile(path, []byte("func c() {\r\n\treturn 1\r\n}\r\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	pl, err := Replace(dir, "\treturn 1\n}", "\treturn 3\n}", "")
	if err != nil {
		t.Fatal(err)
	}
	if len(pl.Hunks) != 1 {
		t.Fatalf("got %d hunks, want 1", len(pl.Hunks))
	}
	if _, err := pl.Apply(""); err != nil {
		t.Fatal(err)
	}
	got, _ := os.ReadFile(path)
	if want := "func c() {\r\n\treturn 3\r\n}\r\n"; string(got) != want {
		t.Errorf("got %q, want %q", got, want)
	}
}
