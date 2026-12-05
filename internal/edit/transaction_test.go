package edit

import (
	"errors"
	"os"
	"path/filepath"
	"strings"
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
// A line deletion's gap-closing stops at the next edit: a blank line
// inserted right after the deleted line is that edit's text, not a gap.
func TestTransaction_CloseGapKeepsNextEdit(t *testing.T) {
	for _, tc := range []struct{ src, ins, want string }{
		{"a\n\nb\n", "\n", "\n\nb\n"},
		{"a\r\n\r\nb\r\n", "\r\n", "\r\n\r\nb\r\n"},
		{"a\n\nb\n", "new\n", "new\n\nb\n"},
	} {
		path := tmpFile(t, tc.src)
		tx := NewTransaction()
		tx.AddDelete(path, 0, uint32(strings.Index(tc.src, "\n")+1), "")
		tx.Add(path, uint32(strings.Index(tc.src, "\n")+1), uint32(strings.Index(tc.src, "\n")+1), tc.ins, "")
		if err := tx.Commit(); err != nil {
			t.Fatal(err)
		}
		if got := readFile(t, path); got != tc.want {
			t.Errorf("%q: got %q, want %q", tc.src, got, tc.want)
		}
	}
}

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

// Overlapping spans in one file are refused before anything is written —
// including to the other files in the transaction.
func TestTransaction_RejectsOverlap(t *testing.T) {
	for _, tc := range []struct {
		name   string
		a, b   [2]uint32
		reject bool
	}{
		{"crossing", [2]uint32{0, 4}, [2]uint32{2, 6}, true},
		{"nested", [2]uint32{0, 8}, [2]uint32{2, 3}, true},
		{"same span", [2]uint32{2, 4}, [2]uint32{2, 4}, true},
		{"insert inside a span", [2]uint32{0, 4}, [2]uint32{2, 2}, true},
		{"insert at a span's start", [2]uint32{2, 4}, [2]uint32{2, 2}, true},
		{"adjacent", [2]uint32{0, 2}, [2]uint32{2, 4}, false},
		{"insert at a span's end", [2]uint32{0, 2}, [2]uint32{2, 2}, false},
		{"two inserts at one offset", [2]uint32{3, 3}, [2]uint32{3, 3}, false},
	} {
		t.Run(tc.name, func(t *testing.T) {
			dir := t.TempDir()
			other := filepath.Join(dir, "other.txt")
			f := filepath.Join(dir, "f.txt")
			os.WriteFile(other, []byte("untouched"), 0o644)
			os.WriteFile(f, []byte("abcdefghij"), 0o644)
			tx := NewTransaction()
			tx.Add(other, 0, 9, "changed", "")
			tx.Add(f, tc.a[0], tc.a[1], "X", "")
			tx.Add(f, tc.b[0], tc.b[1], "Y", "")
			err := tx.Commit()
			if tc.reject {
				if err == nil || !strings.Contains(err.Error(), "overlapping edits") {
					t.Fatalf("err = %v, want an overlap error", err)
				}
				for path, want := range map[string]string{other: "untouched", f: "abcdefghij"} {
					if got, _ := os.ReadFile(path); string(got) != want {
						t.Errorf("%s = %q after a refused commit, want %q", filepath.Base(path), got, want)
					}
				}
			} else if err != nil {
				t.Fatalf("err = %v, want success", err)
			}
		})
	}
}

// Rollback restores every file it can, even after one restore fails, and
// keeps the backup it couldn't restore from.
func TestRestoreBackups_TriesEveryFile(t *testing.T) {
	dir := t.TempDir()
	good := filepath.Join(dir, "good.txt")
	os.WriteFile(good, []byte("new"), 0o644)
	goodBak := filepath.Join(dir, ".rnav-backup-good")
	os.WriteFile(goodBak, []byte("orig"), 0o644)
	badBak := filepath.Join(dir, ".rnav-backup-bad")
	os.WriteFile(badBak, []byte("orig-bad"), 0o644)
	bad := filepath.Join(dir, "missing-dir", "bad.txt") // can't be written back
	cause := os.ErrInvalid

	err := restoreBackups(cause, []written{
		{file: bad, backup: badBak, mode: 0o644},
		{file: good, backup: goodBak, mode: 0o644},
		{file: filepath.Join(dir, "gone.txt"), backup: filepath.Join(dir, "no-backup"), mode: 0o644},
	})
	if !errors.Is(err, cause) {
		t.Errorf("err = %v, want it to wrap the cause", err)
	}
	for _, want := range []string{"restore " + bad, "kept in " + badBak, "read backup for " + filepath.Join(dir, "gone.txt")} {
		if err == nil || !strings.Contains(err.Error(), want) {
			t.Errorf("err missing %q: %v", want, err)
		}
	}
	if got, _ := os.ReadFile(good); string(got) != "orig" {
		t.Errorf("good file = %q, want it restored after the earlier failure", got)
	}
	if _, err := os.Stat(goodBak); !os.IsNotExist(err) {
		t.Error("restored file's backup not removed")
	}
	if _, err := os.Stat(badBak); err != nil {
		t.Error("failed restore's backup was removed")
	}
	if err := restoreBackups(cause, nil); err != cause {
		t.Errorf("no completed files: err = %v, want the bare cause", err)
	}
}
