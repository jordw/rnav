package main

import (
	"bytes"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/jordw/rnav/internal/codeindex/store"
)

// The Rust front end (rust/README.md) reads and writes the shared index itself,
// and hands a write to this binary as `rnav-go __ensure-index` with
// RNAV_FROM_RS=1 when it cannot carry it (a path that is not UTF-8) or when
// RNAV_RS_GO_WRITER=1 asks it to.
// That call prints nothing, exits 0 and leaves exactly the index a Go command
// would have built: queries answer the same and nothing is rebuilt after it.
// Without the variable it stays an unknown command.
func TestEnsureIndex_HiddenEntryForTheRustFrontEnd(t *testing.T) {
	r := newE2ERepo(t, goFiles(20))

	code, out := r.rnav("", "__ensure-index")
	if code != 2 || !strings.Contains(out, `unknown command "__ensure-index"`) {
		t.Fatalf("without %s: exit %d, want 2 and unknown command:\n%s", fromRustEnv, code, out)
	}
	if len(r.rnavDirs()) != 0 {
		t.Fatalf("unknown command built an index: %v", r.rnavDirs())
	}

	ensure := func() {
		t.Helper()
		cmd := exec.Command(os.Args[0], ensureIndexCmd)
		cmd.Dir = filepath.Join(r.root, "pkg") // a subdirectory: the repo root is found as usual
		cmd.Env = append(os.Environ(), "RNAV_TEST_AS_RNAV=1", "RNAV_HOME="+r.home, fromRustEnv+"=1")
		var stdout, stderr bytes.Buffer
		cmd.Stdout, cmd.Stderr = &stdout, &stderr
		if err := cmd.Run(); err != nil || stdout.Len() != 0 || stderr.Len() != 0 {
			t.Fatalf("%s: err %v, stdout %q, stderr %q", ensureIndexCmd, err, stdout.String(), stderr.String())
		}
	}
	ensure()
	dirs := r.rnavDirs()
	if len(dirs) != 1 {
		t.Fatalf("want one index dir, have %v", dirs)
	}
	if !store.HasSymbolIndex(dirs[0]) {
		t.Fatal("no symbol index after __ensure-index")
	}
	stamp := filepath.Join(dirs[0], "extractor-version")
	before, err := os.Stat(stamp)
	if err != nil {
		t.Fatal(err)
	}

	// A Go command on that index: no rebuild (the stamp is only written by a
	// full build), and the answer a fresh index gives.
	got := r.mustRnav("orient", "Func007")
	if !strings.Contains(got, "pkg/f007.go") {
		t.Fatalf("orient after __ensure-index:\n%s", got)
	}
	r.write("pkg/f007.go", "package pkg\n\nfunc Renamed007() int { return 7 }\n")
	// Past the tick's walk TTL, so this ensure runs the stat walk and patches.
	old := time.Now().Add(-time.Minute)
	if err := os.Chtimes(filepath.Join(dirs[0], ".walk.stamp"), old, old); err != nil {
		t.Fatal(err)
	}
	ensure()
	if got := r.mustRnav("orient", "Renamed007"); !strings.Contains(got, "pkg/f007.go") {
		t.Fatalf("edit not picked up:\n%s", got)
	}
	after, err := os.Stat(stamp)
	if err != nil {
		t.Fatal(err)
	}
	if !after.ModTime().Equal(before.ModTime()) {
		t.Fatal("index was rebuilt from scratch: the stamp was rewritten")
	}
}
