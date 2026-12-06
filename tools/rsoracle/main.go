// Command rsoracle dumps, per file, what `rnav files` annotates its hits with:
// symbols (ondemand GetSymbolsByFile, in its order) and loop spans
// (loops.Analyze). It is the Go side of the annotation differential: `rnav
// __symdump <repo-root> <out-dir>` writes the same format from the Rust code
// (rust/crates/rnav/src/symbols.rs, loops.rs), and the two trees must be
// identical (scripts/rs-ci-diff). Test tooling only (rust/SPIKE-step2-files.md).
//
//	go run ./tools/rsoracle <repo-root> <out-dir>
//	go run ./tools/rsoracle -index <repo-root> <rnav-dir>   # trigram-only Go index
//
// One file per source file with anything to say, at <out-dir>/<rel>.o:
//
//	S <startLine> <endLine> <name>
//	L <line> <col> <endLine> <endCol> <kind>
package main

import (
	"bufio"
	"context"
	"fmt"
	"os"
	"path/filepath"
	"runtime"
	"sync"

	"github.com/jordw/rnav/internal/codeindex/ondemand"
	"github.com/jordw/rnav/internal/codeindex/store"
	"github.com/jordw/rnav/internal/codeindex/walk"
	"github.com/jordw/rnav/internal/loops"
	"github.com/jordw/rnav/internal/rpath"
)

func main() {
	if len(os.Args) == 4 && os.Args[1] == "-index" {
		// The index the Rust port must reproduce byte for byte: Go's full
		// build with a nil symbol extractor.
		root, _ := filepath.Abs(os.Args[2])
		if err := store.BuildFullFromWalk(root, os.Args[3], walk.RepoFiles, nil); err != nil {
			fmt.Fprintln(os.Stderr, err)
			os.Exit(1)
		}
		return
	}
	if len(os.Args) != 3 {
		fmt.Fprintln(os.Stderr, "usage: rsoracle <repo-root> <out-dir>")
		os.Exit(2)
	}
	root, _ := filepath.Abs(os.Args[1])
	out := os.Args[2]
	var paths []string
	_ = walk.RepoFiles(root, func(p string) error { paths = append(paths, p); return nil })
	od := ondemand.NewOnDemand(root)
	ctx := context.Background()
	ch := make(chan string)
	var wg sync.WaitGroup
	for w := 0; w < runtime.NumCPU(); w++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			for p := range ch {
				dump(ctx, od, root, out, p)
			}
		}()
	}
	for _, p := range paths {
		ch <- p
	}
	close(ch)
	wg.Wait()
	fmt.Fprintf(os.Stderr, "rsoracle: %d files\n", len(paths))
}

func dump(ctx context.Context, od *ondemand.OnDemand, root, out, p string) {
	syms, _ := od.GetSymbolsByFile(ctx, p)
	var lps []loops.Loop
	if in := loops.NewCache().Get(p); in != nil {
		lps = in.Loops
	}
	if len(syms) == 0 && len(lps) == 0 {
		return
	}
	rel, _ := rpath.Rel(root, p)
	dst := filepath.Join(out, filepath.FromSlash(rel)+".o")
	_ = os.MkdirAll(filepath.Dir(dst), 0o755)
	f, err := os.Create(dst)
	if err != nil {
		return
	}
	defer f.Close()
	w := bufio.NewWriter(f)
	for _, s := range syms {
		fmt.Fprintf(w, "S %d %d %s\n", s.StartLine, s.EndLine, s.Name)
	}
	for _, l := range lps {
		fmt.Fprintf(w, "L %d %d %d %d %s\n", l.Line, l.Col, l.EndLine, l.EndCol, l.Kind)
	}
	w.Flush()
}
