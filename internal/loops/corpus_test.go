package loops

import (
	"fmt"
	"io/fs"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/jordw/rnav/internal/lexkit"
)

// TestCorpusBalance scans a real Ruby/ERB tree (LOOPS_CORPUS=<dir>) and
// reports files whose blocks don't balance — closers with nothing open, or
// frames left open at EOF — which is how a lexing gap shows up. Opt-in.
func TestCorpusBalance(t *testing.T) {
	root := os.Getenv("LOOPS_CORPUS")
	if root == "" {
		t.Skip()
	}
	bad, total, loops := 0, 0, 0
	filepath.WalkDir(root, func(p string, d fs.DirEntry, err error) error {
		if d.IsDir() && (d.Name() == "node_modules" || d.Name() == ".git" || d.Name() == "vendor") {
			return filepath.SkipDir
		}
		l := lang(p)
		if l != "ruby" && l != "erb" {
			return nil
		}
		src, _ := os.ReadFile(p)
		if l == "erb" {
			src = erbToRuby(src)
		}
		sc := &rbScanner{s: lexkit.New(src), stmtStart: true}
		sc.run()
		total++
		loops += len(sc.out)
		if sc.underflow > 0 {
			ln, _ := newLineTable(src).pos(sc.underAt)
			fmt.Printf("%s: %d underflow first L%d\n", p, sc.underflow, ln)
			bad++
		} else if len(sc.stack) > 0 {
			bad++
			lt := newLineTable(src)
			var open []string
			for _, f := range sc.stack {
				ln, _ := lt.pos(f.open)
				open = append(open, fmt.Sprintf("%c@L%d", f.kind, ln))
			}
			fmt.Printf("%s: unclosed %s\n", p, strings.Join(open, " "))
		}
		return nil
	})
	fmt.Printf("%d/%d files unbalanced, %d loops\n", bad, total, loops)
}
