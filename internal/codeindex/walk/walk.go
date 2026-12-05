// Package walk is the leaf package for gitignore-aware repo traversal.
//
// Callers that only need to enumerate files in a repo can import this
// package without dragging in parsers, resolvers, or the rest of
// internal/ondemand. Behaviour (gitignore rules including nested .gitignore
// files, the max-size filter, always-ignored directories) matches what was
// previously in internal/ondemand.WalkRepoFiles. Binary detection needs file
// contents, so it is left to callers that read them (IsBinary).
package walk

import (
	"bytes"
	"errors"
	"io/fs"
	"os"
	"path/filepath"
	"runtime"
	"strings"

	"github.com/jordw/rnav/internal/rpath"
	"sync"
	"sync/atomic"
)

// errAbort is the internal sentinel used to short-circuit a parallel
// walk once the consumer goroutine has decided to stop (because fn
// returned an error). Never escapes the walk package.
var errAbort = errors.New("walk: aborted")

// alwaysIgnore contains repo metadata names that are always skipped regardless of .gitignore.
var alwaysIgnore = []string{
	".git", ".rnav", ".claude",
}

// IsAlwaysIgnoredPath reports whether rel contains a path segment in
// alwaysIgnore (.git, .rnav, .claude). Used by callers — notably the
// symbol index — to prune stale entries that point into directories
// the walker no longer visits, so reports like `rnav orient` don't
// surface .claude/worktrees files just because they were indexed
// before the ignore policy covered them.
func IsAlwaysIgnoredPath(rel string) bool {
	for _, seg := range strings.Split(filepath.ToSlash(rel), "/") {
		for _, ign := range alwaysIgnore {
			if seg == ign {
				return true
			}
		}
	}
	return false
}

// DefaultIgnore is the fallback ignore list used when no .gitignore is
// present. Includes unambiguously non-source build/output dirs from a
// few language ecosystems (.luarocks, zig-cache/.zig-cache/zig-out,
// .bundle) so cross-file walks don't have to replicate them. Generic
// names like tmp/log/coverage and ecosystem-specific ones like
// storage (Laravel) stay out — they're user-claimable as source dirs;
// callers that need them apply a post-filter (see rename_companion.go,
// cross_file_php.go, cross_file_ruby.go).
var DefaultIgnore = []string{
	".git", ".claude", "node_modules", "vendor", "__pycache__",
	".venv", "venv", "target", "build", "dist", ".next",
	".idea", ".vscode", "bin", "obj",
	".luarocks",
	"zig-cache", "zig-out", ".zig-cache",
	".bundle",
}

// IgnoreFilter filters already-collected repo-relative paths the same way a
// live walk would: dropping always-ignored segments (.git/.rnav/.claude),
// gitignored files and anything beneath a gitignored directory, or — when the
// repo has no .gitignore — DefaultIgnore directory names. It exists for callers
// (notably `rnav files`) that query the persisted trigram index, whose entries
// can outlive a .gitignore change the live walk already honors.
type IgnoreFilter struct {
	gi *GitIgnoreMatcher
}

// NewIgnoreFilter loads the repo's .gitignore (if any) once, for reuse across
// many Ignored() calls.
func NewIgnoreFilter(root string) *IgnoreFilter {
	return &IgnoreFilter{gi: LoadGitIgnore(root)}
}

// Ignored reports whether rel (a path relative to the repo root, OS- or
// slash-separated) would be excluded by the live walk.
func (f *IgnoreFilter) Ignored(rel string) bool {
	rel = filepath.ToSlash(rel)
	if IsAlwaysIgnoredPath(rel) {
		return true
	}
	segs := strings.Split(rel, "/")
	if f.gi == nil {
		for _, seg := range segs {
			for _, ign := range DefaultIgnore {
				if seg == ign {
					return true
				}
			}
		}
		return false
	}
	// A gitignored ancestor directory prunes everything beneath it, mirroring
	// shouldIgnoreDir + SkipDir during the live walk (e.g. "/tmp/*" ignores
	// tmp/cache, which must also drop tmp/cache/bootsnap/<file>).
	for i := 0; i < len(segs)-1; i++ {
		if f.gi.IsIgnored(strings.Join(segs[:i+1], "/"), true) {
			return true
		}
	}
	return f.gi.IsIgnored(rel, false)
}

