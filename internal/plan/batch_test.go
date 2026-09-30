package plan

import (
	"errors"
	"os"
	"path/filepath"
	"testing"
)

func TestParseEdits(t *testing.T) {
	in := "<<<<<<< old\n" +
		"a := \"x\" + $y\n" + // no escaping needed on either side
		"=======\n" +
		"a := `z`\n" +
		">>>>>>> new\n" +
		"\n" +
		"<<<<<<< sub/b.yml\n" +
		"line1\n" +
		"line2\n" +
		"=======\n" +
		">>>>>>>\n"
	edits, err := ParseEdits(in)
	if err != nil {
		t.Fatal(err)
	}
	if len(edits) != 2 {
		t.Fatalf("got %d edits, want 2", len(edits))
	}
	if e := edits[0]; e.Old != `a := "x" + $y` || e.New != "a := `z`" || e.Scope != "" || e.DropLine {
		t.Errorf("edit 1 = %+v", e)
	}
	if e := edits[1]; e.Old != "line1\nline2" || e.New != "" || e.Scope != "sub/b.yml" || !e.DropLine {
		t.Errorf("edit 2 = %+v", e)
	}
	// One blank line in the new section is an empty replacement, not a drop.
	if e, _ := ParseEdits("<<<<<<<\nx\n=======\n\n>>>>>>>\n"); len(e) != 1 || e[0].DropLine {
		t.Errorf("blank new section = %+v, want DropLine=false", e)
	}
}

func TestParseEditsErrors(t *testing.T) {
	for name, in := range map[string]string{
		"empty":         "",
		"stray text":    "hello\n<<<<<<<\nx\n=======\ny\n>>>>>>>\n",
		"unclosed":      "<<<<<<<\nx\n=======\ny\n",
		"no separator":  "<<<<<<<\nx\n>>>>>>>\n",
		"empty old":     "<<<<<<<\n=======\ny\n>>>>>>>\n",
		"reopen inside": "<<<<<<<\nx\n<<<<<<<\nx\n=======\ny\n>>>>>>>\n",
	} {
		if _, err := ParseEdits(in); err == nil {
			t.Errorf("%s: expected an error", name)
		}
	}
}

func writeFiles(t *testing.T, files map[string]string) string {
	t.Helper()
	dir := t.TempDir()
	for p, c := range files {
		full := filepath.Join(dir, p)
		if err := os.MkdirAll(filepath.Dir(full), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(full, []byte(c), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	return dir
}

func TestReplaceBatchDependentAndAtomic(t *testing.T) {
	dir := writeFiles(t, map[string]string{
		"deploy.yml": "name: ci\nsteps:\n  - run: make\n  - run: old-step\n",
		"other.yml":  "name: other\n",
	})
	edits := []Edit{
		{Old: "run: make", New: "run: make build"},
		{Old: "make build", New: "make build test"}, // matches text edit 1 wrote
		{Old: "  - run: old-step\n", New: "", DropLine: true},
		{Old: "name: other", New: "name: renamed", Scope: "other.yml"},
	}
	pl, res, err := ReplaceBatch(dir, edits, "deploy.yml")
	if err != nil {
		t.Fatal(err)
	}
	if len(pl.Hunks) != 2 || res[1].Count != 1 {
		t.Fatalf("hunks=%d res=%+v", len(pl.Hunks), res)
	}
	if _, err := pl.Apply(""); err != nil {
		t.Fatal(err)
	}
	got, _ := os.ReadFile(filepath.Join(dir, "deploy.yml"))
	if want := "name: ci\nsteps:\n  - run: make build test\n"; string(got) != want {
		t.Errorf("deploy.yml =\n%q\nwant\n%q", got, want)
	}
	if got, _ := os.ReadFile(filepath.Join(dir, "other.yml")); string(got) != "name: renamed\n" {
		t.Errorf("other.yml = %q", got)
	}

	// A miss anywhere writes nothing, and names the edit.
	before, _ := os.ReadFile(filepath.Join(dir, "deploy.yml"))
	_, _, err = ReplaceBatch(dir, []Edit{{Old: "name: ci", New: "name: x"}, {Old: "absent", New: "y"}}, "deploy.yml")
	var be *BatchError
	if !errors.As(err, &be) || be.Index != 1 {
		t.Fatalf("err = %v, want BatchError for edit 2", err)
	}
	if after, _ := os.ReadFile(filepath.Join(dir, "deploy.yml")); string(after) != string(before) {
		t.Error("a failed batch modified the file")
	}
}

func TestReplaceAllDropLine(t *testing.T) {
	// Mid-line match: DropLine removes only the text; whole-line: the break too.
	out, n, _ := replaceAll([]byte("a x b\nx\nc\n"), []byte("x"), nil, true)
	if n != 2 || string(out) != "a  b\nc\n" {
		t.Errorf("replaceAll = %q (%d)", out, n)
	}
}

func TestUnescapeCandidates(t *testing.T) {
	// The source legitimately holds \" while $ was over-escaped: the mixed
	// variant (only \$ undone) must be among the candidates.
	cands := UnescapeCandidates(`say \"hi\" \$HOME`)
	want := `say \"hi\" $HOME`
	found := false
	for _, c := range cands {
		if c == want {
			found = true
		}
	}
	if !found {
		t.Errorf("candidates %q lack %q", cands, want)
	}
	if cands[0] != `say "hi" $HOME` {
		t.Errorf("first candidate = %q, want everything undone", cands[0])
	}
	if UnescapeCandidates("plain") != nil {
		t.Error("no backslashes → no candidates")
	}
}

// Edit blocks come from a heredoc (LF); they still match a CRLF file.
func TestReplaceBatch_CRLF(t *testing.T) {
	dir := t.TempDir()
	path := filepath.Join(dir, "a.go")
	if err := os.WriteFile(path, []byte("x\r\ny\r\nz\r\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	pl, res, err := ReplaceBatch(dir, []Edit{{Old: "x\ny", New: "X\nY"}}, "")
	if err != nil {
		t.Fatal(err)
	}
	if res[0].Count != 1 {
		t.Fatalf("count = %d, want 1", res[0].Count)
	}
	if _, err := pl.Apply(""); err != nil {
		t.Fatal(err)
	}
	if got, _ := os.ReadFile(path); string(got) != "X\r\nY\r\nz\r\n" {
		t.Errorf("got %q", got)
	}
}
