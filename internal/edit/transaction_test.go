package edit

import (
	"os"
	"path/filepath"
	"testing"
)

func TestTransaction_SingleEdit(t *testing.T) {
	path := tmpFile(t, "aaabbbccc")

	tx := NewTransaction()
	tx.Add(path, 3, 6, "XXX", "")

	if err := tx.Commit(); err != nil {
		t.Fatal(err)
	}

	got := readFile(t, path)
	if got != "aaaXXXccc" {
		t.Errorf("got %q, want %q", got, "aaaXXXccc")
	}
}

func TestTransaction_MultipleEditsReverseOrder(t *testing.T) {
	// Two edits on the same file: both should apply correctly
	// because the transaction sorts in reverse byte order.
	path := tmpFile(t, "aaa bbb ccc")

	tx := NewTransaction()
	tx.Add(path, 0, 3, "AAA", "")
	tx.Add(path, 8, 11, "CCC", "")

	if err := tx.Commit(); err != nil {
		t.Fatal(err)
	}

	got := readFile(t, path)
	if got != "AAA bbb CCC" {
		t.Errorf("got %q, want %q", got, "AAA bbb CCC")
	}
}

func TestTransaction_MultipleFiles(t *testing.T) {
	dir := t.TempDir()
	path1 := filepath.Join(dir, "a.txt")
	path2 := filepath.Join(dir, "b.txt")
	os.WriteFile(path1, []byte("hello"), 0644)
	os.WriteFile(path2, []byte("world"), 0644)

	tx := NewTransaction()
	tx.Add(path1, 0, 5, "HELLO", "")
	tx.Add(path2, 0, 5, "WORLD", "")

	if err := tx.Commit(); err != nil {
		t.Fatal(err)
	}

	got1 := readFile(t, path1)
	got2 := readFile(t, path2)
	if got1 != "HELLO" {
		t.Errorf("file1: got %q, want %q", got1, "HELLO")
	}
	if got2 != "WORLD" {
		t.Errorf("file2: got %q, want %q", got2, "WORLD")
	}
}

func TestTransaction_HashCheckOnFirstEdit(t *testing.T) {
	content := "abcdef"
	path := tmpFile(t, content)

	tx := NewTransaction()
	tx.Add(path, 0, 3, "XXX", "deadbeef") // wrong hash

	err := tx.Commit()
	if err == nil {
		t.Error("expected error for hash mismatch")
	}

	// File should be unchanged
	got := readFile(t, path)
	if got != content {
		t.Errorf("file modified despite hash error: %q", got)
	}
}

func TestTransaction_Preview(t *testing.T) {
	tx := NewTransaction()
	tx.Add("file.go", 0, 10, "new code", "abc123")
	tx.Add("file.go", 20, 30, "more code", "")

	edits := tx.Preview()
	if len(edits) != 2 {
		t.Fatalf("expected 2 edits, got %d", len(edits))
	}
}

// A mid-line deletion must keep the line break after it. Consuming it (the
// line-drop gap collapse, applied to every empty replacement) joined two lines:
// `x := 1 // TODO\n\ty := 2` became `x := 1\ty := 2`.
func TestTransaction_MidLineDeleteKeepsNewline(t *testing.T) {
	src := "x := 1 // TODO\n\ty := 2\n"
	path := tmpFile(t, src)
	start := uint32(len("x := 1"))
	tx := NewTransaction()
	tx.Add(path, start, start+uint32(len(" // TODO")), "", "")
	if err := tx.Commit(); err != nil {
		t.Fatal(err)
	}
	if got, want := readFile(t, path), "x := 1\n\ty := 2\n"; got != want {
		t.Errorf("got %q, want %q", got, want)
	}
}

// A literal whole-line deletion via Add removes exactly its bytes; only
// AddDelete (a drop) also collapses the blank lines after it.
func TestTransaction_AddDeleteClosesGap(t *testing.T) {
	src := "a\nb\n\n\nc\n"
	span := func() (uint32, uint32) { return 2, 4 } // "b\n"

	exact := tmpFile(t, src)
	tx := NewTransaction()
	s, e := span()
	tx.Add(exact, s, e, "", "")
	if err := tx.Commit(); err != nil {
		t.Fatal(err)
	}
	if got, want := readFile(t, exact), "a\n\n\nc\n"; got != want {
		t.Errorf("Add: got %q, want %q", got, want)
	}

	gap := tmpFile(t, src)
	tx = NewTransaction()
	tx.AddDelete(gap, s, e, "")
	if err := tx.Commit(); err != nil {
		t.Fatal(err)
	}
	if got, want := readFile(t, gap), "a\nc\n"; got != want {
		t.Errorf("AddDelete: got %q, want %q", got, want)
	}

	// AddDelete on a span that isn't whole lines deletes exactly, too.
	mid := tmpFile(t, "ab\ncd\n")
	tx = NewTransaction()
	tx.AddDelete(mid, 1, 2, "")
	if err := tx.Commit(); err != nil {
		t.Fatal(err)
	}
	if got, want := readFile(t, mid), "a\ncd\n"; got != want {
		t.Errorf("AddDelete mid-line: got %q, want %q", got, want)
	}
}

// An edit addressed through a symlink lands in the target and leaves the link
// a link (temp+rename onto the link path used to replace it with a copy).
func TestTransaction_SymlinkEditsTarget(t *testing.T) {
	target := tmpFile(t, "hello")
	link := filepath.Join(filepath.Dir(target), "link")
	if err := os.Symlink(filepath.Base(target), link); err != nil {
		t.Skip("symlinks unsupported:", err)
	}
	tx := NewTransaction()
	tx.Add(link, 0, 5, "HELLO", "")
	if err := tx.Commit(); err != nil {
		t.Fatal(err)
	}
	fi, err := os.Lstat(link)
	if err != nil || fi.Mode()&os.ModeSymlink == 0 {
		t.Fatalf("link is no longer a symlink (mode %v, err %v)", fi.Mode(), err)
	}
	if got := readFile(t, target); got != "HELLO" {
		t.Errorf("target = %q, want %q", got, "HELLO")
	}
}