// Admits reports whether a live walk of root would yield rel (repo-relative):
// a regular file, not a symlink, at most 1 MiB, not ignored, and not inside a
// nested git repository. It is for callers that discover paths some other way
// (the staleness scan) and must agree with the walk, or a path the walk never
// indexes looks new forever.
func (f *IgnoreFilter) Admits(root, rel string) bool {
	if f.Ignored(rel) {
		return false
	}
	info, err := os.Lstat(filepath.Join(root, rel))
	if err != nil || !info.Mode().IsRegular() || info.Size() > 1<<20 {
		return false
	}
	for dir := filepath.Dir(filepath.FromSlash(rel)); dir != "." && dir != string(filepath.Separator); dir = filepath.Dir(dir) {
		if _, err := os.Stat(filepath.Join(root, dir, ".git")); err == nil {
			return false
		}
	}
	return true
}

// SkipsDir reports whether a live walk of root would not descend into the
// directory rel (repo-relative): an always-ignored or ignored directory (rel
// itself or an ancestor, as Ignored decides it), or a nested git repository.
// The staleness scan uses it to keep out of what the walk never indexes.
func (f *IgnoreFilter) SkipsDir(root, rel string) bool {
	rel = filepath.ToSlash(rel)
	if rel == "." || rel == "" {
		return false
	}
	if IsAlwaysIgnoredPath(rel) {
		return true
	}
	segs := strings.Split(rel, "/")
	if f.gi == nil {
		for _, seg := range segs {
			for _, ign := range DefaultIgnore {
				if seg == ign {
					return true
				}
			}
		}
	} else {
		for i := range segs {
			if f.gi.IsIgnored(strings.Join(segs[:i+1], "/"), true) {
				return true
			}
		}
	}
	_, err := os.Stat(filepath.Join(root, filepath.FromSlash(rel), ".git"))
	return err == nil
}

// DirFiles walks a subdirectory of root, respecting .gitignore from root.
// Files larger than 1 MiB are skipped (matching the prior behaviour of
// internal/ondemand.WalkDirFiles).
func DirFiles(root, dir string, fn func(path string) error) error {
	gitignore := LoadGitIgnore(root)
	return filepath.WalkDir(dir, func(path string, d fs.DirEntry, err error) error {
		if err != nil {
			return nil
		}
		if d.IsDir() {
			if shouldIgnoreDir(d.Name(), path, root, gitignore) {
				return filepath.SkipDir
			}
			return nil
		}
		if shouldIgnoreFile(d.Name()) || isSymlink(d) {
			return nil
		}
		if gitignore != nil {
			rel, _ := rpath.Rel(root, path)
			if gitignore.IsIgnored(rel, false) {
				return nil
			}
		}
		info, err := d.Info()
		if err != nil || info.Size() > 1<<20 {
			return nil
		}
		return fn(path)
	})
}

// RepoFiles walks every file in root that isn't filtered by .gitignore,
// the always-ignored directories, or the 1 MiB size cap. fn is called
// once per surviving file with its absolute path.
//
// Internally the walk fans out one goroutine per top-level subdirectory
// (capped at runtime.NumCPU()) and funnels paths through a single
// consumer goroutine that invokes fn — so callers don't need any
// synchronization, and the cost model matches the old single-goroutine
// implementation. Files from different subtrees are reported in
// arbitrary interleaved order; within a subtree, WalkDir order is
// preserved.
//
// Returning a non-nil error from fn cancels the walk; that error is
// returned to the caller (filepath.SkipAll is treated as a successful
// early stop and returns nil, matching filepath.WalkDir semantics).
func RepoFiles(root string, fn func(path string) error) error {
	paths := make(chan string, 256)
	done := make(chan struct{})
	var (
		cancel atomic.Bool
		fnErr  error
	)
	go func() {
		defer close(done)
		for p := range paths {
			if cancel.Load() {
				continue // drain remaining buffered paths so producers unblock
			}
			if err := fn(p); err != nil {
				fnErr = err
				cancel.Store(true)
			}
		}
	}()

	walkErr := walkPaths(root, func(p string) error {
		if cancel.Load() {
			return errAbort
		}
		paths <- p
		return nil
	})
	close(paths)
	<-done

	if fnErr != nil {
		if fnErr == filepath.SkipAll {
			return nil
		}
		return fnErr
	}
	if walkErr != nil && walkErr != errAbort {
		return walkErr
	}
	return nil
}

