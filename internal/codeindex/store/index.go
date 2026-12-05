// Package idx is rnav's trigram + symbol ondemand. The package is split
// across several files by concern:
//
//   - build.go   — full index construction (BuildFull, BuildFullFromWalk)
//   - tick.go    — incremental reconciliation against .git/index
//   - patch.go   — dirty-file patching (PatchDirtyFiles)
//   - query.go   — trigram lookup + posting intersection (Query)
//   - stat.go    — StatChanges: parallel stat walk for IncrementalTick
//   - load.go    — in-memory index loaders (loadIndex, loadIndexTrigrams)
//   - dirty.go   — dirty-tracker shims over internal/codeindex/staleness
//
// index.go (this file) holds the top-level constants and staleness checks — the small glue that doesn't fit elsewhere.
package store

import (
	"github.com/jordw/rnav/internal/codeindex/staleness"
)

// TrigramFile is the index filename within the rnav repo directory.
const TrigramFile = "trigram.idx"

// DirtyTrackerName is the staleness.Tracker name to pass to
// staleness.OpenTracker when accessing the trigram dirty list. The
// resulting on-disk file is rnavDir/<DirtyTrackerName>.dirty.
const DirtyTrackerName = "trigram"

// IsComplete returns true if the index exists and is not stale, meaning
// it covers all repo files and the unindexed-file walk can be skipped.
func IsComplete(repoRoot, rnavDir string) bool {
	if staleness.OpenTracker(rnavDir, DirtyTrackerName).IsDirty() {
		return false
	}
	h, err := ReadHeader(rnavDir)
	if err != nil {
		return false
	}
	return h.GitMtime != 0 && gitIndexMtime(repoRoot) == h.GitMtime
}

// IsStale reports whether an index file exists AND is out of date —
// distinct from "no index at all". Callers that want to warn about
// undercounted refs should gate on this rather than !IsComplete, which
// is true for fresh test repos where no index has ever been built.
func IsStale(repoRoot, rnavDir string) bool {
	h, err := ReadHeader(rnavDir)
	if err != nil || h.GitMtime == 0 {
		return false
	}
	if staleness.OpenTracker(rnavDir, DirtyTrackerName).IsDirty() {
		return true
	}
	return gitIndexMtime(repoRoot) != h.GitMtime
}
