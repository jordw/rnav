//go:build windows

package store

import (
	"os"
	"syscall"
	"unsafe"
)

// LockFileEx/UnlockFileEx through kernel32 directly: the module stays
// free of golang.org/x/sys.
var (
	modkernel32      = syscall.NewLazyDLL("kernel32.dll")
	procLockFileEx   = modkernel32.NewProc("LockFileEx")
	procUnlockFileEx = modkernel32.NewProc("UnlockFileEx")
)

const (
	lockfileFailImmediately = 0x00000001
	lockfileExclusiveLock   = 0x00000002
)

// winLock takes an exclusive byte-range lock on the first byte of f
// (LockFileEx locks are per handle, so two opens in one process
// contend just as two processes do). With failImmediately the call
// returns ERROR_LOCK_VIOLATION instead of waiting.
func winLock(f *os.File, failImmediately bool) error {
	flags := uint32(lockfileExclusiveLock)
	if failImmediately {
		flags |= lockfileFailImmediately
	}
	var ol syscall.Overlapped
	r1, _, e1 := procLockFileEx.Call(f.Fd(), uintptr(flags), 0, 1, 0, uintptr(unsafe.Pointer(&ol)))
	if r1 == 0 {
		return e1
	}
	return nil
}

// winUnlock releases the lock winLock took. Best-effort: Windows also
// releases it when the handle closes.
func winUnlock(f *os.File) {
	var ol syscall.Overlapped
	_, _, _ = procUnlockFileEx.Call(f.Fd(), 0, 1, 0, uintptr(unsafe.Pointer(&ol)))
}
