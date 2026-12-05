// Package staleness consolidates freshness detection and dirty-file
// tracking for the codeindex and scope index stacks.
//
// Motivation: the trigram index, scope index, and session layer each
// re-implemented overlapping primitives: per-file metadata snapshots, directory walks
// to detect new files, mark-rebuild cycles for edits. Scattering the
// logic produced recurring bugs (phantom symbols after file deletion,
// silent-replace on size-only changes with the same mtime).
//
// This package exposes the canonical per-file `Entry` (path + mtime +
// size) and a `Diff` with Added / Modified / Deleted for callers to
// act on. A file-backed append-only `Tracker` replaces the
// read-merge-rewrite dirty lists that preceded it.
//
// Persistence: Snapshot is gob-serializable. idx and scope already
// embed per-file metadata in their own on-disk formats (FileEntry on
// idx, RecordMeta on scope), so neither needs a sidecar — they pass
// their own records into Check directly. A future session-delta
// consumer could add Save/Load helpers; none exist today.
package staleness

import (
	"os"
	"path"
	"path/filepath"
	"runtime"
	"sort"
	"strings"
	"sync"

	"github.com/jordw/rnav/internal/rpath"
)

// Entry captures per-file metadata sufficient to detect modifications.
// The Size field is load-bearing: a silent-replace with the same mtime
// but a different size must register as Modified.
//
// Known limitation: mtime has 1-second granularity on some filesystems
// (notably HFS+). Rapid writes within the same tick may not trip the
// check; documented and accepted — a cheap content hash would double
// the staleness cost.
type Entry struct {
	Path  string
	Mtime int64 // os.FileInfo.ModTime().UnixNano()
	Size  int64
}

// Snapshot is a point-in-time view of a set of files.
// Taken is the unix-nano timestamp when Capture ran. Entries is keyed
// by repo-relative path. Snapshot is gob-serializable.
type Snapshot struct {
	Taken   int64
	Entries map[string]Entry
}

// Diff is the result of comparing a Snapshot against the current
// filesystem state.
//
//	Added    — present on disk, absent from the snapshot
//	Modified — mtime or size differs
//	Deleted  — present in the snapshot, absent from disk
//
// All paths are repo-relative. Empty returns true when all three
// slices are empty.
type Diff struct {
	Added    []string
	Modified []string
	Deleted  []string
}

// Empty reports whether no changes were detected.
func (d *Diff) Empty() bool {
	return len(d.Added) == 0 && len(d.Modified) == 0 && len(d.Deleted) == 0
}

// WalkFn is the repo-walker shape shared with idx and scope. Every
// caller in rnav passes walk.RepoFiles; the package-level type exists
// so staleness itself doesn't import the walker implementation.
// The walker emits absolute paths.
type WalkFn func(root string, fn func(path string) error) error

// Capture walks the repo and returns a Snapshot keyed by repo-relative
// path. Files the walker skips (gitignored, binary) are simply absent
// from the result. On walk failure Capture still returns whatever it
// collected — a partial snapshot is more useful than none.
func Capture(root string, walk WalkFn) *Snapshot {
	snap := &Snapshot{
		Taken:   nowUnixNano(),
		Entries: make(map[string]Entry, 1024),
	}
	if walk == nil {
		return snap
	}
	var mu sync.Mutex
	_ = walk(root, func(abs string) error {
		info, err := os.Stat(abs)
		if err != nil {
			return nil
		}
		rel, err := rpath.Rel(root, abs)
		if err != nil || rel == "" {
			return nil
		}
		mu.Lock()
		snap.Entries[rel] = Entry{
			Path:  rel,
			Mtime: info.ModTime().UnixNano(),
			Size:  info.Size(),
		}
		mu.Unlock()
		return nil
	})
	return snap
}

// IsFresh reports whether the file at root/e.Path matches Entry e.
// Mismatched size — even with the same mtime — is treated as stale.
// Missing files are stale.
func IsFresh(root string, e Entry) bool {
	abs := e.Path
	if !filepath.IsAbs(abs) {
		abs = filepath.Join(root, e.Path)
	}
	info, err := os.Stat(abs)
	if err != nil {
		return false
	}
	return info.ModTime().UnixNano() == e.Mtime && info.Size() == e.Size
}

