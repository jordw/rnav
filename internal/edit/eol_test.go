package edit

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestLineEnding(t *testing.T) {
	for _, c := range []struct{ data, want string }{
		{"", ""},
		{"one line", ""},
		{"a\nb\n", "\n"},
		{"a\r\nb\r\n", "\r\n"},
		{"a\r\nb\r\nc\n", "\r\n"}, // mostly CRLF
		{"a\r\nb\nc\n", "\n"},     // mostly LF
	} {
		if got := LineEnding([]byte(c.data)); got != c.want {
			t.Errorf("LineEnding(%q) = %q, want %q", c.data, got, c.want)
		}
	}
}

func TestWithLineEnding(t *testing.T) {
	for _, c := range []struct{ text, eol, want string }{
		{"a\nb\n", "\r\n", "a\r\nb\r\n"},
		{"a\r\nb\n", "\r\n", "a\r\nb\r\n"}, // no doubled \r
		{"a\r\nb\r\n", "\n", "a\nb\n"},
		{"a\nb", "", "a\nb"},
		{"x\ry", "\r\n", "x\ry"}, // a lone CR is not a line break
	} {
		if got := WithLineEnding(c.text, c.eol); got != c.want {
			t.Errorf("WithLineEnding(%q, %q) = %q, want %q", c.text, c.eol, got, c.want)
		}
	}
}

// TestTransaction_CRLFFileKeepsCRLF: text inserted into a CRLF file with LF
// breaks (a heredoc) is written with CRLF, and the rest of the file is
// untouched; an LF file receiving CRLF text (a Windows pipe) gets LF.
func TestTransaction_CRLFFileKeepsCRLF(t *testing.T) {
	dir := t.TempDir()
	crlf := filepath.Join(dir, "a.go")
	orig := "package a\r\n\r\nfunc F() {\r\n}\r\n"
	if err := os.WriteFile(crlf, []byte(orig), 0o644); err != nil {
		t.Fatal(err)
	}
	lf := filepath.Join(dir, "b.go")
	if err := os.WriteFile(lf, []byte("package b\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	tx := NewTransaction()
	end := uint32(len(orig))
	tx.Add(crlf, end, end, "\nfunc G() {\n\treturn\n}\n", "")
	tx.Add(lf, 10, 10, "\r\nfunc H() {}\r\n", "")
	if err := tx.Commit(); err != nil {
		t.Fatal(err)
	}
	got, _ := os.ReadFile(crlf)
	if want := orig + "\r\nfunc G() {\r\n\treturn\r\n}\r\n"; string(got) != want {
		t.Errorf("CRLF file = %q, want %q", got, want)
	}
	got, _ = os.ReadFile(lf)
	if want := "package b\n\nfunc H() {}\n"; string(got) != want {
		t.Errorf("LF file = %q, want %q", got, want)
	}
}

// TestTransaction_AddDeleteClosesCRLFGap: deleting whole CRLF lines also
// consumes the blank CRLF lines after them, as with LF.
func TestTransaction_AddDeleteClosesCRLFGap(t *testing.T) {
	for _, eol := range []string{"\n", "\r\n"} {
		src := strings.ReplaceAll("a\nb\n\n\nc\n", "\n", eol)
		p := filepath.Join(t.TempDir(), "f.txt")
		if err := os.WriteFile(p, []byte(src), 0o644); err != nil {
			t.Fatal(err)
		}
		start := uint32(len("a" + eol))
		end := start + uint32(len("b"+eol))
		tx := NewTransaction()
		tx.AddDelete(p, start, end, "")
		if err := tx.Commit(); err != nil {
			t.Fatal(err)
		}
		got, _ := os.ReadFile(p)
		if want := strings.ReplaceAll("a\nc\n", "\n", eol); string(got) != want {
			t.Errorf("eol %q: got %q, want %q", eol, got, want)
		}
	}
}