// walkPaths is the shared parallel-walk core. It fans out one goroutine
// per top-level subdirectory and calls onPath from those goroutines.
// onPath must be safe for concurrent calls — RepoFiles wraps it with a
// channel + single consumer to expose a sequential callback to outside
// callers; this unexported entry point is the only direct consumer
// (used by walk_bench_test.go for the parallel-baseline benchmark).
//
// Returning a non-nil error from onPath cancels the walk best-effort:
// in-flight goroutines may call onPath once more before exiting.
func walkPaths(root string, onPath func(path string) error) error {
	gitignore := LoadGitIgnore(root)
	entries, err := os.ReadDir(root)
	if err != nil {
		return err
	}

	var (
		errMu    sync.Mutex
		firstErr error
	)
	setErr := func(e error) {
		errMu.Lock()
		if firstErr == nil {
			firstErr = e
		}
		errMu.Unlock()
	}
	hasErr := func() bool {
		errMu.Lock()
		defer errMu.Unlock()
		return firstErr != nil
	}

	// Top-level files in root itself, processed inline before fan-out.
	for _, e := range entries {
		if e.IsDir() {
			continue
		}
		name := e.Name()
		if shouldIgnoreFile(name) || e.Type()&fs.ModeSymlink != 0 {
			continue
		}
		if gitignore != nil && gitignore.IsIgnored(name, false) {
			continue
		}
		info, ierr := e.Info()
		if ierr != nil || info.Size() > 1<<20 {
			continue
		}
		if err := onPath(filepath.Join(root, name)); err != nil {
			return err
		}
	}

	walkSubtree := func(path string) {
		filepath.WalkDir(path, func(p string, d fs.DirEntry, err error) error {
			if hasErr() {
				return filepath.SkipAll
			}
			if err != nil {
				return nil
			}
			if d.IsDir() {
				if shouldIgnoreDir(d.Name(), p, root, gitignore) {
					return filepath.SkipDir
				}
				return nil
			}
			if shouldIgnoreFile(d.Name()) || isSymlink(d) {
				return nil
			}
			if gitignore != nil {
				rel, _ := rpath.Rel(root, p)
				if gitignore.IsIgnored(rel, false) {
					return nil
				}
			}
			info, err := d.Info()
			if err != nil || info.Size() > 1<<20 {
				return nil
			}
			if err := onPath(p); err != nil {
				setErr(err)
				return filepath.SkipAll
			}
			return nil
		})
	}

	sem := make(chan struct{}, runtime.NumCPU())
	var wg sync.WaitGroup
	for _, e := range entries {
		if !e.IsDir() {
			continue
		}
		path := filepath.Join(root, e.Name())
		if shouldIgnoreDir(e.Name(), path, root, gitignore) {
			continue
		}
		wg.Add(1)
		sem <- struct{}{}
		go func(p string) {
			defer wg.Done()
			defer func() { <-sem }()
			walkSubtree(p)
		}(path)
	}
	wg.Wait()
	return firstErr
}

// shouldIgnoreDir returns true if a directory should be skipped.
// Uses .gitignore when available, falls back to DefaultIgnore.
func shouldIgnoreDir(name, path, root string, gitignore *GitIgnoreMatcher) bool {
	// Always skip rnav/git internals and agent worktree containers.
	for _, ign := range alwaysIgnore {
		if name == ign {
			return true
		}
	}
	// Nested git repositories/worktrees have their own root, index, session,
	// and checkpoint state. Do not index them as ordinary child directories
	// of the parent repo. The root itself is allowed to have a .git file
	// because linked worktrees use that shape.
	if filepath.Clean(path) != filepath.Clean(root) {
		if _, err := os.Stat(filepath.Join(path, ".git")); err == nil {
			return true
		}
	}
	if gitignore != nil {
		rel, _ := rpath.Rel(root, path)
		if rel != "." && gitignore.IsIgnored(rel, true) {
			return true
		}
	} else {
		// No .gitignore — use hardcoded fallback.
		for _, ign := range DefaultIgnore {
			if name == ign {
				return true
			}
		}
	}
	return false
}

// isSymlink reports whether a walked entry is a symbolic link. Symlinked files
// are skipped, as ripgrep does by default: the link's target is walked under
// its own path when it lives in the repo. Following links would list one file
// under two paths — a double hit in every search and ballot, and an edit
// through the link path would replace the link with a regular-file copy.
func isSymlink(d fs.DirEntry) bool {
	return d.Type()&fs.ModeSymlink != 0
}

// IsBinary reports whether data looks like a binary file, by git's rule: a NUL
// byte in the first 8000 bytes. The walk doesn't read file contents, so callers
// that do (search, refs, edits) apply it to skip compiled output and images.
func IsBinary(data []byte) bool {
	if len(data) > 8000 {
		data = data[:8000]
	}
	return bytes.IndexByte(data, 0) >= 0
}

func shouldIgnoreFile(name string) bool {
	for _, ign := range alwaysIgnore {
		if name == ign {
			return true
		}
	}
	return false
}