// Check compares a Snapshot against the filesystem and returns the
// Diff. Stat calls are parallel; total cost on 93k-file repos is
// ~60–70 ms.
//
// If snap is nil Check treats the snapshot as empty: every file the
// walker sees is Added. If walk is nil Check only stats the files
// already in snap (so it can report Modified + Deleted but never
// Added).
//
// Callers that want the git-index mtime fast-path — skip everything if
// .git/index hasn't moved — should call that externally; staleness
// deliberately doesn't know about git.
func Check(root string, snap *Snapshot, walk WalkFn) *Diff {
	diff := &Diff{}
	entries := map[string]Entry{}
	if snap != nil {
		entries = snap.Entries
	}

	// Phase 1: parallel-stat every known file for Modified/Deleted.
	type result struct {
		rel     string
		deleted bool
		changed bool
	}
	refs := make([]Entry, 0, len(entries))
	for _, e := range entries {
		refs = append(refs, e)
	}
	sort.Slice(refs, func(i, j int) bool { return refs[i].Path < refs[j].Path })

	results := make([]result, len(refs))
	if len(refs) > 0 {
		workers := runtime.GOMAXPROCS(0)
		if workers < 4 {
			workers = 4
		}
		ch := make(chan int, 256)
		var wg sync.WaitGroup
		for i := 0; i < workers; i++ {
			wg.Add(1)
			go func() {
				defer wg.Done()
				for ri := range ch {
					ref := refs[ri]
					abs := filepath.Join(root, ref.Path)
					info, err := os.Stat(abs)
					if err != nil {
						results[ri] = result{rel: ref.Path, deleted: true}
					} else if info.ModTime().UnixNano() != ref.Mtime || info.Size() != ref.Size {
						results[ri] = result{rel: ref.Path, changed: true}
					}
				}
			}()
		}
		for i := range refs {
			ch <- i
		}
		close(ch)
		wg.Wait()
	}
	for _, r := range results {
		switch {
		case r.deleted:
			diff.Deleted = append(diff.Deleted, r.rel)
		case r.changed:
			diff.Modified = append(diff.Modified, r.rel)
		}
	}

	// Phase 2: walk for Added. Callers that don't supply a walker pay
	// nothing but also get no new-file detection.
	if walk != nil {
		known := make(map[string]struct{}, len(entries))
		for p := range entries {
			known[p] = struct{}{}
		}
		var mu sync.Mutex
		_ = walk(root, func(abs string) error {
			rel, err := rpath.Rel(root, abs)
			if err != nil || rel == "" {
				return nil
			}
			mu.Lock()
			if _, ok := known[rel]; !ok {
				diff.Added = append(diff.Added, rel)
			}
			mu.Unlock()
			return nil
		})
		sort.Strings(diff.Added)
	}
	sort.Strings(diff.Modified)
	sort.Strings(diff.Deleted)
	return diff
}

