//go:build !windows

package edit

import (
	"crypto/sha256"
	"encoding/hex"
	"fmt"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"syscall"
	"testing"
)

// ReadLocked reads while holding the lock Commit takes on the file — keyed by
// the real path, so a read through a symlink waits on the same lock as a
// commit to the target.
func TestReadLocked_HoldsCommitLock(t *testing.T) {
	dir := t.TempDir()
	target := filepath.Join(dir, "t.go")
	if err := os.WriteFile(target, []byte("package t\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	link := filepath.Join(dir, "l.go")
	if err := os.Symlink("t.go", link); err != nil {
		t.Skipf("symlinks unsupported: %v", err)
	}
	real, err := filepath.EvalSymlinks(target)
	if err != nil {
		t.Fatal(err)
	}
	key := real
	if runtime.GOOS == "darwin" {
		key = strings.ToLower(key) // lockFiles' key on a case-insensitive file system
	}
	sum := sha256.Sum256([]byte(key))
	lockPath := filepath.Join(os.TempDir(), fmt.Sprintf("rnav-locks-%d", os.Getuid()), hex.EncodeToString(sum[:12])+".lock")

	held := false
	data, err := ReadLocked(link, func(p string) ([]byte, error) {
		lf, oerr := os.OpenFile(lockPath, os.O_RDWR, 0)
		if oerr != nil {
			t.Fatalf("lock file: %v", oerr)
		}
		defer lf.Close()
		held = syscall.Flock(int(lf.Fd()), syscall.LOCK_EX|syscall.LOCK_NB) == syscall.EWOULDBLOCK
		return os.ReadFile(p)
	})
	if err != nil || string(data) != "package t\n" {
		t.Fatalf("ReadLocked = %q, %v", data, err)
	}
	if !held {
		t.Error("the read ran without the commit lock on the file's real path")
	}
}
