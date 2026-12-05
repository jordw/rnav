package main

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/jordw/rnav/internal/codeindex/store"
)

// A repo whose files yield no symbols at all (only text) gets an index like
// any other: built once, then reused by every later command (the stamp is
// not rewritten, the index file is not touched while nothing changes), and
// ticked, not rebuilt, on edits — including the edit that adds its first
// symbols, which the tick must index.
func TestIndex_SymbolLessRepoIsBuiltOnceThenReused(t *testing.T) {
	r := newE2ERepo(t, map[string]string{
		"README.md":      "# notes\n\nalpha bravo charlie\n",
		"docs/guide.txt": "delta echo foxtrot\n",
	})
	if out := r.mustRnav("files", "bravo"); !strings.Contains(out, "README.md") {
		t.Fatalf("files bravo: %s", out)
	}
	dirs := r.rnavDirs()
	if len(dirs) != 1 {
		t.Fatalf("want one index dir, have %v", dirs)
	}
	idx := filepath.Join(dirs[0], store.TrigramFile)
	stamp := filepath.Join(dirs[0], "extractor-version")
	type state struct {
		idxMod, stampMod time.Time
		idx              string
	}
	snap := func() state {
		t.Helper()
		fi, err := os.Stat(idx)
		if err != nil {
			t.Fatal(err)
		}
		si, err := os.Stat(stamp)
		if err != nil {
			t.Fatal(err)
		}
		b, _ := os.ReadFile(idx)
		return state{fi.ModTime(), si.ModTime(), string(b)}
	}
	h, err := store.ReadHeader(dirs[0])
	if err != nil || h.NumSymbols != 0 || !h.SymbolsComplete() {
		t.Fatalf("after the first build: header %+v, %v; want 0 symbols, complete", h, err)
	}
	built := snap()

	// The next command is the first tick after the build, as in any repo: it
	// may stamp the git mtime into the header in place (same bytes here) and
	// starts the walk clock. No rebuild: same stamp, same index.
	r.rnav("", "files", "echo")
	settled := snap()
	if settled.idx != built.idx || settled.stampMod != built.stampMod {
		t.Fatal("the command after the first build rebuilt the index of an unchanged symbol-less repo")
	}
	// Later commands, nothing changed: nothing is written at all.
	for _, q := range [][]string{{"orient", "Nothing"}, {"files", "charlie"}, {"files", "echo"}} {
		r.rnav("", q...)
		if now := snap(); now != settled {
			t.Fatalf("rnav %v rewrote the index of an unchanged symbol-less repo (index %v -> %v, stamp %v -> %v)",
				q, settled.idxMod, now.idxMod, settled.stampMod, now.stampMod)
		}
	}

	// An edit ticks the index (new content found) without a full rebuild
	// (the stamp is written only by a full build).
	r.write("docs/guide.txt", "delta echo golfhotel\n")
	r.git("add", "-A")
	if out := r.mustRnav("files", "golfhotel"); !strings.Contains(out, "docs/guide.txt") {
		t.Fatalf("files golfhotel after the edit: %s", out)
	}
	ticked := snap()
	if ticked.idx == built.idx {
		t.Fatal("the edit did not reach the index")
	}
	if ticked.stampMod != built.stampMod {
		t.Fatal("an edit to a symbol-less repo forced a full rebuild (stamp rewritten)")
	}
	if !strings.Contains(ticked.idx, "docs/guide.txt") {
		t.Fatal("index lost its files")
	}
	r.rnav("", "files", "delta")
	if now := snap(); now.idx != ticked.idx || now.stampMod != ticked.stampMod {
		t.Fatal("the index was rewritten again after the tick, with nothing changed")
	}

	// The first source file: the tick extracts its symbols into the (so far
	// empty, complete) symbol table.
	r.write("pkg/a.go", "package pkg\n\nfunc FirstSymbol() {}\n")
	r.git("add", "-A")
	if out := r.mustRnav("orient", "FirstSymbol"); !strings.Contains(out, "pkg/a.go") {
		t.Fatalf("orient FirstSymbol: %s", out)
	}
	if snap().stampMod != built.stampMod {
		t.Fatal("adding the first source file forced a full rebuild")
	}
	h, err = store.ReadHeader(dirs[0])
	if err != nil || h.NumSymbols == 0 || !h.SymbolsComplete() {
		t.Fatalf("after the first source file: header %+v, %v; want its symbols, complete", h, err)
	}
	if got := store.LookupSymbols(dirs[0], "FirstSymbol"); len(got) != 1 {
		t.Fatalf("FirstSymbol in the index: %+v", got)
	}
}
