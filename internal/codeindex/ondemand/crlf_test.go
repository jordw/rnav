package ondemand

import (
	"bytes"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// TestParseCRLFMatchesLF: every parser yields the same outline — names,
// kinds, receivers, line spans and (modulo '\r') bodies — for a file with
// CRLF line endings as for its LF twin. The samples in testdata/crlf cover
// each language's multi-line constructs (heredocs, raw and triple-quoted
// strings, macro continuations, blank lines inside Python blocks).
func TestParseCRLFMatchesLF(t *testing.T) {
	files, err := filepath.Glob(filepath.Join("testdata", "crlf", "*"))
	if err != nil || len(files) == 0 {
		t.Fatalf("no CRLF samples: %v", err)
	}
	key := func(s SymbolInfo) string {
		return fmt.Sprintf("%s %s %d-%d recv=%s", s.Type, s.Name, s.StartLine, s.EndLine, s.Receiver)
	}
	for _, p := range files {
		src, err := os.ReadFile(p)
		if err != nil {
			t.Fatal(err)
		}
		// The samples may be checked out either way; derive both forms.
		lf := bytes.ReplaceAll(src, []byte("\r\n"), []byte("\n"))
		crlf := bytes.ReplaceAll(lf, []byte("\n"), []byte("\r\n"))
		a, b := Parse(p, lf), Parse(p, crlf)
		if len(a) == 0 {
			t.Errorf("%s: no symbols from the LF sample", p)
			continue
		}
		if len(a) != len(b) {
			t.Errorf("%s: %d symbols with LF, %d with CRLF", p, len(a), len(b))
			continue
		}
		for i := range a {
			if key(a[i]) != key(b[i]) {
				t.Errorf("%s: symbol %d: LF %s, CRLF %s", p, i, key(a[i]), key(b[i]))
			} else if strings.ReplaceAll(b[i].Body, "\r", "") != a[i].Body {
				t.Errorf("%s: %s: CRLF body differs: %q vs %q", p, a[i].Name, b[i].Body, a[i].Body)
			}
		}
	}
}
