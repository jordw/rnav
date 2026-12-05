package store

import (
	"bytes"
	"os"
	"path/filepath"
	"sort"
	"testing"
	"time"

	"github.com/jordw/rnav/internal/codeindex/walk"
)

// Regressions for the incremental tick's new-file discovery. It used to list
// only directories that directly held an indexed file, and only when their
// mtime exceeded the newest such file's: a new directory under a parent with
// no indexed files of its own (a/new1/y.go beside an indexed a/b/x.go) stayed
// invisible to symbol lookups until a full rebuild.

type tickRepo struct {
	t       *testing.T
	root    string
	rnavDir string
}

func newTickRepo(t *testing.T, files map[string]string) *tickRepo {
	t.Helper()
	r := &tickRepo{t: t, root: t.TempDir()}
	r.rnavDir = filepath.Join(r.root, ".rnav")
	if err := os.MkdirAll(r.rnavDir, 0o755); err != nil {
		t.Fatal(err)
	}
	for rel, body := range files {
		r.write(rel, body)
	}
	if err := BuildFullFromWalk(r.root, r.rnavDir, walk.RepoFiles, nil, tickExtractFuncs); err != nil {
		t.Fatal(err)
	}
	return r
}

// tickExtractFuncs records a function symbol per "func <name>(".
func tickExtractFuncs(absPath string, data []byte) []SymbolEntry {
	var out []SymbolEntry
	for _, p := range bytes.Split(data, []byte("func "))[1:] {
		if end := bytes.IndexByte(p, '('); end > 0 {
			out = append(out, SymbolEntry{
				Name: string(bytes.TrimSpace(p[:end])), Kind: KindFunction,
				StartLine: 1, EndLine: 1, EndByte: uint32(len(data)),
			})
		}
	}
	return out
}

func (r *tickRepo) write(rel, body string) {
	r.t.Helper()
	p := filepath.Join(r.root, filepath.FromSlash(rel))
	if err := os.MkdirAll(filepath.Dir(p), 0o755); err != nil {
		r.t.Fatal(err)
	}
	if err := os.WriteFile(p, []byte(body), 0o644); err != nil {
		r.t.Fatal(err)
	}
}

func (r *tickRepo) rename(from, to string) {
	r.t.Helper()
	dst := filepath.Join(r.root, filepath.FromSlash(to))
	if err := os.MkdirAll(filepath.Dir(dst), 0o755); err != nil {
		r.t.Fatal(err)
	}
	if err := os.Rename(filepath.Join(r.root, filepath.FromSlash(from)), dst); err != nil {
		r.t.Fatal(err)
	}
}

// tick runs a reconciling tick, as a command would once walkTTL has passed.
func (r *tickRepo) tick() {
	r.t.Helper()
	old := time.Now().Add(-walkTTL - time.Second)
	_ = os.Chtimes(filepath.Join(r.rnavDir, walkStampFile), old, old)
	if !Staleness(r.root, r.rnavDir) {
		r.t.Fatal("tick would fast-path")
	}
	IncrementalTick(r.root, r.rnavDir, walk.RepoFiles, tickExtractFuncs)
}

// where returns the files defining symbol name, sorted.
func (r *tickRepo) where(name string) []string {
	r.t.Helper()
	d := loadIndex(r.rnavDir)
	if d == nil {
		r.t.Fatal("no index")
	}
	var out []string
	for _, s := range QuerySymbolsByName(d, name) {
		out = append(out, d.Files[s.FileID].Path)
	}
	sort.Strings(out)
	return out
}

func (r *tickRepo) want(name string, files ...string) {
	r.t.Helper()
	got := r.where(name)
	if len(got) != len(files) {
		r.t.Fatalf("%s defined in %v, want %v", name, got, files)
	}
	for i := range got {
		if got[i] != files[i] {
			r.t.Fatalf("%s defined in %v, want %v", name, got, files)
		}
	}
}

var nestedRepo = map[string]string{"a/b/x.go": "package b\nfunc InX() {}\n"}

func TestTick_NewSiblingDirUnderFilelessParent(t *testing.T) {
	for _, priorTick := range []bool{false, true} {
		r := newTickRepo(t, nestedRepo)
		if priorTick {
			r.tick() // the scan record exists: only changed dirs are listed
		}
		r.write("a/new1/y.go", "package new1\nfunc InSiblingNewDir() {}\n")
		r.tick()
		r.want("InSiblingNewDir", "a/new1/y.go")
		r.want("InX", "a/b/x.go")
	}
}

func TestTick_NewDirAtFilelessRoot(t *testing.T) {
	r := newTickRepo(t, nestedRepo)
	r.tick()
	r.write("top/q.go", "package top\nfunc InTop() {}\n")
	r.write("root.go", "package root\nfunc InRoot() {}\n")
	r.tick()
	r.want("InTop", "top/q.go")
	r.want("InRoot", "root.go")
}

func TestTick_NestedNewDirs(t *testing.T) {
	r := newTickRepo(t, nestedRepo)
	r.tick()
	r.write("a/b/c/d/e/deep.go", "package e\nfunc InDeep() {}\n")
	r.write("a/n1/n2/mid.go", "package n2\nfunc InMid() {}\n")
	r.tick()
	r.want("InDeep", "a/b/c/d/e/deep.go")
	r.want("InMid", "a/n1/n2/mid.go")
}

