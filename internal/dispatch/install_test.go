package dispatch

import (
	"strings"
	"testing"
)

// A CLAUDE.md with CRLF line endings keeps them through install, re-install
// and uninstall.
func TestSpliceBlockEOL_CRLF(t *testing.T) {
	block := instrOpenPrefix + " test -->\nrules\n" + instrClose
	orig := "# Mine\r\n\r\nkeep this\r\n"
	added, action := spliceBlockEOL(orig, block, false)
	if action != "added" {
		t.Fatalf("action = %q", action)
	}
	if strings.Count(added, "\n") != strings.Count(added, "\r\n") {
		t.Errorf("install mixed line endings into a CRLF file: %q", added)
	}
	if _, action := spliceBlockEOL(added, block, false); action != "current" {
		t.Errorf("re-install of the same block = %q, want current", action)
	}
	removed, action := spliceBlockEOL(added, block, true)
	if action != "removed" || removed != orig {
		t.Errorf("uninstall = %q (%s), want %q", removed, action, orig)
	}
	// An LF file is untouched by the CRLF path.
	if got, _ := spliceBlockEOL("a\n", block, false); strings.Contains(got, "\r") {
		t.Errorf("LF file gained CR: %q", got)
	}
}
