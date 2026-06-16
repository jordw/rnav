//go:build windows

package store

import "os"

// Windows doesn't have an unqualified equivalent of advisory flock
// and rnav's parallel-agent use case is unix-only today. The stub
// always succeeds so concurrent ticks fall back to pre-lock
// behavior (last-writer-wins) rather than failing outright. When
// Windows demand materializes, swap in a LockFileEx-backed
// implementation — the callers already handle a tryLockFile failure
// by skipping the tick.
func tryLockFile(f *os.File) error {
	return nil
}

// lockFileBlocking is the blocking-lock counterpart of tryLockFile.
// Same Windows caveat applies — no real flock equivalent here, so the
// stub returns nil and the caller proceeds without serialization.
func lockFileBlocking(f *os.File) error {
	return nil
}

func unlockFile(f *os.File) {}