// A directory created empty and seen by a tick gets its file later: only the
// empty directory's own mtime moves, so the scan must keep watching it.
func TestTick_FileLaterAddedToEmptyNewDir(t *testing.T) {
	r := newTickRepo(t, nestedRepo)
	r.tick()
	if err := os.MkdirAll(filepath.Join(r.root, "a", "empty", "deeper"), 0o755); err != nil {
		t.Fatal(err)
	}
	r.tick()
	r.tick()
	r.write("a/empty/deeper/late.go", "package deeper\nfunc InLate() {}\n")
	r.tick()
	r.want("InLate", "a/empty/deeper/late.go")
	// Once it holds an indexed file the directory needn't be watched.
	r.tick()
	if _, watch := readWalkStamp(r.rnavDir); len(watch) != 0 {
		t.Errorf("watch list = %v, want empty", watch)
	}
}

func TestTick_RenamedDir(t *testing.T) {
	r := newTickRepo(t, map[string]string{
		"a/b/x.go":   "package b\nfunc InX() {}\n",
		"a/b/s/z.go": "package s\nfunc InZ() {}\n",
	})
	r.tick()
	r.rename("a/b", "a/c")
	r.tick()
	r.want("InX", "a/c/x.go")
	r.want("InZ", "a/c/s/z.go")
}

func TestTick_MovedDirToNewParent(t *testing.T) {
	r := newTickRepo(t, map[string]string{
		"a/b/x.go":   "package b\nfunc InX() {}\n",
		"keep/k.go":  "package keep\nfunc InK() {}\n",
		"a/b/s/z.go": "package s\nfunc InZ() {}\n",
	})
	r.tick()
	r.rename("a/b", "elsewhere/deep/b")
	r.tick()
	r.want("InX", "elsewhere/deep/b/x.go")
	r.want("InZ", "elsewhere/deep/b/s/z.go")
	r.want("InK", "keep/k.go")
}

func TestTick_DeletedDir(t *testing.T) {
	r := newTickRepo(t, map[string]string{
		"a/b/x.go":   "package b\nfunc InX() {}\n",
		"a/b/s/z.go": "package s\nfunc InZ() {}\n",
		"keep/k.go":  "package keep\nfunc InK() {}\n",
	})
	r.tick()
	if err := os.RemoveAll(filepath.Join(r.root, "a")); err != nil {
		t.Fatal(err)
	}
	r.tick()
	r.want("InX")
	r.want("InZ")
	r.want("InK", "keep/k.go")
}

// The old test compared a directory's mtime with its newest indexed file's: a
// file created before another one in the same directory was edited and
// patched in (as rnav's own edits are) was never looked for.
func TestTick_NewFileThenNewerEditInSameDir(t *testing.T) {
	r := newTickRepo(t, map[string]string{
		"a/x.go": "package a\nfunc InX() {}\n",
		"a/w.go": "package a\nfunc InW() {}\n",
	})
	r.tick()
	r.write("a/y.go", "package a\nfunc InY() {}\n")
	r.write("a/w.go", "package a\nfunc InW2() {}\n")
	later := time.Now().Add(time.Hour)
	if err := os.Chtimes(filepath.Join(r.root, "a", "w.go"), later, later); err != nil {
		t.Fatal(err)
	}
	PatchDirtyFiles(r.root, r.rnavDir, []string{"a/w.go"}, tickExtractFuncs)
	r.want("InW2", "a/w.go")
	r.tick()
	r.want("InW2", "a/w.go")
	r.want("InY", "a/y.go")
}

// New directories are entered the way the walk enters them: dot-directories
// and names like build/ are indexed unless gitignored, and gitignored ones
// are neither reported nor watched.
func TestTick_NewDirsFollowWalkPolicy(t *testing.T) {
	r := newTickRepo(t, map[string]string{
		".gitignore": "ignored/\n",
		"a/b/x.go":   "package b\nfunc InX() {}\n",
	})
	r.tick()
	r.write("a/.hidden/h.go", "package h\nfunc InHidden() {}\n")
	r.write("a/build/g.go", "package g\nfunc InBuild() {}\n")
	r.write("a/ignored/i.go", "package i\nfunc InIgnored() {}\n")
	if err := os.MkdirAll(filepath.Join(r.root, "a", "ignored", "empty"), 0o755); err != nil {
		t.Fatal(err)
	}
	r.tick()
	r.want("InHidden", "a/.hidden/h.go")
	r.want("InBuild", "a/build/g.go")
	r.want("InIgnored")
	r.tick() // the new dirs are indexed now; only ignored ones could linger
	if _, watch := readWalkStamp(r.rnavDir); len(watch) != 0 {
		t.Errorf("watch list = %v, want empty (ignored dirs are not watched)", watch)
	}
}

// A tick with no stamp, or a stamp from an older rnav, lists every directory.
func TestReadWalkStamp_LegacyOrMissing(t *testing.T) {
	dir := t.TempDir()
	if s, w := readWalkStamp(dir); s != 0 || w != nil {
		t.Errorf("missing stamp = %d %v", s, w)
	}
	stampWalk(dir) // legacy: empty content
	if s, w := readWalkStamp(dir); s != 0 || w != nil {
		t.Errorf("empty stamp = %d %v", s, w)
	}
	start := time.Unix(0, 1234567890)
	recordWalk(dir, start, []string{"a/empty", "b"})
	if s, w := readWalkStamp(dir); s != 1234567890 || len(w) != 2 || w[0] != "a/empty" || w[1] != "b" {
		t.Errorf("recorded stamp = %d %v", s, w)
	}
}
