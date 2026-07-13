package plan

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestDropMatch_VotedSweep(t *testing.T) {
	dir := t.TempDir()
	src := "package p\n" +
		"func a() {\n" +
		"\tdebugPrint(\"a\")\n" +
		"\twork()\n" +
		"\tdebugPrint(\"b\")\n" +
		"}\n" +
		"// debugPrint is chatty\n"
	if err := os.WriteFile(filepath.Join(dir, "a.go"), []byte(src), 0o644); err != nil {
		t.Fatal(err)
	}
	pl, err := DropMatch(dir, "debugPrint", "")
	if err != nil {
		t.Fatal(err)
	}
	// 2 code call sites + 1 comment mention, code first (ranks, never filters).
	if len(pl.Hunks) != 3 {
		t.Fatalf("got %d hunks, want 3", len(pl.Hunks))
	}
	if pl.Hunks[0].Class != "code" || pl.Hunks[1].Class != "code" || pl.Hunks[2].Class != "comment" {
		t.Fatalf("class order = %q,%q,%q, want code,code,comment",
			pl.Hunks[0].Class, pl.Hunks[1].Class, pl.Hunks[2].Class)
	}
	// Accept only the second call site; the first and the comment stay.
	if _, err := pl.Apply("01"); err != nil {
		t.Fatal(err)
	}
	got, _ := os.ReadFile(filepath.Join(dir, "a.go"))
	if strings.Contains(string(got), `debugPrint("b")`) {
		t.Error("accepted hunk not deleted")
	}
	if !strings.Contains(string(got), `debugPrint("a")`) || !strings.Contains(string(got), "// debugPrint is chatty") {
		t.Errorf("rejected hunks were deleted:\n%s", got)
	}
	if !strings.Contains(string(got), "work()") {
		t.Error("unrelated line deleted")
	}
}

func TestDropMatch_ExtendsToStatement(t *testing.T) {
	dir := t.TempDir()
	src := "package p\n" +
		"func a() {\n" +
		"\tdebugPrint(\n" +
		"\t\t\"multi\",\n" +
		"\t\tline,\n" +
		"\t)\n" +
		"\twork()\n" +
		"}\n"
	if err := os.WriteFile(filepath.Join(dir, "a.go"), []byte(src), 0o644); err != nil {
		t.Fatal(err)
	}
	pl, err := DropMatch(dir, "debugPrint", "")
	if err != nil {
		t.Fatal(err)
	}
	if len(pl.Hunks) != 1 {
		t.Fatalf("got %d hunks, want 1", len(pl.Hunks))
	}
	// The hunk covers the whole call (lines 3-6) and the ballot says so.
	if !strings.Contains(pl.Hunks[0].Text, "(+3 lines)") {
		t.Errorf("ballot text should flag the multi-line span, got %q", pl.Hunks[0].Text)
	}
	if _, err := pl.Apply("1"); err != nil {
		t.Fatal(err)
	}
	got, _ := os.ReadFile(filepath.Join(dir, "a.go"))
	want := "package p\nfunc a() {\n\twork()\n}\n"
	if string(got) != want {
		t.Errorf("after drop:\n%q\nwant:\n%q", got, want)
	}
}

func TestDropMatch_BracketsInStringsDontExtend(t *testing.T) {
	dir := t.TempDir()
	src := "package p\n" +
		"var x = probe(\"(\")\n" +
		"var keep = 1\n"
	if err := os.WriteFile(filepath.Join(dir, "a.go"), []byte(src), 0o644); err != nil {
		t.Fatal(err)
	}
	pl, err := DropMatch(dir, "probe", "")
	if err != nil {
		t.Fatal(err)
	}
	if len(pl.Hunks) != 1 || pl.Hunks[0].Line != 2 {
		t.Fatalf("hunks: %+v", pl.Hunks)
	}
	if _, err := pl.Apply("1"); err != nil {
		t.Fatal(err)
	}
	got, _ := os.ReadFile(filepath.Join(dir, "a.go"))
	if !strings.Contains(string(got), "var keep = 1") {
		t.Errorf("the '(' inside a string extended the hunk over the next line:\n%s", got)
	}
}

func TestDropMatch_MergesOverlappingRegions(t *testing.T) {
	dir := t.TempDir()
	// Two matches inside one statement: one hunk, one vote bit.
	src := "package p\n" +
		"var x = probe(\n" +
		"\tprobe(1),\n" +
		")\n"
	if err := os.WriteFile(filepath.Join(dir, "a.go"), []byte(src), 0o644); err != nil {
		t.Fatal(err)
	}
	pl, err := DropMatch(dir, "probe", "")
	if err != nil {
		t.Fatal(err)
	}
	if len(pl.Hunks) != 1 {
		t.Fatalf("overlapping regions should merge to 1 hunk, got %d", len(pl.Hunks))
	}
	if _, err := pl.Apply("1"); err != nil {
		t.Fatal(err)
	}
	got, _ := os.ReadFile(filepath.Join(dir, "a.go"))
	if string(got) != "package p\n" {
		t.Errorf("after drop: %q, want \"package p\\n\"", got)
	}
}

func TestDropMatch_FingerprintChangesWhenBallotMoves(t *testing.T) {
	dir := t.TempDir()
	f := filepath.Join(dir, "a.go")
	if err := os.WriteFile(f, []byte("package p\nvar a = probe(1)\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	base, err := DropMatch(dir, "probe", "")
	if err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(f, []byte("package p\nvar z = probe(0)\nvar a = probe(1)\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	moved, err := DropMatch(dir, "probe", "")
	if err != nil {
		t.Fatal(err)
	}
	if base.Fingerprint() == moved.Fingerprint() {
		t.Error("fingerprint unchanged after the ballot grew — a stale drop vote would misalign")
	}
}

func TestExtendStatement(t *testing.T) {
	data := []byte("balanced()\nopen(\n\t1,\n)\nclose_only)\n")
	if hi := extendStatement(data, 1); hi != 1 {
		t.Errorf("balanced line extended to %d", hi)
	}
	if hi := extendStatement(data, 2); hi != 4 {
		t.Errorf("multi-line call: got %d, want 4", hi)
	}
	// A closer-heavy line never extends.
	if hi := extendStatement(data, 5); hi != 5 {
		t.Errorf("closer-only line: got %d, want 5", hi)
	}
	// Unbalanced-to-EOF falls back to the single line.
	if hi := extendStatement([]byte("never(\nclosed\n"), 1); hi != 1 {
		t.Errorf("unclosed bracket should fall back to lo, got %d", hi)
	}
}
