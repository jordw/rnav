package dispatch

import (
	"context"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/jordw/rnav/internal/codeindex/ondemand"
)

func TestCutAddr(t *testing.T) {
	for _, c := range []struct {
		in, file, rest string
		found          bool
	}{
		{"a.go:Sym", "a.go", "Sym", true},
		{"a.go:12", "a.go", "12", true},
		{"a.go", "a.go", "", false},
		{"Class:method", "Class", "method", true},
		{`C:\other\x.go:Sym`, `C:\other\x.go`, "Sym", true},
		{`D:\other\x.go:3-9`, `D:\other\x.go`, "3-9", true},
		{"C:/other/x.go:Sym", "C:/other/x.go", "Sym", true},
		{`C:\other\x.go`, `C:\other\x.go`, "", false},
		{"C:Sym", "C", "Sym", true}, // no separator after the colon: not a drive
		{"dir/a.go:Outer:inner", "dir/a.go", "Outer:inner", true},
	} {
		f, r, ok := cutAddr(c.in)
		if f != c.file || r != c.rest || ok != c.found {
			t.Errorf("cutAddr(%q) = %q, %q, %v; want %q, %q, %v", c.in, f, r, ok, c.file, c.rest, c.found)
		}
	}
}

// An absolute path outside the repo — C:\other\x.go on Windows — addresses a
// symbol like any other path, for focus and for edits.
func TestAbsoluteAddrOutsideRepo(t *testing.T) {
	t.Setenv("RNAV_HOME", t.TempDir())
	root := codeRepo(t, map[string]string{"in.go": "package p\n"})
	other := filepath.Join(t.TempDir(), "x.go")
	if err := os.WriteFile(other, []byte("package q\n\nfunc Far() int { return 1 }\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	t.Chdir(root)
	od := ondemand.NewOnDemand(root)
	out, errOut := captureOutput(t, func() {
		if !focusTarget(context.Background(), od, root, other+":Far", 0) {
			t.Errorf("focus %s:Far failed", other)
		}
	})
	if !strings.Contains(out, "func Far() int") {
		t.Errorf("focus %s:Far:\n%s\n%s", other, out, errOut)
	}
	a, err := resolveEditAddr(root, other+":Far")
	if err != nil || a.sym == nil || a.sym.Name != "Far" {
		t.Errorf("resolveEditAddr(%s:Far) = %+v, %v", other, a, err)
	}
	if a, err := resolveEditAddr(root, other+":3"); err != nil || a.line != 3 {
		t.Errorf("resolveEditAddr(%s:3) = %+v, %v", other, a, err)
	}
}
