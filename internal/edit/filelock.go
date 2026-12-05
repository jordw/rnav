package edit

import (
	"crypto/sha256"
	"encoding/hex"
	"fmt"
	"os"
	"path/filepath"
	"runtime"
	"sort"
	"strings"
)

// lockFiles takes an exclusive inter-process lock for each file and returns
// the release. Commit holds them from its first read to its last rename, so
// two rnav processes editing one file serialize: the second reads what the
// first wrote, and its plan-time hash refuses the stale edit instead of
// overwriting the first one's.
//
// The locks are OS file locks (released by the kernel if the process dies) on
// small files in a per-user temp directory, keyed by the file's real path;
// they are taken in sorted order, so two commits over the same files cannot
// deadlock. Locking is best-effort: a lock that can't be had is skipped rather
// than failing the edit.
func lockFiles(files []string) (unlock func()) {
	dir := filepath.Join(os.TempDir(), fmt.Sprintf("rnav-locks-%d", os.Getuid()))
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return func() {}
	}
	keys := make([]string, 0, len(files))
	for _, f := range files {
		if abs, err := filepath.Abs(f); err == nil {
			f = abs
		}
		if runtime.GOOS == "windows" || runtime.GOOS == "darwin" {
			f = strings.ToLower(f) // case-insensitive file systems by default
		}
		keys = append(keys, f)
	}
	sort.Strings(keys)
	var held []*os.File
	for i, k := range keys {
		if i > 0 && k == keys[i-1] {
			continue
		}
		sum := sha256.Sum256([]byte(k))
		lf, err := os.OpenFile(filepath.Join(dir, hex.EncodeToString(sum[:12])+".lock"), os.O_RDWR|os.O_CREATE, 0o600)
		if err != nil {
			continue
		}
		if err := lockFile(lf); err != nil {
			lf.Close()
			continue
		}
		held = append(held, lf)
	}
	return func() {
		for _, lf := range held {
			unlockFile(lf)
			lf.Close()
		}
	}
}

// ReadLocked reads path with read while holding the lock Commit takes on the
// file, so the read cannot overlap another rnav process's commit to it.
func ReadLocked(path string, read func(string) ([]byte, error)) ([]byte, error) {
	real := path
	if r, err := filepath.EvalSymlinks(path); err == nil {
		real = r // Commit locks the real path
	}
	defer lockFiles([]string{real})()
	return read(path)
}
