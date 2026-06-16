package store

import (
	"os"
	"path/filepath"
)

// scopeLockFile is the per-rnavDir advisory lock that serializes
// Refresh write+reopen so two parallel rnav processes do not stomp
// scope.bin (each computing its delta from a now-stale snapshot and
// rolling the index back to a pre-edit state).
const scopeLockFile = ".scope.lock"

// acquireScopeLock takes a blocking exclusive flock on
// rnavDir/.scope.lock. Blocking (rather than try-and-skip like idx tick
// lock) because Refresh must commit its delta — the contention window
// is short (one writeStore + reopen) and the parallel-agents use case
// would otherwise lose updates from the loser of the race.
//
// Returns (unlock, nil) on success; (nil, err) if the lock file cannot
// be created or locked. Callers treat err as fatal-for-this-Refresh.
func acquireScopeLock(rnavDir string) (func(), error) {
	if err := os.MkdirAll(rnavDir, 0o700); err != nil {
		return nil, err
	}
	path := filepath.Join(rnavDir, scopeLockFile)
	f, err := os.OpenFile(path, os.O_RDWR|os.O_CREATE, 0o600)
	if err != nil {
		return nil, err
	}
	if err := lockScopeFile(f); err != nil {
		f.Close()
		return nil, err
	}
	return func() {
		unlockScopeFile(f)
		f.Close()
	}, nil
}
