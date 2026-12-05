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
	"time"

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

// DirMtimeSlack is how far before DirOptions.Since a directory's mtime may
// lie and still have it listed. It absorbs coarse filesystem timestamps (1 s
// on HFS+, 2 s on FAT, a clock tick on Linux) so a change made just as the
// previous scan started is not lost to rounding.
const DirMtimeSlack = 2 * int64(time.Second)

// DirOptions configures CheckWithDirMtimes.
type DirOptions struct {
	// IsIgnored is consulted for entries already in the snapshot (so a
	// policy change prunes stale records as Deleted) and for directories and
	// files found by the scan. Pass walk.IsAlwaysIgnoredPath; nil disables.
	IsIgnored func(rel string) bool
	// SkipDir reports whether the walker would not descend into directory
	// rel (gitignored, a nested repository). The scan neither reports files
	// below it nor watches it. nil falls back to skipping dot-directories and
	// node_modules, vendor, target and build.
	SkipDir func(rel string) bool
	// Since is the unix-nano time the previous scan started. A directory
	// whose mtime is at or after Since (less DirMtimeSlack) is listed for new
	// entries. 0 lists every directory: use it when no earlier scan is known.
	Since int64
	// Watch is the Watch list an earlier scan returned: directories holding
	// no indexed file, checked like the others so that a file later created
	// in one (an empty directory, say) is found.
	Watch []string
}

// DirScan is CheckWithDirMtimes's result.
type DirScan struct {
	*Diff
	// Watch lists the directories the scan saw that hold no indexed file.
	// Hand it back as DirOptions.Watch on the next scan.
	Watch []string
}

// CheckWithDirMtimes is like Check but avoids a full walker traversal:
// it stats every indexed file for Modified/Deleted, then lists for new
// entries only the directories whose mtime moved since the previous scan
// (opts.Since), recursing into any subdirectory it has not seen.
//
// The directories it checks are every ancestor of an indexed file (the
// repo root included) plus opts.Watch. A directory holding only
// subdirectories must be checked too: creating a/new/y.go next to an
// indexed a/b/x.go changes only a's mtime. Directory mtimes are compared
// against the time of the previous scan rather than the files' own mtimes,
// which only bound when a file was last written, not when its directory's
// entries last changed.
func CheckWithDirMtimes(root string, snap *Snapshot, opts DirOptions) *DirScan {
	if snap == nil {
		return &DirScan{Diff: &Diff{}}
	}
	isIgnored := opts.IsIgnored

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

	// The directories to check: every ancestor of an indexed file, with the
	// newest mtime among the files directly in it, plus the watched ones.
	type dirInfo struct {
		maxMtime int64 // newest indexed file directly in the dir
		hasFiles bool  // the dir directly holds an indexed file
		ancestor bool  // the dir holds an indexed file at some depth
	}
	dirs := make(map[string]*dirInfo, 4096)
	indexedSet := make(map[string]struct{}, len(refs))
	for _, ref := range refs {
		indexedSet[ref.Path] = struct{}{}
		dir := path.Dir(ref.Path)
		d := dirs[dir]
		if d == nil {
			d = &dirInfo{ancestor: true}
			dirs[dir] = d
			// A new dir's ancestors are added up to the first known one
			// (whose own ancestors are already in).
			for a := dir; a != "." && a != "/"; {
				a = path.Dir(a)
				if _, ok := dirs[a]; ok {
					break
				}
				dirs[a] = &dirInfo{ancestor: true}
			}
		}
		d.hasFiles = true
		if ref.Mtime > d.maxMtime {
			d.maxMtime = ref.Mtime
		}
	}
	skip := func(rel string) bool {
		if isIgnored != nil && isIgnored(rel) {
			return true
		}
		return opts.SkipDir != nil && opts.SkipDir(rel)
	}
	for _, w := range opts.Watch {
		if _, ok := dirs[w]; !ok && w != "" && !skip(w) {
			dirs[w] = &dirInfo{}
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

	// Phase 2: detect new files. List the directories whose entries may
	// have changed; recurse into subdirectories not seen before.
	watch := make(map[string]struct{})
	since := opts.Since - DirMtimeSlack
	for dir, d := range dirs {
		info, err := os.Stat(filepath.Join(root, dir))
		if err != nil || !info.IsDir() {
			continue // gone: its indexed files report as Deleted
		}
		if !d.ancestor {
			watch[dir] = struct{}{}
		}
		mt := info.ModTime().UnixNano()
		// The file-mtime test predates Since and is kept as a guard against
		// a clock that disagrees with the filesystem's (network mounts).
		if opts.Since > 0 && mt < since && !(d.hasFiles && mt > d.maxMtime) {
			continue
		}
		entries, err := os.ReadDir(filepath.Join(root, dir))
		if err != nil {
			continue
		}
		for _, e := range entries {
			rel := path.Join(dir, e.Name())
			if e.IsDir() {
				if _, known := dirs[rel]; !known && !skip(rel) {
					scanNewDir(root, rel, indexedSet, opts, &diff.Added, watch)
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
	out := &DirScan{Diff: diff, Watch: make([]string, 0, len(watch))}
	for w := range watch {
		out.Watch = append(out.Watch, w)
	}
	sort.Strings(out.Watch)
	return out
}

// scanNewDir recursively lists a directory the snapshot doesn't know,
// adding non-indexed files to out and every directory it enters to watch.
// Without opts.SkipDir it skips dot-directories and well-known build dirs
// (node_modules, vendor, target, build) as a stand-in for gitignore.
func scanNewDir(root, dir string, indexed map[string]struct{}, opts DirOptions, out *[]string, watch map[string]struct{}) {
	entries, err := os.ReadDir(filepath.Join(root, dir))
	if err != nil {
		return
	}
	watch[dir] = struct{}{}
	for _, e := range entries {
		name := e.Name()
		rel := path.Join(dir, name)
		if opts.IsIgnored != nil && opts.IsIgnored(rel) {
			continue
		}
		if e.IsDir() {
			if opts.SkipDir != nil {
				if opts.SkipDir(rel) {
					continue
				}
			} else if strings.HasPrefix(name, ".") || name == "node_modules" || name == "vendor" || name == "target" || name == "build" {
				continue
			}
			scanNewDir(root, rel, indexed, opts, out, watch)
			continue
		}
		if opts.SkipDir == nil && strings.HasPrefix(name, ".") {
			continue
		}
		if _, alreadyIndexed := indexed[rel]; !alreadyIndexed {
			*out = append(*out, rel)
		}
	}
}
