package dispatch

import (
	"context"
	"strings"
	"testing"

	"github.com/jordw/rnav/internal/codeindex/ondemand"
)

// focus shows a CRLF file's lines without their \r (the file keeps it): a
// stray \r in the display ends up in agents' --old text and in terminals.
func TestFocus_CRLFDisplay(t *testing.T) {
	t.Setenv("RNAV_HOME", t.TempDir())
	src := "package p\r\n\r\n// F doc.\r\nfunc F() int {\r\n\treturn 1\r\n}\r\n"
	root := codeRepo(t, map[string]string{"a.go": src})
	t.Chdir(root)
	od := ondemand.NewOnDemand(root)
	for _, target := range []string{"a.go", "a.go:F", "a.go:4", "a.go:1-6", "F"} {
		out, errOut := captureOutput(t, func() {
			if !focusTarget(context.Background(), od, root, target, 0) {
				t.Errorf("focus %s failed", target)
			}
		})
		if strings.Contains(out, "\r") {
			t.Errorf("focus %s shows \\r:\n%q", target, out)
		}
		if !strings.Contains(out, "return 1") {
			t.Errorf("focus %s: body missing:\n%s\n%s", target, out, errOut)
		}
	}
	out, _ := captureOutput(t, func() { printSymbol(&ondemand.SymbolInfo{File: "a.go", Name: "F", StartLine: 4, EndLine: 6}, root, 1) })
	if strings.Contains(out, "\r") {
		t.Errorf("focus --pad shows \\r:\n%q", out)
	}
	if got := readFile(t, root+"/a.go"); got != src {
		t.Errorf("display changed the file")
	}
}
