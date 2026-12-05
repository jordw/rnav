package refs

import (
	"bytes"
	"fmt"
	"go/scanner"
	"go/token"
	"io/fs"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"testing"
)

// goRootSrc returns $GOROOT/src, or "" when it is not on disk.
func goRootSrc() string {
	root := runtime.GOROOT()
	if root == "" {
		if out, err := exec.Command("go", "env", "GOROOT").Output(); err == nil {
			root = strings.TrimSpace(string(out))
		}
	}
	if root == "" {
		return ""
	}
	src := filepath.Join(root, "src")
	if fi, err := os.Stat(src); err != nil || !fi.IsDir() {
		return ""
	}
	return src
}

// checkRanges reports ranges that are out of bounds, empty, unsorted or
// overlapping. classOf's early exit relies on sorted, disjoint ranges.
func checkRanges(n int, rs []rng) error {
	prev := 0
	for k, r := range rs {
		if r.start < 0 || r.end > n || r.start >= r.end {
			return fmt.Errorf("range %d [%d,%d) bad for len %d", k, r.start, r.end, n)
		}
		if r.start < prev {
			return fmt.Errorf("range %d [%d,%d) starts before the previous end %d", k, r.start, r.end, prev)
		}
		prev = r.end
	}
	return nil
}

// goDiff compares the classifier against go/scanner on one Go file. Every
// identifier byte must classify Code; every comment, string and char literal
// byte must not. It returns nil for files go/scanner itself rejects.
func goDiff(src []byte) []string {
	fset := token.NewFileSet()
	file := fset.AddFile("x.go", -1, len(src))
	var s scanner.Scanner
	bad := false
	s.Init(file, src, func(token.Position, string) { bad = true }, scanner.ScanComments)
	type tok struct {
		off, end int
		tok      token.Token
	}
	var toks []tok
	for {
		pos, t, lit := s.Scan()
		if t == token.EOF {
			break
		}
		off := file.Offset(pos)
		var end int
		switch t {
		case token.IDENT:
			end = off + len(lit)
		case token.CHAR:
			end = off + len(lit)
		case token.STRING:
			if src[off] == '`' { // lit has \r stripped: find the real end
				end = off + 1 + bytes.IndexByte(src[off+1:], '`') + 1
			} else {
				end = off + len(lit)
			}
		case token.COMMENT:
			if src[off+1] == '/' {
				end = lineEnd(src, off)
			} else {
				end = off + 2 + bytes.Index(src[off+2:], []byte("*/")) + 2
			}
		default:
			continue
		}
		toks = append(toks, tok{off, end, t})
	}
	if bad {
		return nil
	}
	ranges := classifiedRanges(src, langGo)
	var msgs []string
	if err := checkRanges(len(src), ranges); err != nil {
		return []string{err.Error()}
	}
	for _, r := range ranges {
		if r.open { // a file go/scanner accepts has no unterminated literal
			line := 1 + bytes.Count(src[:r.start], []byte("\n"))
			msgs = append(msgs, fmt.Sprintf("line %d: %s %q never closes", line, r.class, clip(src[r.start:r.end])))
		}
	}
	classes := byteClasses(len(src), ranges)
	for _, tk := range toks {
		want := tk.tok == token.IDENT
		for b := tk.off; b < tk.end; b++ {
			cl := classes[b]
			if (cl == Code) != want {
				line := 1 + bytes.Count(src[:tk.off], []byte("\n"))
				msgs = append(msgs, fmt.Sprintf("line %d: %s %q byte %d classified %s",
					line, tk.tok, clip(src[tk.off:tk.end]), b-tk.off, cl))
				break
			}
		}
		if len(msgs) > 20 {
			break
		}
	}
	return msgs
}

// byteClasses expands sorted, disjoint ranges into one class per byte.
func byteClasses(n int, ranges []rng) []Class {
	out := make([]Class, n)
	for _, r := range ranges {
		for b := r.start; b < r.end; b++ {
			out[b] = r.class
		}
	}
	return out
}

func clip(b []byte) string {
	if len(b) > 60 {
		return string(b[:60]) + "…"
	}
	return string(b)
}

// TestClassify_GoScannerDiff runs the Go classifier against go/scanner over
// the Go toolchain's own sources: every identifier token is Code, every
// comment/string/char byte is not, and no literal is left open. -short
// samples one file in 25.
func TestClassify_GoScannerDiff(t *testing.T) {
	root := goRootSrc()
	if root == "" {
		t.Skip("GOROOT/src not found")
	}
	files, checked := 0, 0
	err := filepath.WalkDir(root, func(path string, d fs.DirEntry, err error) error {
		if err != nil || d.IsDir() || !strings.HasSuffix(path, ".go") {
			return nil
		}
		files++
		if testing.Short() && files%25 != 0 {
			return nil
		}
		src, err := os.ReadFile(path)
		if err != nil {
			return nil
		}
		checked++
		if msgs := goDiff(src); len(msgs) > 0 {
			rel, _ := filepath.Rel(root, path)
			t.Errorf("%s:\n  %s", filepath.ToSlash(rel), strings.Join(msgs, "\n  "))
		}
		return nil
	})
	if err != nil {
		t.Fatal(err)
	}
	if checked == 0 {
		t.Skip("no Go files under " + root)
	}
	t.Logf("checked %d of %d files under %s", checked, files, root)
}
