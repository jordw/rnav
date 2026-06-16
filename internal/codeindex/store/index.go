// Package idx is rnav's trigram + symbol ondemand. The package is split
// across several files by concern:
//
//   - build.go   — full index construction (BuildFull, BuildFullFromWalk,
//     BuildFullFromWalkWithImports)
//   - tick.go    — incremental reconciliation against .git/index
//   - patch.go   — dirty-file patching (PatchDirtyFiles)
//   - query.go   — trigram lookup + posting intersection (Query)
//   - stat.go    — StatChanges: parallel stat walk for IncrementalTick
//   - load.go    — in-memory index loaders (loadIndex, loadIndexTrigrams)
//   - dirty.go   — dirty-tracker shims over internal/codeindex/staleness
//
// ondemand.go (this file) holds the top-level constants, the Status type,
// and IsComplete — the small glue that doesn't fit elsewhere.
package store

import (
	"os"
	"path/filepath"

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

// Status holds index stats for rnav index --status.
type Status struct {
	Exists    bool
	Files     int
	Trigrams  int
	SizeBytes int64
	Stale     bool
	GitMtime  int64
}

// GetStatus returns the current index status.
func GetStatus(repoRoot, rnavDir string) Status {
	s := Status{}
	mainPath := filepath.Join(rnavDir, TrigramFile)
	info, err := os.Stat(mainPath)
	if err != nil {
		s.Stale = true
		return s
	}
	s.Exists = true
	s.SizeBytes = info.Size()
	if h, err := ReadHeader(rnavDir); err == nil {
		s.Files = int(h.NumFiles)
		s.Trigrams = int(h.NumTrigrams)
		s.GitMtime = h.GitMtime
		s.Stale = gitIndexMtime(repoRoot) != h.GitMtime || staleness.OpenTracker(rnavDir, DirtyTrackerName).IsDirty()
	} else {
		s.Stale = true
	}
	return s
}
