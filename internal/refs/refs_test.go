package refs

import "testing"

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

func TestStyleFor(t *testing.T) {
	if styleFor("a.py").line[0] != "#" {
		t.Error("python should use # line comments")
	}
	if styleFor("a.go").line[0] != "//" {
		t.Error("go should use // line comments")
	}
	if styleFor("a.unknown").line[0] != "//" {
		t.Error("unknown should default to C-like")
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
