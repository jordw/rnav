//go:build !windows

package store

import (
	"os"
	"syscall"
)

// lockScopeFile takes a blocking exclusive flock on f. Blocks until
// any other holder releases or the kernel signals an error. Returns
// nil on success.
func lockScopeFile(f *os.File) error {
	return syscall.Flock(int(f.Fd()), syscall.LOCK_EX)
}

// unlockScopeFile releases the flock. Best-effort; the kernel also
// releases on fd close.
func unlockScopeFile(f *os.File) {
	_ = syscall.Flock(int(f.Fd()), syscall.LOCK_UN)
}
