package plan

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// FuzzApplyMask: a ballot of single-byte hunks over one file, voted with an
// arbitrary 0/1/? mask. Apply changes exactly the hunks voted '1' — a '?',
// a '0' and anything past the end of the mask stay — and reports that count.
//
//	go test ./internal/plan -run=x -fuzz=FuzzApplyMask
func FuzzApplyMask(f *testing.F) {
	f.Add(uint8(5), "10?1")
	f.Add(uint8(3), "")
	f.Add(uint8(4), "????")
	f.Add(uint8(2), "11111")
	f.Add(uint8(0), "1")
	f.Fuzz(func(t *testing.T, n uint8, mask string) {
		if strings.Trim(mask, "01?") != "" {
			return // checkMask refuses anything else before Apply
		}
		count := int(n % 32)
		content := strings.Repeat("a.", count)
		path := filepath.Join(t.TempDir(), "f.txt")
		var hunks []Hunk
		for i := 0; i < count; i++ {
			hunks = append(hunks, Hunk{File: path, Offset: 2 * i, Len: 1, Repl: "B", Class: "code"})
		}
		p := newPlan(t, path, content, hunks...) // IDs in ballot order
		got, err := p.Apply(mask)
		if err != nil {
			t.Fatal(err)
		}
		want := []byte(content)
		applied := 0
		for i := 0; i < count; i++ {
			if mask == "" || i < len(mask) && mask[i] == '1' {
				want[2*i] = 'B'
				applied++
			}
		}
		if got != applied {
			t.Fatalf("Apply(%q) on %d hunks reported %d, want %d", mask, count, got, applied)
		}
		if data, _ := os.ReadFile(path); string(data) != string(want) {
			t.Fatalf("Apply(%q): file %q, want %q", mask, data, want)
		}
	})
}
