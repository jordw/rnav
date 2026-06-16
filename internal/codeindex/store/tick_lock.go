package store

import (
	"os"
	"path/filepath"
)

// TickLockFile is the filename of the per-rnavDir advisory lock that
// serializes IncrementalTick's critical section. Exported so tests in
// the same repo can sanity-check its presence.
const TickLockFile = ".tick.lock"

// acquireTickLock attempts a non-blocking exclusive lock on
// rnavDir/.tick.lock. Returns (unlock, true) when the caller owns the
// lock; returns (nil, false) when another process holds it. The
// caller is expected to skip the tick in the second case — next time
// through, the fast path will already be satisfied by the holder's
// stamped git mtime.
//
// The lock is an OS-level flock (see tick_lock_unix.go /
// tick_lock_windows.go), so if the holder crashes the kernel
// releases it on fd close. No stale-lock cleanup needed.
//
// rnavDir is created if missing so the lock file has a home even on
// the first tick of a brand-new repo.
func acquireTickLock(rnavDir string) (unlock func(), ok bool) {
	if err := os.MkdirAll(rnavDir, 0o700); err != nil {
		return nil, false
	}
	path := filepath.Join(rnavDir, TickLockFile)
	f, err := os.OpenFile(path, os.O_RDWR|os.O_CREATE, 0o600)
	if err != nil {
		return nil, false
	}
	if err := tryLockFile(f); err != nil {
		f.Close()
		return nil, false
	}
	return func() {
		unlockFile(f)
		f.Close()
	}, true
}

// acquireTickLockBlocking takes a blocking exclusive lock on
// rnavDir/.tick.lock. Used by the full-rebuild path
// (BuildFullFromWalkWithImports) where skipping on contention would
// silently produce a partial result: the user explicitly asked for
// a full rebuild, so we wait for the lock rather than punt to whatever
// the concurrent writer leaves behind. Returns (nil, err) if the lock
// file cannot be created or locked; callers treat err as fatal.
func acquireTickLockBlocking(rnavDir string) (unlock func(), err error) {
	if err := os.MkdirAll(rnavDir, 0o700); err != nil {
		return nil, err
	}
	path := filepath.Join(rnavDir, TickLockFile)
	f, err := os.OpenFile(path, os.O_RDWR|os.O_CREATE, 0o600)
	if err != nil {
		return nil, err
	}
	if err := lockFileBlocking(f); err != nil {
		f.Close()
		return nil, err
	}
	return func() {
		unlockFile(f)
		f.Close()
	}, nil
}
