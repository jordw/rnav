//go:build windows

package store

import "os"

// tryLockFile takes an exclusive non-blocking LockFileEx lock on f
// (LOCKFILE_FAIL_IMMEDIATELY). Returns an error when another handle
// holds it; callers skip the tick in that case.
func tryLockFile(f *os.File) error { return winLock(f, true) }

// lockFileBlocking takes the same lock, waiting for the holder.
func lockFileBlocking(f *os.File) error { return winLock(f, false) }

// unlockFile releases the lock; closing the handle also does.
func unlockFile(f *os.File) { winUnlock(f) }
