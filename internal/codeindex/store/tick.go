package store

import (
	"encoding/binary"
	"os"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"time"

	atomicio "github.com/jordw/rnav/internal/atomic"
	"github.com/jordw/rnav/internal/codeindex/staleness"
)

// walkTTL bounds how long an edit made outside rnav — one that moves neither
// .git/index nor the dirty tracker (another tool, an editor, a second agent) —
// can stay invisible to the index. The .git/index gate catches git operations
// instantly, but an edit that bypasses git moves nothing rnav watches; before
// this TTL existed such an edit stayed invisible until the next unrelated git
// operation (and in a repo with no .git, forever). Within the TTL a command
// burst keeps the fast path; past it, one command pays the bounded stat walk
// (~60–70 ms on 93k files, far less on typical repos).
const walkTTL = 3 * time.Second

// walkStampFile records (via its mtime) when the last reconciling walk
// completed. A separate sentinel file rather than an index-header field so the
// on-disk format is unchanged.
const walkStampFile = ".walk.stamp"

// Staleness returns true if the index may be out of date: .git/index moved (a
// git operation happened), or the last reconciling stat walk is older than
// walkTTL (an external edit could have happened since and nothing rnav
// watches would show it).
func Staleness(repoRoot, rnavDir string) bool {
	h, err := ReadHeader(rnavDir)
	if err != nil {
		return true
	}
	if gitIndexMtime(repoRoot) != h.GitMtime {
		return true
	}
	fi, err := os.Stat(filepath.Join(rnavDir, walkStampFile))
	return err != nil || time.Since(fi.ModTime()) > walkTTL
}

// stampWalk restarts Staleness's TTL clock: called whenever a reconciling
// walk has just run, so the fast path holds for the next walkTTL.
func stampWalk(rnavDir string) {
	path := filepath.Join(rnavDir, walkStampFile)
	now := time.Now()
	if err := os.Chtimes(path, now, now); err != nil {
		_ = os.WriteFile(path, nil, 0o600)
	}
}

// walkStampMagic heads the walk stamp's content: the start time of the last
// reconciling walk, then one directory per line for its watch list.
const walkStampMagic = "rnav-walk 1 "

// readWalkStamp returns the start time (unix nanos) of the last reconciling
// walk and the directories it left to watch (staleness.DirScan.Watch). A
// missing or unrecognised stamp returns 0: the next scan lists every
// directory, the safe default.
func readWalkStamp(rnavDir string) (int64, []string) {
	data, err := os.ReadFile(filepath.Join(rnavDir, walkStampFile))
	if err != nil {
		return 0, nil
	}
	first, rest, _ := strings.Cut(string(data), "\n")
	num, ok := strings.CutPrefix(first, walkStampMagic)
	if !ok {
		return 0, nil
	}
	since, err := strconv.ParseInt(num, 10, 64)
	if err != nil {
		return 0, nil
	}
	var dirs []string
	for _, line := range strings.Split(rest, "\n") {
		if line != "" {
			dirs = append(dirs, line)
		}
	}
	return since, dirs
}

// recordWalk stamps a completed reconciling walk: its mtime restarts
// Staleness's TTL clock, and its content records when the walk started and
// which directories it watches, for the next scan. The start time, not the
// end, so an entry created while the walk ran is looked for again.
func recordWalk(rnavDir string, start time.Time, watch []string) {
	var b strings.Builder
	b.WriteString(walkStampMagic)
	b.WriteString(strconv.FormatInt(start.UnixNano(), 10))
	b.WriteByte('\n')
	for _, d := range watch {
		b.WriteString(d)
		b.WriteByte('\n')
	}
	if err := atomicio.WriteFile(filepath.Join(rnavDir, walkStampFile), []byte(b.String())); err != nil {
		stampWalk(rnavDir)
	}
}