// CheckWithDirMtimes is like Check but uses per-file mtimes in the
// snapshot to estimate per-directory mtimes, then skips directories
// whose mtime hasn't increased since the snapshot was taken. Faster
// on large repos where most directories are static between snapshots
// because it avoids a full walker traversal — only directories whose
// mtime grew are rescanned, plus any newly-created subdirectories.
//
// isIgnored is consulted for entries already in the snapshot (so a
// gitignore-policy change can prune stale records as Deleted) and for
// candidate Added paths (so the walker's policy is respected).
// Pass walk.IsAlwaysIgnoredPath in production; nil to disable.
func CheckWithDirMtimes(root string, snap *Snapshot, isIgnored func(string) bool) *Diff {
	if snap == nil {
		return &Diff{}
	}

	// Phase 1: parallel-stat known files for Modified/Deleted.
	type result struct {
		rel     string
		deleted bool
		changed bool
	}
	refs := make([]Entry, 0, len(snap.Entries))
	for _, e := range snap.Entries {
		refs = append(refs, e)
	}
	results := make([]result, len(refs))
	if len(refs) > 0 {
		workers := runtime.GOMAXPROCS(0)
		if workers < 4 {
			workers = 4
		}
		ch := make(chan int, 256)
		var wg sync.WaitGroup
		for i := 0; i < workers; i++ {
			wg.Add(1)
			go func() {
				defer wg.Done()
				for ri := range ch {
					ref := refs[ri]
					abs := filepath.Join(root, ref.Path)
					info, err := os.Stat(abs)
					if err != nil {
						results[ri] = result{rel: ref.Path, deleted: true}
					} else if info.ModTime().UnixNano() != ref.Mtime || info.Size() != ref.Size {
						results[ri] = result{rel: ref.Path, changed: true}
					}
				}
			}()
		}
		for i := range refs {
			ch <- i
		}
		close(ch)
		wg.Wait()
	}

	// Build directory mtime estimate (max-of-file-mtime per dir) and
	// indexed-path set for new-file detection.
	indexedDirs := make(map[string]int64, 4096)
	indexedSet := make(map[string]struct{}, len(refs))
	for _, ref := range refs {
		indexedSet[ref.Path] = struct{}{}
		dir := path.Dir(ref.Path)
		if ref.Mtime > indexedDirs[dir] {
			indexedDirs[dir] = ref.Mtime
		}
	}

	diff := &Diff{}
	for ri, r := range results {
		// Always-ignored entries: prune as Deleted regardless of stat
		// result. The walker no longer visits them, so without this
		// the policy change leaves stale records in the index.
		if isIgnored != nil && isIgnored(refs[ri].Path) {
			diff.Deleted = append(diff.Deleted, refs[ri].Path)
			continue
		}
		switch {
		case r.deleted:
			diff.Deleted = append(diff.Deleted, r.rel)
		case r.changed:
			diff.Modified = append(diff.Modified, r.rel)
		}
	}

	// Phase 2: detect new files. Scan only directories whose mtime
	// increased; recurse into newly-created subdirectories.
	for dir, maxMtime := range indexedDirs {
		info, err := os.Stat(filepath.Join(root, dir))
		if err != nil {
			continue
		}
		if info.ModTime().UnixNano() <= maxMtime {
			continue
		}
		entries, err := os.ReadDir(filepath.Join(root, dir))
		if err != nil {
			continue
		}
		for _, e := range entries {
			rel := path.Join(dir, e.Name())
			if e.IsDir() {
				if isIgnored != nil && isIgnored(rel) {
					continue
				}
				if _, known := indexedDirs[rel]; !known {
					scanNewDir(root, rel, indexedSet, &diff.Added)
				}
				continue
			}
			if isIgnored != nil && isIgnored(rel) {
				continue
			}
			if _, indexed := indexedSet[rel]; !indexed {
				diff.Added = append(diff.Added, rel)
			}
		}
	}

	sort.Strings(diff.Modified)
	sort.Strings(diff.Deleted)
	sort.Strings(diff.Added)
	return diff
}

// scanNewDir recursively walks a directory that wasn't in the snapshot
// and adds non-indexed files to out. Skips dotfile-prefix dirs and
// well-known build dirs (node_modules, vendor, target, build) as a
// pragmatic stand-in for full gitignore parsing — this path is only
// reached for newly-created directories where the walker hasn't run
// yet.
func scanNewDir(root, dir string, indexed map[string]struct{}, out *[]string) {
	entries, err := os.ReadDir(filepath.Join(root, dir))
	if err != nil {
		return
	}
	for _, e := range entries {
		name := e.Name()
		if strings.HasPrefix(name, ".") {
			continue
		}
		rel := path.Join(dir, name)
		if e.IsDir() {
			if name == "node_modules" || name == "vendor" || name == "target" || name == "build" {
				continue
			}
			scanNewDir(root, rel, indexed, out)
			continue
		}
		if _, alreadyIndexed := indexed[rel]; !alreadyIndexed {
			*out = append(*out, rel)
		}
	}
}
