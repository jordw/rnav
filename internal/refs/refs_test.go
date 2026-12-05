package refs

import (
	"os"
	"path/filepath"
	"testing"
)

func TestScanFile_Classifies(t *testing.T) {
	src := []byte(`package p

// compute is the thing — compute mentioned in a comment.
func compute() int { return 1 }

func caller() int {
	x := compute()        // a real call, plus compute in this trailing comment
	s := "compute ran"    // compute inside a string literal
	return x + compute()  // another real call
}
`)
	occ := scanFile("f.go", src, "compute")

	var code, comment, str int
	for _, o := range occ {
		switch o.Class {
		case Code:
			code++
		case Comment:
			comment++
		case String:
			str++
		}
	}
	// code: def (line 4) + 2 calls (lines 7, 9) = 3
	if code != 3 {
		t.Errorf("code occurrences = %d, want 3", code)
	}
	// comments: line 3 ×2, line 7 trailing ×1, line 8 trailing ×1 = 4.
	// Note line 8 has BOTH a string occurrence and a comment occurrence — the
	// classifier must split them.
	if comment != 4 {
		t.Errorf("comment occurrences = %d, want 4", comment)
	}
	// string: line 8 "compute ran" = 1
	if str != 1 {
		t.Errorf("string occurrences = %d, want 1", str)
	}
}

func TestNameOccurrences_WordBounded(t *testing.T) {
	// "compute" must not match inside "computer" or "recompute".
	src := []byte("compute computer recompute compute_x compute")
	got := nameOccurrences(src, "compute")
	if len(got) != 2 {
		t.Fatalf("got %d word-bounded matches, want 2 (offsets %v)", len(got), got)
	}
}

func TestLangFor(t *testing.T) {
	for path, want := range map[string]*lang{
		"a.py": langPython, "a.go": langGo, "a.unknown": langGeneric, "x/Rakefile": langRuby,
		"a.mjs": langJS, "a.cts": langJS, "a.kts": langKotlin, "a.HPP": langCpp, "a.rake": langRuby,
	} {
		if got := langFor(path); got != want {
			t.Errorf("langFor(%s) = %s, want %s", path, got.name, want.name)
		}
	}
}

func TestLineTable(t *testing.T) {
	src := []byte("aaa\nbb\nc")
	lt := lineIndex(src)
	if l, c := lt.locate(0); l != 1 || c != 1 {
		t.Errorf("offset 0 → %d:%d, want 1:1", l, c)
	}
	if l, c := lt.locate(4); l != 2 || c != 1 {
		t.Errorf("offset 4 → %d:%d, want 2:1", l, c)
	}
	if l, _ := lt.locate(7); l != 3 {
		t.Errorf("offset 7 → line %d, want 3", l)
	}
}

// Build output that git ignores (a nested .gitignore) or that is binary is
// never a rename candidate: renaming bytes inside a .dll corrupts it.
func TestFind_SkipsIgnoredAndBinary(t *testing.T) {
	root := t.TempDir()
	write := func(rel, body string) {
		t.Helper()
		p := filepath.Join(root, rel)
		if err := os.MkdirAll(filepath.Dir(p), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(p, []byte(body), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	write(".gitignore", "*.tmp\n")
	write("fixtures/.gitignore", "**/bin/\n")
	write("fixtures/demo/Vec.cs", "int Magnitude() => 1;\n")
	write("fixtures/demo/bin/Demo.dll", "MZ\x00\x00 Magnitude \x00")
	write("assets/blob.dat", "\x00\x01 Magnitude \x02")

	occ, err := Find(root, "Magnitude")
	if err != nil {
		t.Fatal(err)
	}
	if len(occ) != 1 || filepath.Base(occ[0].File) != "Vec.cs" {
		t.Fatalf("got %d occurrences %+v, want only Vec.cs", len(occ), occ)
	}
}