// IncrementalTick reconciles the index against the filesystem.
//
//  1. If .git/index hasn't moved, the fast path returns immediately.
//  2. Otherwise acquire a non-blocking advisory lock on
//     rnavDir/.tick.lock. If another rnav process is already patching
//     the same rnavDir, the lock try fails and this tick skips — the
//     holder will stamp the new git mtime on its way out, and this
//     process's next tick will trip the fast path. This is the
//     parallel-agent safety net: two ticks on the same rnavDir used
//     to both rewrite trigram.idx and silently drop each other's
//     symbol extractions via atomic.WriteFile's last-writer-wins.
//  3. With the lock held, run staleness.Check (via StatChanges) to
//     find new, modified, and deleted files. If the union is non-
//     empty, call PatchDirtyFiles — it rebuilds only the affected
//     records. Deleted files are pruned (closes the phantom-symbols
//     bug). Modified and added files are re-extracted (closes the
//     sparse-symbols bug class) when extractSymbols is non-nil.
//  4. When extractSymbols is nil, PatchDirtyFiles falls back to the
//     legacy behavior of dropping symbols for dirty files without
//     replacement. Bench code and other non-dispatch callers go
//     through this path.
//  5. Finally stamp the new git mtime so the next tick's fast path
//     trips and we don't re-walk on every command.
//
// Time budget: this is called on the hot path (every command), but
// the stat walk is parallel and bounded (~60–70 ms on 93k files).
// PatchDirtyFiles is cheap when the dirty set is small. When a large
// rewrite hits, the caller should prefer `rnav index` for a full rebuild.
//
// The Staleness fast path intentionally runs before the lock acquire:
// it's a single .git/index stat and one index-header read, both
// read-only, so there's nothing to serialize. Locking the fast path
// would turn every command into a rendezvous point.
func IncrementalTick(root, rnavDir string, walkFn func(root string, fn func(path string) error) error, extractSymbols SymbolExtractFn) {
	// Fast path: skip the lock + walk when nothing on disk has changed. Files
	// in the dirty tracker (rnav's own edits, or changes a tick deferred) don't
	// force a patch here: every reader treats a tracked file as unindexed —
	// content search re-reads files whose stat moved, symbol lookups re-parse
	// tracked files — so the index may lag them (see deferPatch).
	if !Staleness(root, rnavDir) {
		return
	}
	unlock, ok := acquireTickLock(rnavDir)
	if !ok {
		// Another rnav process is patching the same rnavDir. Skip this
		// tick — the holder will stamp the mtime and our next call
		// will hit the fast path above.
		return
	}
	defer unlock()
	// Re-check under the lock: if the holder finished while we were
	// blocked on the open, its mtime stamp + tracker clear have
	// caught us up. Without this, two ticks racing for the lock both
	// end up doing the full StatChanges walk back-to-back — correct
	// but wasteful.
	if !Staleness(root, rnavDir) {
		return
	}
	// Find what changed on disk. Deleted files must be pruned from
	// the symbol table or queries will return phantom symbols.
	// New and modified files should have their symbols re-extracted
	// so the index doesn't bleed coverage between full rebuilds.
	start := time.Now()
	changes, watch := statChanges(root, rnavDir)
	if changes != nil {
		var dirty []string
		dirty = append(dirty, changes.Modified...)
		dirty = append(dirty, changes.Deleted...)
		dirty = append(dirty, changes.Added...)
		// Include any edit-marked files so the patch covers edits
		// made since the last successful build.
		tracker := staleness.OpenTracker(rnavDir, DirtyTrackerName)
		tracked := tracker.Dirty()
		dirty = append(dirty, tracked...)
		dirty = dedupStrings(dirty)
		if len(dirty) > 0 && deferPatch(rnavDir, len(dirty)) {
			// Record the new ones as pending instead of rewriting the index.
			known := make(map[string]bool, len(tracked))
			for _, p := range tracked {
				known[p] = true
			}
			var fresh []string
			for _, p := range dirty {
				if !known[p] {
					fresh = append(fresh, p)
				}
			}
			tracker.Mark(fresh...)
			stampMtime(root, rnavDir)
			recordWalk(rnavDir, start, watch)
			return
		}
		if len(dirty) > 0 {
			PatchDirtyFiles(root, rnavDir, dirty, extractSymbols)
			// PatchDirtyFiles stamps the new git mtime via the
			// rewritten header; only the walk clock needs restarting.
			recordWalk(rnavDir, start, watch)
			return
		}
		// Nothing changed for known files — stamp mtime and the walk clock
		// so the fast path trips next time.
		stampMtime(root, rnavDir)
		recordWalk(rnavDir, start, watch)
		return
	}
	// No index to compare against: nothing was scanned, so leave the
	// stamp's scan record alone and only restart the clock.
	stampMtime(root, rnavDir)
	stampWalk(rnavDir)
}

// dedupStrings returns a sorted de-duplicated copy. Local helper to
// avoid a stable dep on any single caller's ordering.
func dedupStrings(in []string) []string {
	if len(in) == 0 {
		return in
	}
	seen := make(map[string]struct{}, len(in))
	out := make([]string, 0, len(in))
	for _, s := range in {
		if _, ok := seen[s]; ok {
			continue
		}
		seen[s] = struct{}{}
		out = append(out, s)
	}
	sort.Strings(out)
	return out
}

// stampMtime updates the git mtime in the index header without rebuilding.
// This is a header-sized read + write — effectively free.
func stampMtime(root, rnavDir string) {
	path := filepath.Join(rnavDir, TrigramFile)
	f, err := os.OpenFile(path, os.O_RDWR, 0)
	if err != nil {
		return
	}
	defer f.Close()
	buf := make([]byte, headerSize)
	if _, err := f.ReadAt(buf, 0); err != nil {
		return
	}
	mt := gitIndexMtime(root)
	binary.LittleEndian.PutUint64(buf[20:28], uint64(mt))
	f.WriteAt(buf[20:28], 20)
}

// gitIndexMtime returns the nanosecond mtime of .git/ondemand. Zero when
// the file is absent (bare repo, or repo missing its index).
func gitIndexMtime(repoRoot string) int64 {
	info, err := os.Stat(filepath.Join(repoRoot, ".git", "index"))
	if err != nil {
		return 0
	}
	return info.ModTime().UnixNano()
}

// A patch rewrites the whole index file, so its cost scales with the repo, not
// with the edit: ~8 s for linux's 740 MB index after a one-line change. Below
// deferPatchMinBytes that is cheap and the index is kept exact. Above it, up
// to deferPatchMaxFiles changed files are left pending in the dirty tracker
// instead (readers handle them); the patch runs once the set outgrows that.
var (
	deferPatchMinBytes int64 = 32 << 20
	deferPatchMaxFiles       = 256
)

// deferPatch reports whether n pending files should stay pending rather than
// be patched into the index now.
func deferPatch(rnavDir string, n int) bool {
	if n > deferPatchMaxFiles {
		return false
	}
	fi, err := os.Stat(filepath.Join(rnavDir, TrigramFile))
	return err == nil && fi.Size() >= deferPatchMinBytes
}
