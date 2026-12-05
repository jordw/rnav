//go:build windows

package store

import "os"

// lockScopeFile takes a blocking exclusive LockFileEx lock on f.
func lockScopeFile(f *os.File) error { return winLock(f, false) }

// unlockScopeFile releases it; closing the handle also does.
func unlockScopeFile(f *os.File) { winUnlock(f) }
